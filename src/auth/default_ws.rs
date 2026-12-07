//! Which workspace `slaq gui` / `slaq tui` open without `--workspace` (#4).
//!
//! The keychain cannot list what it holds, so the choice is a small pointer
//! file next to the credentials: `~/.config/slaq/default-workspace`, one line,
//! the workspace host. It holds no secret.
//!
//! The rules keep an existing account from being silently replaced:
//! - a login records its workspace only when there is no pointer yet, or the
//!   pointer names a workspace whose session is gone;
//! - a logout removes the pointer when it names that workspace;
//! - without a pointer, the legacy `app.slack.com` key (where a login without
//!   `--workspace` has always stored) is still tried.

use std::path::{Path, PathBuf};

/// The key used by a login without `--workspace`, before the pointer existed.
pub const LEGACY_KEY: &str = "app.slack.com";

/// `https://acme.slack.com/` and `acme.slack.com` are the same workspace:
/// credentials are stored under the bare host.
pub fn normalize(ws: &str) -> String {
    ws.trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string()
}

/// The keys a workspace may have been stored under, most likely first: the
/// bare host, then the `https://host/` form that `slaq login --from-desktop`
/// used before 0.11.1 (it stored `auth.test`'s URL as is).
pub fn lookup_keys(ws: &str) -> Vec<String> {
    let host = normalize(ws);
    let mut keys = vec![host.clone(), format!("https://{host}/")];
    if !keys.iter().any(|k| k == ws) {
        keys.push(ws.to_string());
    }
    keys
}

fn pointer(dir: &Path) -> PathBuf {
    dir.join("default-workspace")
}

/// The workspace the pointer names, if any.
pub fn read(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(pointer(dir)).ok()?;
    let ws = normalize(text.lines().next()?);
    (!ws.is_empty()).then_some(ws)
}

/// Records `ws` as the default unless a usable one is already there.
/// `usable` tells whether a workspace still has a session.
pub fn remember(dir: &Path, ws: &str, usable: impl Fn(&str) -> bool) -> std::io::Result<()> {
    let ws = normalize(ws);
    if let Some(current) = read(dir) {
        if current == ws || usable(&current) {
            return Ok(());
        }
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(pointer(dir), format!("{ws}\n"))
}

/// Drops the pointer if it names `ws` (a logout of the default workspace).
pub fn forget(dir: &Path, ws: &str) -> std::io::Result<()> {
    if read(dir).as_deref() == Some(normalize(ws).as_str()) {
        std::fs::remove_file(pointer(dir))?;
    }
    Ok(())
}

/// The workspaces to try, in order, when none was given.
pub fn candidates(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = read(dir).into_iter().collect();
    if !out.iter().any(|w| w == LEGACY_KEY) {
        out.push(LEGACY_KEY.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_hosts_are_one_workspace() {
        assert_eq!(normalize("https://acme.slack.com/"), "acme.slack.com");
        assert_eq!(normalize(" acme.slack.com "), "acme.slack.com");
        assert_eq!(
            lookup_keys("acme.slack.com"),
            vec!["acme.slack.com", "https://acme.slack.com/"]
        );
        assert_eq!(
            lookup_keys("https://acme.slack.com/"),
            vec!["acme.slack.com", "https://acme.slack.com/"]
        );
    }

    #[test]
    fn the_first_login_becomes_the_default() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(candidates(dir.path()), vec![LEGACY_KEY]);
        remember(dir.path(), "https://acme.slack.com/", |_| true).unwrap();
        assert_eq!(read(dir.path()).as_deref(), Some("acme.slack.com"));
        assert_eq!(candidates(dir.path()), vec!["acme.slack.com", LEGACY_KEY]);
    }

    #[test]
    fn a_working_default_is_not_replaced_by_another_account() {
        let dir = tempfile::tempdir().unwrap();
        remember(dir.path(), "acme.slack.com", |_| true).unwrap();
        remember(dir.path(), "other.slack.com", |_| true).unwrap();
        assert_eq!(read(dir.path()).as_deref(), Some("acme.slack.com"));
    }

    #[test]
    fn a_default_whose_session_is_gone_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        remember(dir.path(), "acme.slack.com", |_| true).unwrap();
        remember(dir.path(), "other.slack.com", |ws| ws != "acme.slack.com").unwrap();
        assert_eq!(read(dir.path()).as_deref(), Some("other.slack.com"));
    }

    #[test]
    fn logging_out_of_the_default_drops_the_pointer_only_then() {
        let dir = tempfile::tempdir().unwrap();
        remember(dir.path(), "acme.slack.com", |_| true).unwrap();
        forget(dir.path(), "other.slack.com").unwrap();
        assert_eq!(read(dir.path()).as_deref(), Some("acme.slack.com"));
        forget(dir.path(), "https://acme.slack.com/").unwrap();
        assert_eq!(read(dir.path()), None);
        assert_eq!(candidates(dir.path()), vec![LEGACY_KEY]);
    }
}
