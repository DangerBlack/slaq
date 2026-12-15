//! The log on disk (#75).
//!
//! Besides the terminal, every line goes to a file under
//! `$XDG_DATA_HOME/slaq/logs/` (`~/.local/share/slaq/logs/`), one file a day,
//! the last [`KEEP`] kept. A bug report then has its evidence even when slaq
//! was started from the menu and nobody kept the terminal. The folder is
//! inside slaq's data dir, which mods cannot reach.
//!
//! The content is the terminal's at INFO: ids, call states, errors. The file
//! stays at INFO whatever `RUST_LOG` says: nothing logs message text, tokens
//! or cookies at that level, while debug and trace may.

use std::path::PathBuf;

/// Days of logs kept.
pub const KEEP: usize = 7;

/// Where the logs go: `$XDG_DATA_HOME/slaq/logs`, else
/// `~/.local/share/slaq/logs`. `None` with neither set.
pub fn dir() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_DATA_HOME") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => PathBuf::from(std::env::var_os("HOME").filter(|v| !v.is_empty())?)
            .join(".local")
            .join("share"),
    };
    Some(base.join("slaq").join("logs"))
}

/// The daily file writer, or `None` if the folder cannot be made: then slaq
/// logs to the terminal only, as before, rather than not starting.
pub fn appender() -> Option<tracing_appender::rolling::RollingFileAppender> {
    let dir = dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    // Ids, call states and errors are nobody else's business: private, like
    // the cache's folder, even on a first run that never opens the cache.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for d in [Some(dir.as_path()), dir.parent()].into_iter().flatten() {
            let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
        }
    }
    tracing_appender::rolling::RollingFileAppender::builder()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("slaq")
        .filename_suffix("log")
        .max_log_files(KEEP)
        .build(&dir)
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The logs live under slaq's data dir: the same root as the cache, which
    /// the mods' file sandbox already denies.
    #[test]
    fn the_logs_sit_next_to_the_cache() {
        let logs = dir().expect("HOME is set in tests");
        let cache = crate::store::Store::default_path().unwrap();
        assert_eq!(logs.parent(), cache.parent());
        assert!(logs.ends_with("slaq/logs"));
    }
}
