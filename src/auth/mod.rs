//! Authentication module — xoxc/xoxd credential extraction and storage.
//!
//! Slack's desktop/web clients authenticate using a pair of secrets:
//! - `xoxc`: A session token (Bearer token for API requests)
//! - `xoxd`: The `d` httpOnly cookie (sent with every request)
//!
//! These can be:
//! 1. Extracted from Slack Desktop's LevelDB + SQLite cookie store
//! 2. Provided manually by the user
//! 3. Stored securely in the OS keychain

#[cfg(any(target_os = "linux", windows))]
mod browser;
pub mod cookie;
pub mod default_ws;
#[cfg(target_os = "linux")]
mod linux_leveldb;
pub mod token;
#[cfg(feature = "webview-login")]
pub mod webview;

/// Complete the login by driving the installed Chromium/Chrome over CDP
/// (`slaq login --browser`).
///
/// Linux and Windows: it launches a dedicated temporary profile, follows the
/// OAuth flow and returns the session secrets, which are stored like the manual
/// path. Other platforms report that the path is not implemented yet.
pub async fn login_via_browser(workspace: Option<&str>) -> Result<()> {
    #[cfg(any(target_os = "linux", windows))]
    {
        browser::run(workspace).await
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = workspace;
        anyhow::bail!(
            "`login --browser` is not implemented yet on this platform (needs Chromium/Chrome)"
        )
    }
}

use anyhow::{Context, Result};
pub use token::Credentials;
use tracing::info;

/// Load the stored credentials of a workspace.
///
/// With `None` (no `--workspace`) it opens the default workspace: the one the
/// first login recorded (see [`default_ws`]), else the legacy `app.slack.com`
/// key. A workspace given as a URL or as a host finds the same session.
pub fn load_credentials(workspace: Option<&str>) -> Result<Credentials> {
    let wanted: Vec<String> = match workspace {
        Some(ws) => vec![ws.to_string()],
        None => token::config_dir()
            .map(|d| default_ws::candidates(&d))
            .unwrap_or_else(|_| vec![default_ws::LEGACY_KEY.to_string()]),
    };
    let mut last = None;
    for ws in &wanted {
        info!("Loading credentials for workspace: {ws}");
        for key in default_ws::lookup_keys(ws) {
            match token::load_credentials(&key) {
                Ok(creds) => return Ok(creds),
                Err(e) => last = Some(e),
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("no workspace to load")))
        .context("Failed to load credentials")
}

/// Whether a workspace still has a stored session (any of its key forms).
fn has_session(ws: &str) -> bool {
    default_ws::lookup_keys(ws)
        .iter()
        .any(|k| token::load_credentials(k).is_ok())
}

/// Store a workspace's credentials, under its bare host, and make it the
/// default workspace if there is no usable one yet.
pub fn store_credentials(workspace: &str, xoxc: &str, xoxd: &str) -> Result<()> {
    let key = default_ws::normalize(workspace);
    info!("Storing credentials for workspace: {key}");
    token::store_credentials(&key, xoxc, xoxd).context("Failed to store credentials")?;
    if let Ok(dir) = token::config_dir() {
        if let Err(e) = default_ws::remember(&dir, &key, has_session) {
            tracing::warn!("could not record the default workspace: {e}");
        }
    }
    Ok(())
}

/// Removes the stored session for a workspace: logout. Every key form it may
/// sit under goes, and so does the default-workspace pointer if it named it.
pub fn delete_credentials(workspace: &str) -> Result<()> {
    info!("Removing credentials for workspace: {workspace}");
    for key in default_ws::lookup_keys(workspace) {
        token::delete_credentials(&key)?;
    }
    if let Ok(dir) = token::config_dir() {
        if let Err(e) = default_ws::forget(&dir, workspace) {
            tracing::warn!("could not clear the default workspace: {e}");
        }
    }
    Ok(())
}

/// Extract credentials from Slack Desktop's local storage and store them.
pub async fn extract_from_desktop() -> Result<Credentials> {
    info!("Extracting credentials from Slack Desktop...");

    let slack_dir = detect_slack_dir()?;
    info!("Found Slack Desktop at: {slack_dir:?}");

    let xoxd = cookie::extract_d_cookie(&slack_dir)
        .context("Failed to extract d cookie from Slack Desktop")?;

    let teams = token::extract_from_leveldb(&slack_dir)
        .context("Failed to extract tokens from Slack Desktop LevelDB")?;

    if teams.is_empty() {
        anyhow::bail!("No teams found in Slack Desktop LevelDB");
    }

    // Resolve workspace URLs and store each team's credentials.
    let mut first_verified: Option<Credentials> = None;
    for team in &teams {
        let ws = if team.url.is_empty() {
            anyhow::bail!(
                "Could not resolve workspace URL for token; \
                 try providing --workspace manually"
            );
        } else {
            &team.url
        };

        let creds = Credentials {
            xoxc: team.token.clone(),
            xoxd: xoxd.clone(),
            workspace_url: ws.clone(),
            user_id: team.user_id.clone(),
            team_id: team.team_id.clone(),
        };

        // Verify and store
        let client = crate::api::Client::new(creds.clone());
        match client.auth_test().await {
            Ok(auth) => {
                let final_creds = Credentials {
                    user_id: auth.user_id,
                    team_id: auth.team_id,
                    workspace_url: auth.url,
                    ..creds
                };
                store_credentials(
                    &final_creds.workspace_url,
                    &final_creds.xoxc,
                    &final_creds.xoxd,
                )?;
                info!("Stored credentials for {}", final_creds.workspace_url);
                if first_verified.is_none() {
                    first_verified = Some(final_creds);
                }
            }
            Err(e) => {
                tracing::warn!("Skipping team {}: auth test failed: {e}", team.url);
            }
        }
    }

    first_verified.context("No desktop workspace session could be verified")
}

fn detect_slack_dir() -> Result<std::path::PathBuf> {
    let home = std::env::var("HOME").context("HOME not set")?;

    // Check common Linux paths for Slack Desktop
    let candidates = vec![
        format!("{home}/.config/Slack"),
        format!("{home}/snap/slack/current/.config/Slack"),
        format!("{home}/.var/app/com.slack.Slack/config/Slack"),
    ];

    for path in &candidates {
        let p = std::path::Path::new(path);
        if p.join("Local Storage").join("leveldb").exists() || p.join("Cookies").exists() {
            return Ok(p.to_path_buf());
        }
    }

    anyhow::bail!(
        "Could not find Slack Desktop config directory. \
         Tried: {:?}. Is Slack Desktop installed and logged in?",
        candidates
    )
}
