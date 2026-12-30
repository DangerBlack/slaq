//! Embedded webview login (optional, behind the `webview-login` feature).
//!
//! Opens an in-app Slack sign-in window using the system webview through `wry`
//! (WebKitGTK on Linux, WKWebView on macOS, WebView2 on Windows), then captures
//! the session the same way the external-browser flow does and stores it.
//!
//! On Windows the embedded engine is Chromium-based and would otherwise bind
//! the session with Device Bound Session Credentials, so DBSC is disabled for
//! this window through the `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` environment
//! variable. That yields an unbound session that works from slaq's own HTTP
//! client, exactly like the external-browser path.
//!
//! The `xoxc` token is read from the page's `localConfig_v2` by an injected
//! script that posts it back over the webview IPC channel; the `d` cookie is
//! read from the webview's own cookie store. The window closes itself once both
//! are captured.

use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

/// Message the injected script sends back over IPC: the captured token.
#[derive(Debug)]
enum UserEvent {
    Token(String),
    Navigate(String),
}

/// Injected on every page. Polls `localConfig_v2` for the `xoxc` token and
/// posts it once over the webview IPC bridge. Harmless on pages without it.
const EXTRACT_JS: &str = r#"(function () {
  if (window.__slaq_hooked) return;
  window.__slaq_hooked = true;
  var post = function () {
    try {
      var raw = localStorage.getItem('localConfig_v2');
      if (!raw) return false;
      var m = raw.match(/xoxc-[A-Za-z0-9-]+/);
      if (m && window.ipc && window.ipc.postMessage) {
        window.ipc.postMessage(m[0]);
        return true;
      }
    } catch (e) {}
    return false;
  };
  if (!post()) {
    var iv = setInterval(function () { if (post()) clearInterval(iv); }, 1000);
  }
})();"#;

/// Diagnostic (debug only): reports each frame's URL, its child iframes and
/// their `src`/`sandbox`, and whether it has an opener, back over IPC. Shows
/// what a blocked `about:blank` frame actually is without CDP access.
const DIAG_JS: &str = r#"(function () {
  if (window.__slaq_diag) return;
  window.__slaq_diag = true;
  var report = function () {
    try {
      var info = { href: location.href, top: window === window.top, opener: !!window.opener, frames: [] };
      var ifr = document.querySelectorAll('iframe');
      for (var i = 0; i < ifr.length; i++) {
        info.frames.push({ src: ifr[i].src || '(empty)', sandbox: ifr[i].getAttribute('sandbox'), name: ifr[i].name || null });
      }
      if (window.ipc && window.ipc.postMessage) window.ipc.postMessage('DIAG:' + JSON.stringify(info));
    } catch (e) {
      if (window.ipc && window.ipc.postMessage) window.ipc.postMessage('DIAG-ERR:' + e.message);
    }
  };
  if (document.readyState !== 'loading') report();
  document.addEventListener('DOMContentLoaded', report);
  setTimeout(report, 2500);
  setTimeout(report, 6000);
})();"#;

