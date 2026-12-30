//! CDP-driven browser login (`slaq login --browser`).
//!
//! Launches the installed Chromium/Chrome with a dedicated profile under the
//! app data dir and drives it over the Chrome DevTools Protocol to complete
//! Slack's Google OAuth flow and read back the two session secrets: the `d`
//! cookie (`xoxd`) and the `api_token` exposed by the web client's `boot_data`
//! (`xoxc`).
//!
//! The profile holds session cookies, is kept between runs so the Google login
//! is reused, and its contents are never read or logged. No secret is ever
//! printed: only presence and lengths.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

use crate::auth::store_credentials;

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[cfg(windows)]
const BROWSER_CANDIDATES: [&str; 4] = ["chrome.exe", "chromium.exe", "brave.exe", "msedge.exe"];

/// Where the Windows installers put each browser, relative to
/// `%ProgramFiles%`, `%ProgramFiles(x86)%` and `%LOCALAPPDATA%`: none of them
/// adds itself to `PATH`, so the `PATH` search alone finds nothing there.
#[cfg(windows)]
const WINDOWS_INSTALL_PATHS: [&str; 4] = [
    r"Google\Chrome\Application\chrome.exe",
    r"Chromium\Application\chrome.exe",
    r"BraveSoftware\Brave-Browser\Application\brave.exe",
    r"Microsoft\Edge\Application\msedge.exe",
];

#[cfg(not(windows))]
const BROWSER_CANDIDATES: [&str; 8] = [
    "google-chrome",
    "google-chrome-stable",
    "chromium",
    "chromium-browser",
    "brave-browser",
    "brave",
    "microsoft-edge",
    "microsoft-edge-stable",
];

const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
const READY_TIMEOUT: Duration = Duration::from_secs(30);

const TOKEN_JS: &str = r#"(()=>{
  try{ if(window.__slaq_xoxc) return window.__slaq_xoxc; }catch(e){}
  try{
    for(const k of Object.keys(window)){
      try{
        const v=window[k];
        if(v&&typeof v==='object'&&typeof v.api_token==='string'&&v.api_token.startsWith('xoxc-'))return v.api_token;
      }catch(e){}
    }
  }catch(e){}
  const re=/xoxc-[A-Za-z0-9_-]+/;
  try{
    for(let i=0;i<localStorage.length;i++){
      const key=localStorage.key(i);
      const val=key?localStorage.getItem(key):null;
      if(typeof val==='string'){const m=val.match(re);if(m)return m[0];}
    }
  }catch(e){}
  return '';
})()"#;

const HOOK_JS: &str = r#"(()=>{
  if(window.__slaq_hook)return;
  window.__slaq_hook=1;
  const re=/xoxc-[A-Za-z0-9_-]+/;
  const rec=(s)=>{try{if(typeof s==='string'&&!window.__slaq_xoxc){const m=s.match(re);if(m)window.__slaq_xoxc=m[0];}}catch(e){}};
  try{
    const original=window.fetch;
    window.fetch=function(...a){try{const r=a[0];rec(typeof r==='string'?r:(r&&r.url)||'');const o=a[1];if(o&&typeof o.body==='string')rec(o.body);}catch(e){}return original.apply(this,a);};
  }catch(e){}
  try{
    const open=XMLHttpRequest.prototype.open;
    XMLHttpRequest.prototype.open=function(m,u,...rest){rec(u);return open.call(this,m,u,...rest);};
    const send=XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.send=function(body){if(typeof body==='string')rec(body);return send.call(this,body);};
  }catch(e){}
})()"#;

