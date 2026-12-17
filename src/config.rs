use std::path::PathBuf;

pub struct Config {
    pub host: String,
    pub port: u16,
    pub token: Option<String>,
    pub roots: Vec<PathBuf>,
    pub worktrees: PathBuf,
    pub chats: PathBuf,
    pub attachments: PathBuf,
    pub db: PathBuf,
    pub scrollback_lines: usize,
    pub home: PathBuf,
    /// GitHub `owner/name` whose releases Lemon checks for updates.
    pub repo: String,
    pub update_check: bool,
}

pub fn expand_tilde(p: &str, home: &std::path::Path) -> PathBuf {
    if p == "~" {
        home.to_path_buf()
    } else if let Some(rest) = p.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(p)
    }
}

impl Config {
    pub fn from_env() -> Config {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let home = PathBuf::from(var("HOME").unwrap_or_else(|| "/".into()));
        let roots = var("LEMON_ROOTS")
            .unwrap_or_else(|| "~/dev".into())
            .split(':')
            .filter(|s| !s.trim().is_empty())
            .map(|s| expand_tilde(s.trim(), &home))
            .collect();
        let worktrees = expand_tilde(
            &var("LEMON_WORKTREES").unwrap_or_else(|| "~/.lemon/worktrees".into()),
            &home,
        );
        let chats = expand_tilde(
            &var("LEMON_CHATS").unwrap_or_else(|| "~/.lemon/chats".into()),
            &home,
        );
        let attachments = expand_tilde(
            &var("LEMON_ATTACHMENTS").unwrap_or_else(|| "~/.lemon/attachments".into()),
            &home,
        );
        let db = expand_tilde(&var("LEMON_DB").unwrap_or_else(|| "~/.lemon/lemon.db".into()), &home);
        Config {
            host: var("HOST").unwrap_or_else(|| "127.0.0.1".into()),
            port: var("PORT").and_then(|p| p.parse().ok()).unwrap_or(3456),
            token: var("LEMON_TOKEN"),
            roots,
            worktrees,
            chats,
            attachments,
            db,
            scrollback_lines: var("LEMON_SCROLLBACK_LINES")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(crate::shell::DEFAULT_SCROLLBACK_LINES),
            repo: var("LEMON_REPO").unwrap_or_else(|| "albersola/lemon".into()),
            update_check: !var("LEMON_UPDATE_CHECK")
                .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no")),
            home,
        }
    }
}