/// Run the embedded webview login for an optional workspace.
pub fn run(workspace: Option<String>) -> Result<()> {
    let debug = std::env::var("SLAQ_WEBVIEW_DEBUG")
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    eprintln!("webview: starting sign-in window (DBSC disabled on Windows)");
    if debug {
        eprintln!("webview: devtools + remote debugging on http://127.0.0.1:9333");
    }
    configure_webview2(debug);

    let start = start_url(workspace.as_deref());
    let store_ws = workspace
        .map(|w| normalize_workspace(&w))
        .unwrap_or_else(|| "app.slack.com".to_string());

    let mut builder = EventLoopBuilder::<UserEvent>::with_user_event();
    // Let the event loop run off the main thread (we are on a blocking worker).
    // macOS requires the main thread, so the webview login is Windows/Linux for
    // now; the feature simply is not offered there yet.
    #[cfg(windows)]
    {
        use tao::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use tao::platform::unix::EventLoopBuilderExtUnix;
        builder.with_any_thread(true);
    }
    let mut event_loop = builder.build();
    let proxy = event_loop.create_proxy();
    let nav_proxy = proxy.clone();

    let window = WindowBuilder::new()
        .with_title("Sign in to Slack")
        .with_inner_size(tao::dpi::LogicalSize::new(480.0, 760.0))
        .build(&event_loop)?;

    // Present a plain desktop-Chrome user agent. WebView2's default UA carries
    // `Edg/` and an embedded-webview marker, and Google serves a degraded,
    // script-sandboxed 2FA page to that; a vanilla Chrome UA gets the normal
    // sign-in flow.
    const CHROME_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
         AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";

    let init_script = if debug {
        format!("{EXTRACT_JS}\n{DIAG_JS}")
    } else {
        EXTRACT_JS.to_string()
    };

    let webview = WebViewBuilder::new()
        .with_user_agent(CHROME_UA)
        .with_devtools(debug)
        .with_url(start)
        .with_initialization_script(init_script)
        .with_ipc_handler(move |req| {
            let body = req.body().to_string();
            if body.starts_with("xoxc-") {
                let _ = proxy.send_event(UserEvent::Token(body));
            } else if body.starts_with("DIAG") {
                eprintln!("webview: {body}");
            }
        })
        .with_new_window_req_handler(move |url, _| {
            // After sign-in, Slack opens the client in a new window (the
            // `.../login/z-app-…` completion URL, then the client). We have no
            // second window, so follow it in the main one instead of letting a
            // popup open; that lands on the client where the token is read.
            if debug {
                eprintln!("webview: new-window request -> {url}");
            }
            if url.contains("slack.com") {
                // That popup URL redirects to a `slack://` deep link that opens
                // the desktop app. Skip it and load the web client directly,
                // where the session is live and the token can be read.
                let _ = nav_proxy
                    .send_event(UserEvent::Navigate("https://app.slack.com/client".to_string()));
            }
            wry::NewWindowResponse::Deny
        })
        .with_navigation_handler(|url| {
            // Keep everything inside the webview: refuse the `slack://` desktop
            // hand-off (and any other non-web scheme) so the OS never launches
            // the installed Slack app mid-login.
            let web = url.starts_with("http://") || url.starts_with("https://");
            if !web {
                eprintln!("webview: blocked non-web navigation -> {url}");
            }
            web
        })
        .build(&window)?;
    eprintln!("webview: window open, waiting for sign-in…");

    let deadline = Instant::now() + Duration::from_secs(300);
    let mut token: Option<String> = None;
    let mut closed = false;

    // The loop only decides *when* to stop (token captured, window closed, or
    // timeout). Reading the cookie calls `webview.cookies()`, which pumps the
    // WebView2 message loop and would re-enter this handler — so the capture is
    // done once, after the loop returns, not inside it.
    use tao::platform::run_return::EventLoopExtRunReturn;
    event_loop.run_return(|event, _target, control_flow| {
        // Keep the window alive for as long as the webview borrows its handle.
        let _ = &window;
        *control_flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(500));

        match event {
            Event::UserEvent(UserEvent::Token(tok)) => {
                if token.is_none() {
                    token = Some(tok);
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(UserEvent::Navigate(url)) => {
                eprintln!("webview: following sign-in redirect into the main window");
                let _ = webview.load_url(&url);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                closed = true;
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }

        if Instant::now() >= deadline {
            *control_flow = ControlFlow::Exit;
        }
    });

    if closed {
        anyhow::bail!("login window closed before sign-in completed");
    }
    let token = token.ok_or_else(|| anyhow!("timed out before the session was captured"))?;
    let cookie =
        d_cookie(&webview).ok_or_else(|| anyhow!("signed in, but no `d` cookie was found"))?;
    eprintln!("webview: captured token + cookie, storing session");
    crate::auth::store_credentials(&store_ws, &token, &cookie)
        .map_err(|e| anyhow!("failed to store credentials: {e}"))?;
    Ok(())
}

/// Read the `d` session cookie from the webview's cookie store.
fn d_cookie(webview: &wry::WebView) -> Option<String> {
    let cookies = webview.cookies().ok()?;
    cookies
        .into_iter()
        .find(|c| {
            c.name() == "d"
                && c.domain()
                    .map(|d| d.trim_start_matches('.').ends_with("slack.com"))
                    .unwrap_or(false)
        })
        .map(|c| c.value().to_string())
}

/// Configure the embedded WebView2 through its additional-arguments env var:
/// disable DBSC (so the minted session is not device-bound) and, when `debug`,
/// open a CDP remote-debugging port for inspection. No-op off Windows (WebKit
/// engines implement neither this env var nor DBSC).
fn configure_webview2(debug: bool) {
    #[cfg(windows)]
    {
        const KEY: &str = "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS";
        let mut args = vec!["--disable-features=DeviceBoundSessions".to_string()];
        if debug {
            args.push("--remote-debugging-port=9333".to_string());
        }
        let joined = args.join(" ");
        let value = match std::env::var(KEY) {
            Ok(existing) if !existing.is_empty() => format!("{existing} {joined}"),
            _ => joined,
        };
        // Safe: single-threaded setup before the event loop and webview start.
        unsafe { std::env::set_var(KEY, value) };
    }
    #[cfg(not(windows))]
    let _ = debug;
}

fn start_url(workspace: Option<&str>) -> String {
    match workspace {
        Some(ws) => format!("https://{}/", normalize_workspace(ws)),
        None => "https://slack.com/signin".to_string(),
    }
}

fn normalize_workspace(ws: &str) -> String {
    ws.trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string()
}