pub async fn run(workspace: Option<&str>) -> Result<()> {
    let browser = find_browser()?;

    let profile = profile_dir()?;
    std::fs::create_dir_all(&profile).context("failed to create the browser profile directory")?;
    prepare_profile(&profile);

    let start = start_url(workspace);
    let child = Command::new(&browser)
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("--remote-debugging-port=0")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        // Turn off Device Bound Session Credentials in this dedicated login
        // browser. With DBSC on, Chrome/Edge binds the Slack session to a
        // non-exportable TPM key and the copied cookie is rejected elsewhere
        // with `dbsc_cookie_invalid`. Disabled, the login mints an unbound
        // session that works from slaq's own HTTP client, with no DBSC
        // implementation needed. Only this throwaway profile is affected.
        .arg("--disable-features=DeviceBoundSessions,DeviceBoundSessionsRefreshQuota,PersistDeviceBoundSessions")
        .arg(format!("--app={start}"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("failed to launch {}", browser.display()))?;

    let _guard = BrowserGuard { child };

    eprintln!("login: browser launched, waiting for DevTools...");
    let (port, browser_ws) = wait_for_port(&profile).await?;
    let match_host = workspace.map(normalize_workspace);
    let mut page_ws = wait_for_page_ws(port, match_host.as_deref()).await?;

    let debug = debug_enabled();
    let mut cdp = attach(&page_ws, debug).await?;
    let deadline = Instant::now() + LOGIN_TIMEOUT;
    let mut token: Option<String> = None;
    let mut cookie: Option<String> = None;
    let mut last_url = String::new();
    let mut picker_skipped: Option<Instant> = None;

    while Instant::now() < deadline {
        tokio::time::sleep(Duration::from_secs(1)).await;

        let href = match eval_string(&mut cdp, "location.href").await {
            Ok(href) if !href.is_empty() => href,
            // The window we drive is gone or no longer answers: Slack carried
            // the login on in another window (`get-started`, a sign-in popup,
            // "open in browser"). Follow it instead of waiting on a dead page.
            _ => {
                if let Some((ws, new_cdp)) =
                    reattach(port, &page_ws, match_host.as_deref(), debug).await
                {
                    if ws != page_ws {
                        eprintln!("login: following the Slack window that took over");
                    }
                    // A token seen on the old page is still good.
                    let seen = cdp.captured_token();
                    cdp = new_cdp;
                    page_ws = ws;
                    if token.is_none() {
                        token = seen;
                    }
                }
                continue;
            }
        };
        let stripped = strip_query(&href);
        if stripped != last_url && !stripped.is_empty() {
            eprintln!("login: navigated to {stripped}");
            last_url = stripped.clone();
            // After sign-in Slack lands on `<workspace>/ssb/redirect`, which
            // hands the session to the desktop app through a `slack://` link
            // and otherwise waits for a click on "use Slack in your browser".
            // Where the official app is installed (the usual case on Windows)
            // that link opens it and the login stalls here: go to the web
            // client ourselves, which is where the secrets are read from.
            if is_desktop_handoff(&stripped) {
                eprintln!("login: skipping the desktop app hand-off");
                let _ = cdp
                    .call("Page.navigate", json!({ "url": "https://app.slack.com/client" }))
                    .await;
                continue;
            }
        }

        let tok = eval_string(&mut cdp, TOKEN_JS).await.unwrap_or_default();
        if !tok.is_empty() {
            token = Some(tok);
        }
        if token.is_none() {
            if let Some(captured) = cdp.captured_token() {
                token = Some(captured);
            }
        }
        // Slack carries the login across several windows (sign-in popup,
        // workspace picker, the client itself). We may stay attached to one
        // while the booted client lives in another, so the per-page scrape
        // above sees no token. Scan every Slack page target for it.
        if token.is_none() {
            if let Some(found) = scan_targets_for_token(port, debug).await {
                token = Some(found);
            }
        }

        let mut probe = fetch_d_cookie(&mut cdp, workspace, debug).await;
        if probe.d.is_none() && probe.total == 0 {
            if let Some(fallback) = fetch_d_cookie_browser(port, &browser_ws, debug).await {
                probe.d = fallback.d;
                if fallback.total > 0 {
                    probe.total = fallback.total;
                }
            }
        }
        if cookie.is_none() {
            cookie = probe.d.clone();
        }

        if debug {
            eprintln!(
                "login[debug]: poll href={} token_found={} token_len={} cookie_d_found={} cookies_total={} requests_seen={}",
                stripped,
                token.is_some(),
                token.as_ref().map(|t| t.len()).unwrap_or(0),
                cookie.is_some(),
                probe.total,
                cdp.requests_seen(),
            );
        }

        // A token only exists once a signed-in client has booted, so token +
        // cookie together is a sufficient, window-independent completion
        // signal — no need to also confirm the attached page's URL, which may
        // be a stale window we no longer care about.
        if token.is_some() && cookie.is_some() {
            break;
        }

        // Already signed in (the `d` cookie is there) but still on the sign-in
        // page: that is the workspace picker, and its links hand over to the
        // desktop app through `slack://` without ever leaving this page. Open
        // the web client instead, which loads the signed-in workspace.
        let on_picker = stripped.starts_with("slack.com/signin");
        let retry_due = picker_skipped.is_none_or(|at| at.elapsed() > Duration::from_secs(20));
        if on_picker && cookie.is_some() && token.is_none() && retry_due {
            eprintln!("login: already signed in, opening the web client");
            picker_skipped = Some(Instant::now());
            let _ = cdp
                .call("Page.navigate", json!({ "url": "https://app.slack.com/client" }))
                .await;
        }
    }

    let token = token.ok_or_else(|| anyhow!("login timed out: no xoxc token captured"))?;
    let cookie = cookie.ok_or_else(|| anyhow!("login timed out: no d cookie captured"))?;

    let store_workspace = workspace
        .map(normalize_workspace)
        .unwrap_or_else(|| "app.slack.com".to_string());
    store_credentials(&store_workspace, &token, &cookie).context("failed to store credentials")?;

    println!(
        "login: cookie_d=found token=found (cookie_len={}, token_len={})",
        cookie.len(),
        token.len()
    );

    // Optional capture phase: Slack registers its DBSC key while the client
    // boots, just after we have the token and would otherwise close. With
    // SLAQ_DBSC_CAPTURE=<seconds> set, reload the client and keep draining
    // network events so that registration and the first refresh are logged.
    if let Some(secs) = capture_seconds() {
        eprintln!("login: DBSC capture: reloading the client and watching for {secs}s…");
        let _ = cdp.call("Page.reload", json!({ "ignoreCache": true })).await;
        let until = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < until {
            // Each call drains queued CDP events through `capture_from_event`.
            let _ = eval_string(&mut cdp, "1").await;
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    let dbsc = cdp.dbsc_log();
    if dbsc.is_empty() {
        eprintln!("login: DBSC disabled for this login; the stored session is not device-bound.");
    } else {
        // Any DBSC traffic seen here is the identity provider's own (e.g. Google
        // binding its sign-in session), not Slack binding the session we stored
        // — Slack's binding is disabled for this window.
        eprintln!(
            "login: {} DBSC header(s) seen, from the identity provider, not Slack's session:",
            dbsc.len()
        );
        for line in dbsc {
            eprintln!("login:   {line}");
        }
    }

    graceful_close(port, &browser_ws).await;
    Ok(())
}

struct BrowserGuard {
    child: Child,
}

impl Drop for BrowserGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct CdpClient {
    ws: Ws,
    next_id: u64,
    captured_token: Option<String>,
    requests_seen: u64,
    debug: bool,
    dbsc_log: Vec<String>,
}

impl CdpClient {
    async fn connect(url: &str, debug: bool) -> Result<Self> {
        let (ws, _response) = connect_async(url)
            .await
            .context("failed to open the CDP WebSocket")?;
        Ok(Self {
            ws,
            next_id: 1,
            captured_token: None,
            requests_seen: 0,
            debug,
            dbsc_log: Vec::new(),
        })
    }

    fn captured_token(&self) -> Option<String> {
        self.captured_token.clone()
    }

    fn requests_seen(&self) -> u64 {
        self.requests_seen
    }

    /// Everything the login saw of Slack's Device Bound Session Credentials
    /// exchange, for the end-of-run summary. See [`scan_dbsc`].
    fn dbsc_log(&self) -> &[String] {
        &self.dbsc_log
    }

    fn capture_from_event(&mut self, message: &Value) {
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        if self.debug && !method.is_empty() {
            eprintln!("login[debug]: event {method}");
        }
        // Record the DBSC handshake Chrome performs so we can see Slack's exact
        // dialect (header names, endpoints, algorithms, the bound cookie's name
        // and TTL) without implementing it blind. Values are a nonce challenge
        // and endpoint paths, not secrets, but cookie values and tokens are
        // redacted in `scan_dbsc` regardless.
        if method == "Network.responseReceived" {
            let url = message["params"]["response"]
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("");
            let headers = &message["params"]["response"]["headers"];
            for line in scan_dbsc("response", url, headers) {
                if !self.dbsc_log.contains(&line) {
                    eprintln!("login: DBSC {line}");
                    self.dbsc_log.push(line);
                }
            }
        }
        if method == "Network.requestWillBeSent" {
            let url = message["params"]["request"]
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("");
            let headers = &message["params"]["request"]["headers"];
            for line in scan_dbsc("request", url, headers) {
                if !self.dbsc_log.contains(&line) {
                    eprintln!("login: DBSC {line}");
                    self.dbsc_log.push(line);
                }
            }
        }
        // Chrome redacts security-sensitive headers (Set-Cookie and the DBSC
        // family among them) from the events above, but delivers the raw set
        // in the *ExtraInfo events. Those carry headers directly under `params`
        // and are keyed by request id rather than URL.
        if method == "Network.responseReceivedExtraInfo"
            || method == "Network.requestWillBeSentExtraInfo"
        {
            let dir = if method.starts_with("Network.response") {
                "response"
            } else {
                "request"
            };
            let headers = &message["params"]["headers"];
            for line in scan_dbsc(dir, "(extra-info)", headers) {
                if !self.dbsc_log.contains(&line) {
                    eprintln!("login: DBSC {line}");
                    self.dbsc_log.push(line);
                }
            }
        }
        if method == "Network.requestWillBeSent" {
            self.requests_seen += 1;
            let request = &message["params"]["request"];
            let url = request.get("url").and_then(Value::as_str).unwrap_or("");
            let found = scan_request(request);
            if self.debug {
                eprintln!(
                    "login[debug]: requestWillBeSent #{} {} has_xoxc={}",
                    self.requests_seen,
                    strip_query(url),
                    found.is_some()
                );
            }
            if self.captured_token.is_none() {
                self.captured_token = found;
            }
            return;
        }
        if self.captured_token.is_none() && method.starts_with("Network.") {
            if let Some(token) = find_xoxc(&message.to_string()) {
                self.captured_token = Some(token);
            }
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;

        let request = json!({ "id": id, "method": method, "params": params });
        self.ws
            .send(Message::Text(request.to_string()))
            .await
            .with_context(|| format!("failed to send {method}"))?;

        loop {
            let frame = self
                .ws
                .next()
                .await
                .ok_or_else(|| anyhow!("CDP socket closed while awaiting {method}"))?
                .with_context(|| format!("CDP transport error while awaiting {method}"))?;

            let text = match frame {
                Message::Text(text) => text,
                Message::Close(_) => anyhow::bail!("CDP socket closed while awaiting {method}"),
                _ => continue,
            };
            let message: Value = match serde_json::from_str(&text) {
                Ok(value) => value,
                Err(_) => continue,
            };

            match message.get("id").and_then(Value::as_u64) {
                Some(got) if got == id => {
                    if let Some(error) = message.get("error") {
                        let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
                        let text = error.get("message").and_then(Value::as_str).unwrap_or("");
                        anyhow::bail!("CDP {method} failed ({code}): {text}");
                    }
                    return Ok(message.get("result").cloned().unwrap_or(Value::Null));
                }
                Some(_) => continue,
                None => {
                    self.capture_from_event(&message);
                    continue;
                }
            }
        }
    }
}

async fn eval_string(cdp: &mut CdpClient, expression: &str) -> Result<String> {
    let result = cdp
        .call(
            "Runtime.evaluate",
            json!({ "expression": expression, "returnByValue": true, "awaitPromise": false }),
        )
        .await?;
    Ok(result["result"]["value"]
        .as_str()
        .unwrap_or_default()
        .to_string())
}

async fn wait_for_port(profile: &Path) -> Result<(u16, String)> {
    let file = profile.join("DevToolsActivePort");
    let deadline = Instant::now() + READY_TIMEOUT;
    while Instant::now() < deadline {
        if let Ok(contents) = std::fs::read_to_string(&file) {
            let mut lines = contents.lines();
            if let Some(port) = lines
                .next()
                .and_then(|line| line.trim().parse::<u16>().ok())
            {
                let ws_path = lines.next().map(str::trim).unwrap_or("").to_string();
                return Ok((port, ws_path));
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    anyhow::bail!("browser did not open its DevTools port in time")
}

async fn graceful_close(port: u16, browser_path: &str) {
    let url = if browser_path.starts_with("ws://") || browser_path.starts_with("wss://") {
        browser_path.to_string()
    } else {
        format!("ws://127.0.0.1:{port}{browser_path}")
    };
    if let Ok(mut cdp) = CdpClient::connect(&url, false).await {
        let _ = tokio::time::timeout(Duration::from_secs(3), cdp.call("Browser.close", json!({})))
            .await;
    }
}

/// Connects to a page and turns on what the login needs: network events (the
/// token travels in a request) and the hook that also catches it in the page.
async fn attach(page_ws: &str, debug: bool) -> Result<CdpClient> {
    let mut cdp = CdpClient::connect(page_ws, debug).await?;
    cdp.call("Page.enable", json!({})).await?;
    cdp.call("Runtime.enable", json!({})).await?;
    cdp.call("Network.enable", json!({})).await?;
    let _ = cdp
        .call(
            "Runtime.evaluate",
            json!({ "expression": HOOK_JS, "returnByValue": true }),
        )
        .await;
    Ok(cdp)
}

/// Picks the Slack page again and attaches to it, if it is a different one
/// from `current` (or `current` itself can be reached again).
async fn reattach(
    port: u16,
    current: &str,
    match_host: Option<&str>,
    debug: bool,
) -> Option<(String, CdpClient)> {
    let targets: Value = reqwest::get(format!("http://127.0.0.1:{port}/json"))
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let ws = pick_page_ws(&targets, match_host)?;
    if debug {
        eprintln!("login[debug]: reattach current={current} picked={ws}");
    }
    let cdp = attach(&ws, debug).await.ok()?;
    Some((ws, cdp))
}

async fn wait_for_page_ws(port: u16, match_host: Option<&str>) -> Result<String> {
    let url = format!("http://127.0.0.1:{port}/json");
    let client = reqwest::Client::new();
    let deadline = Instant::now() + READY_TIMEOUT;
    while Instant::now() < deadline {
        if let Ok(response) = client.get(&url).send().await {
            if let Ok(targets) = response.json::<Value>().await {
                if let Some(ws) = pick_page_ws(&targets, match_host) {
                    return Ok(ws);
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    anyhow::bail!("no drivable page target appeared")
}

fn pick_page_ws(targets: &Value, match_host: Option<&str>) -> Option<String> {
    let array = targets.as_array()?;
    let page_url = |target: &Value| -> Option<String> {
        (target.get("type").and_then(Value::as_str) == Some("page"))
            .then(|| target.get("url").and_then(Value::as_str).map(str::to_owned))
            .flatten()
    };
    // Best first: a page already inside the app (the login is done there),
    // then the workspace's own address, then any Slack page below.
    let best = array
        .iter()
        .find(|t| page_url(t).is_some_and(|u| u.contains("app.slack.com/client")))
        .or_else(|| {
            let host = match_host.filter(|h| !h.is_empty())?;
            array
                .iter()
                .find(|t| page_url(t).is_some_and(|u| u.contains(host)))
        })
        .and_then(|t| t.get("webSocketDebuggerUrl").and_then(Value::as_str))
        .map(str::to_owned);
    if best.is_some() {
        return best;
    }
    // Prefer a real page target; fall back to any http(s) target so that an
    // app-typed window (or a Chrome that labels its window differently) is
    // still drivable.
    let ws_of = |target: &Value| {
        target
            .get("webSocketDebuggerUrl")
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    array
        // Prefer the Slack window: a Chromium-family browser (Brave, Chrome)
        // can expose other page targets (its own welcome, a new tab), and
        // driving the wrong one means capturing no token at all.
        .iter()
        .find(|target| {
            target.get("type").and_then(Value::as_str) == Some("page")
                && target
                    .get("url")
                    .and_then(Value::as_str)
                    .map(|url| url.contains("slack"))
                    .unwrap_or(false)
        })
        .and_then(ws_of)
        .or_else(|| {
            array
                .iter()
                .find(|target| target.get("type").and_then(Value::as_str) == Some("page"))
                .and_then(ws_of)
        })
        .or_else(|| {
            array
                .iter()
                .find(|target| {
                    target
                        .get("url")
                        .and_then(Value::as_str)
                        .map(|url| url.starts_with("http"))
                        .unwrap_or(false)
                })
                .and_then(ws_of)
        })
}

fn find_d_cookie(result: &Value) -> Option<String> {
    result
        .get("cookies")?
        .as_array()?
        .iter()
        .find(|cookie| {
            cookie.get("name").and_then(Value::as_str) == Some("d")
                && cookie
                    .get("domain")
                    .and_then(Value::as_str)
                    .map(|domain| domain.ends_with("slack.com"))
                    .unwrap_or(false)
        })
        .and_then(|cookie| cookie.get("value").and_then(Value::as_str))
        .map(str::to_owned)
}

/// Clears leftovers that would break a fresh launch on a persistent profile.
///
/// A stale `DevToolsActivePort` from a previous run is read immediately and
/// points at a dead endpoint, so the new browser is never reached; a leftover
/// `Singleton*` lock makes a new launch hand off to an old instance and exit
/// without writing a fresh port. Any browser still holding this profile is
/// stopped first, best effort.
fn prepare_profile(profile: &Path) {
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    if let Ok(entries) = std::fs::read_dir(profile) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("Singleton") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let marker = format!("--user-data-dir={}", profile.display());
    #[cfg(not(windows))]
    let _ = Command::new("pkill").args(["-f", "--", &marker]).status();
    // Windows has no `pkill -f`: match the command line through CIM instead.
    // The marker travels in the environment so no quoting can break the script.
    #[cfg(windows)]
    let _ = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -and $_.CommandLine.Contains($env:SLAQ_PROFILE_MARKER) } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }",
        ])
        .env("SLAQ_PROFILE_MARKER", &marker)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(windows)]
fn profile_dir() -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .context("LOCALAPPDATA is not set")?;
    Ok(PathBuf::from(base).join("slaq").join("browser-login"))
}

#[cfg(not(windows))]
fn profile_dir() -> Result<PathBuf> {
    let base = match std::env::var_os("XDG_DATA_HOME") {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => {
            let home = std::env::var_os("HOME").context("neither XDG_DATA_HOME nor HOME is set")?;
            PathBuf::from(home).join(".local").join("share")
        }
    };
    Ok(base.join("slaq").join("browser-login"))
}

fn scan_request(request: &Value) -> Option<String> {
    if let Some(url) = request.get("url").and_then(Value::as_str) {
        if let Some(token) = find_xoxc(&percent_decode(url)) {
            return Some(token);
        }
    }
    if let Some(post) = request.get("postData").and_then(Value::as_str) {
        if let Some(token) = find_xoxc(&percent_decode(post)) {
            return Some(token);
        }
        if let Some(token) = find_xoxc(post) {
            return Some(token);
        }
    }
    if let Some(headers) = request.get("headers").and_then(Value::as_object) {
        for value in headers.values() {
            if let Some(value) = value.as_str() {
                if let Some(token) = find_xoxc(value) {
                    return Some(token);
                }
            }
        }
    }
    None
}

fn find_xoxc(haystack: &str) -> Option<String> {
    const NEEDLE: &str = "xoxc-";
    let mut start = 0;
    while let Some(offset) = haystack[start..].find(NEEDLE) {
        let begin = start + offset;
        let rest = &haystack[begin..];
        let end = rest
            .char_indices()
            .take_while(|(_, c)| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .last()
            .map(|(i, c)| i + c.len_utf8())
            .unwrap_or(0);
        if end > NEEDLE.len() {
            return Some(rest[..end].to_string());
        }
        start = begin + NEEDLE.len();
    }
    None
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2])) {
                out.push(hi * 16 + lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

struct CookieProbe {
    d: Option<String>,
    total: usize,
}

async fn fetch_d_cookie(cdp: &mut CdpClient, workspace: Option<&str>, debug: bool) -> CookieProbe {
    let urls = cookie_urls(workspace);
    match cdp
        .call("Network.getCookies", json!({ "urls": urls }))
        .await
    {
        Ok(result) => {
            let total = result
                .get("cookies")
                .and_then(Value::as_array)
                .map(|cookies| cookies.len())
                .unwrap_or(0);
            CookieProbe {
                d: find_d_cookie(&result),
                total,
            }
        }
        Err(error) => {
            if debug {
                eprintln!("login[debug]: Network.getCookies failed: {error}");
            }
            CookieProbe { d: None, total: 0 }
        }
    }
}

async fn fetch_d_cookie_browser(port: u16, browser_ws: &str, debug: bool) -> Option<CookieProbe> {
    let url = if browser_ws.starts_with("ws://") || browser_ws.starts_with("wss://") {
        browser_ws.to_string()
    } else {
        format!("ws://127.0.0.1:{port}{browser_ws}")
    };
    let mut cdp = match CdpClient::connect(&url, debug).await {
        Ok(cdp) => cdp,
        Err(error) => {
            if debug {
                eprintln!("login[debug]: browser CDP connect failed: {error}");
            }
            return None;
        }
    };
    match cdp.call("Storage.getCookies", json!({})).await {
        Ok(result) => {
            let total = result
                .get("cookies")
                .and_then(Value::as_array)
                .map(|cookies| cookies.len())
                .unwrap_or(0);
            Some(CookieProbe {
                d: find_d_cookie(&result),
                total,
            })
        }
        Err(error) => {
            if debug {
                eprintln!("login[debug]: Storage.getCookies failed: {error}");
            }
            None
        }
    }
}

fn cookie_urls(workspace: Option<&str>) -> Vec<String> {
    let mut urls = vec![
        "https://app.slack.com".to_string(),
        "https://slack.com".to_string(),
    ];
    if let Some(ws) = workspace {
        urls.push(format!("https://{}/", normalize_workspace(ws)));
    }
    urls
}

/// Seconds to keep watching the client after login for the DBSC handshake,
/// from `SLAQ_DBSC_CAPTURE`. Unset or zero disables the capture phase.
fn capture_seconds() -> Option<u64> {
    std::env::var("SLAQ_DBSC_CAPTURE")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&s| s > 0)
        .map(|s| s.min(300))
}

fn debug_enabled() -> bool {
    std::env::var_os("SLAQ_LOGIN_DEBUG")
        .map(|value| !value.is_empty())
        .unwrap_or(false)
}

fn find_browser() -> Result<PathBuf> {
    let selected = std::env::var_os("SLAQ_BROWSER");
    let path = std::env::var_os("PATH");
    let found = find_browser_in(selected.as_deref(), path.as_deref());
    #[cfg(windows)]
    let found = found.or_else(|| {
        if selected.is_some() {
            return None;
        }
        let roots: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .iter()
            .filter_map(|var| std::env::var_os(var).filter(|v| !v.is_empty()))
            .map(PathBuf::from)
            .collect();
        WINDOWS_INSTALL_PATHS
            .iter()
            .flat_map(|rel| roots.iter().map(move |root| root.join(rel)))
            .find(|p| p.is_file())
    });
    found.ok_or_else(|| {
        if selected.is_some() {
            anyhow!("SLAQ_BROWSER does not name an available browser executable")
        } else {
            anyhow!(
                "no supported browser found in PATH (tried {})",
                BROWSER_CANDIDATES.join(", ")
            )
        }
    })
}

fn find_browser_in(
    selected: Option<&std::ffi::OsStr>,
    path: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    #[cfg(unix)]
    let executable = |p: &Path| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    // Windows has no execute bit: a file with that name is the browser.
    #[cfg(not(unix))]
    let executable = |p: &Path| p.is_file();
    if let Some(selected) = selected {
        let name = Path::new(selected);
        if name.is_absolute() || name.components().count() > 1 {
            return executable(name).then(|| name.to_path_buf());
        }
        return std::env::split_paths(path?)
            .map(|dir| dir.join(name))
            .find(|p| executable(p));
    }
    for dir in std::env::split_paths(path?) {
        for name in BROWSER_CANDIDATES {
            let candidate = dir.join(name);
            if executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

/// Looks for the `xoxc` token in every Slack page the browser currently has
/// open, not just the one we are driving. Returns the first token found.
///
/// The login hands off across windows, so the booted client that holds the
/// token can be a target we never attached to. Each page exposes its own CDP
/// WebSocket via `/json`; we connect to the Slack ones and run [`TOKEN_JS`]
/// (which reads it from `localConfig_v2` in that page's localStorage). Targets
/// already held by the main driver, or ones that error, are skipped.
async fn scan_targets_for_token(port: u16, debug: bool) -> Option<String> {
    let url = format!("http://127.0.0.1:{port}/json");
    let targets = reqwest::Client::new()
        .get(&url)
        .send()
        .await
        .ok()?
        .json::<Value>()
        .await
        .ok()?;
    for target in targets.as_array()? {
        if target.get("type").and_then(Value::as_str) != Some("page") {
            continue;
        }
        let turl = target.get("url").and_then(Value::as_str).unwrap_or("");
        if !turl.contains("slack.com") {
            continue;
        }
        let Some(ws) = target.get("webSocketDebuggerUrl").and_then(Value::as_str) else {
            continue;
        };
        let Ok(mut cdp) = CdpClient::connect(ws, debug).await else {
            continue;
        };
        if let Ok(tok) = eval_string(&mut cdp, TOKEN_JS).await {
            if !tok.is_empty() {
                if debug {
                    eprintln!("login[debug]: token found on target {}", strip_query(turl));
                }
                return Some(tok);
            }
        }
    }
    None
}

/// Pulls any Device Bound Session Credentials headers out of one CDP network
/// event and renders them as redacted, one-per-line summaries.
///
/// DBSC uses two header-name generations: the legacy `Sec-Session-*` family
/// (`Sec-Session-Registration`, `Sec-Session-Challenge`, `Sec-Session-Id`) and
/// the newer `Secure-Session-*` / `Sec-Secure-Session-Id` family. We match both
/// so we see whichever Slack emits. The matched values are a registration
/// challenge (a nonce), endpoint paths and algorithm lists — not secrets — but
/// any cookie value or `xox*` token that turns up is still redacted.
fn scan_dbsc(direction: &str, url: &str, headers: &Value) -> Vec<String> {
    let Some(map) = headers.as_object() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, value) in map {
        let lower = name.to_lowercase();
        let is_dbsc = lower.starts_with("sec-session-")
            || lower.starts_with("secure-session-")
            || lower.starts_with("sec-secure-session-")
            || lower == "sec-session-id";
        if !is_dbsc {
            continue;
        }
        let raw = value.as_str().unwrap_or("");
        // Redact cookie/token material defensively; show the rest, truncated.
        let shown = if lower.contains("cookie") {
            "<redacted>".to_string()
        } else {
            let clean = redact_tokens(raw);
            if clean.len() > 240 {
                format!("{}…", &clean[..240])
            } else {
                clean
            }
        };
        out.push(format!("{direction} {} :: {name}: {shown}", strip_query(url)));
    }
    out
}

/// Masks `xoxc-`/`xoxd-` tokens anywhere in a string.
fn redact_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find("xox") {
        let (head, tail) = rest.split_at(pos);
        out.push_str(head);
        let is_tok = tail.as_bytes().get(3).is_some_and(|b| *b == b'-')
            && matches!(tail.as_bytes().get(2), Some(b'c') | Some(b'd') | Some(b'b') | Some(b'p'));
        if is_tok {
            out.push_str("<redacted>");
            let end = tail
                .char_indices()
                .skip(4)
                .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '%'))
                .map(|(i, _)| i)
                .unwrap_or(tail.len());
            rest = &tail[end..];
        } else {
            out.push_str(&tail[..3]);
            rest = &tail[3..];
        }
    }
    out.push_str(rest);
    out
}

/// True for the page that passes a finished sign-in to the desktop app.
/// Takes the `host/path` form produced by [`strip_query`].
fn is_desktop_handoff(stripped: &str) -> bool {
    match stripped.split_once('/') {
        Some((host, path)) => host.ends_with(".slack.com") && path.starts_with("ssb/"),
        None => false,
    }
}

fn strip_query(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(parsed) => {
            let host = parsed.host_str().unwrap_or("");
            format!("{}{}", host, parsed.path())
        }
        Err(_) => "(unparseable-url)".to_string(),
    }
}

fn normalize_workspace(ws: &str) -> String {
    ws.trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string()
}

fn start_url(workspace: Option<&str>) -> String {
    match workspace {
        Some(ws) => format!("https://{}/", normalize_workspace(ws)),
        None => "https://slack.com/signin".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_choice_follows_the_login_into_the_app() {
        let t =
            |url: &str, ws: &str| json!({"type": "page", "url": url, "webSocketDebuggerUrl": ws});
        // The `get-started` window is still open, but the login went on in
        // another one: the page inside the app wins.
        let targets = json!([
            t("https://slack.com/get-started", "ws://old"),
            t("https://app.slack.com/client/T1/C1", "ws://app"),
        ]);
        assert_eq!(
            pick_page_ws(&targets, Some("acme-1.slack.com")).as_deref(),
            Some("ws://app")
        );
        // Before the app: the workspace's own address beats Slack's marketing pages.
        let targets = json!([
            t("https://slack.com/intl/it-it/", "ws://home"),
            t("https://acme-1.slack.com/sign_in_with_password", "ws://ws"),
        ]);
        assert_eq!(
            pick_page_ws(&targets, Some("acme-1.slack.com")).as_deref(),
            Some("ws://ws")
        );
        // Nothing better: any Slack page, as before.
        assert_eq!(pick_page_ws(&targets, None).as_deref(), Some("ws://home"));
    }

    #[cfg(unix)]
    #[test]
    fn browser_selection_supports_edge_and_explicit_override() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let chrome = dir.path().join("google-chrome");
        let edge = dir.path().join("microsoft-edge");
        std::fs::write(&chrome, "").unwrap();
        std::fs::write(&edge, "").unwrap();
        std::fs::set_permissions(&chrome, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&edge, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = dir.path().as_os_str();
        assert_eq!(find_browser_in(None, Some(path)), Some(chrome));
        assert_eq!(
            find_browser_in(Some(std::ffi::OsStr::new("microsoft-edge")), Some(path)),
            Some(edge.clone())
        );
        assert_eq!(find_browser_in(Some(edge.as_os_str()), None), Some(edge));
        assert_eq!(
            find_browser_in(Some(std::ffi::OsStr::new("missing")), Some(path)),
            None
        );
    }

    #[test]
    fn finds_token_in_form_body() {
        let body = "token=xoxc-1234-abcdef&foo=bar";
        assert_eq!(
            find_xoxc(&percent_decode(body)).as_deref(),
            Some("xoxc-1234-abcdef")
        );
    }

    #[test]
    fn finds_token_in_authorization_header() {
        assert_eq!(
            find_xoxc("Bearer xoxc-999-xyz").as_deref(),
            Some("xoxc-999-xyz")
        );
    }

    #[test]
    fn decodes_percent_encoded_token() {
        let body = "token=xoxc-12%2D34-abc";
        assert_eq!(
            find_xoxc(&percent_decode(body)).as_deref(),
            Some("xoxc-12-34-abc")
        );
    }

    #[test]
    fn ignores_bare_needle() {
        assert_eq!(find_xoxc("hello xoxc- world"), None);
        assert_eq!(find_xoxc("nothing here"), None);
    }

    #[test]
    fn scans_request_url_postdata_and_headers() {
        let request = serde_json::json!({
            "url": "https://example.slack.com/api/foo",
            "postData": "token=xoxc-abc-123&x=1",
            "headers": { "Authorization": "Bearer xoxc-should-not-win" }
        });
        assert_eq!(scan_request(&request).as_deref(), Some("xoxc-abc-123"));
    }
}
