//! Configuration, from the environment only.
//!
//! - `SW_BASE_URL`: the server, e.g. `https://stockwatcher.wavystyle.io` (the default) or
//!   `http://127.0.0.1:8790` for a local dev server. `/api/*` and `/ws` are derived from it.
//! - `SW_TOKEN`: the server's `STOCKWATCHER_API_TOKEN`. When unset, `SW_ENV_FILE` names a
//!   dotenv file to read `STOCKWATCHER_API_TOKEN=` from (the repo's gitignored `.env`), so the
//!   token never has to be copied into the MCP client's own config. Never logged or echoed.
//! - `SW_MCP_LEVEL`: `full` (default, owner 2026-12-25: "full control of the platform"),
//!   `replay` or `read`, an opt-down for sessions that should only look (crate::tools::LEVELS).
//! - `SW_MCP_LOG`: the actions log path; default `%LOCALAPPDATA%\stockwatcher-mcp\actions.log`.

use std::path::PathBuf;

pub const DEFAULT_BASE_URL: &str = "https://stockwatcher.wavystyle.io";

/// What the MCP may do. Ordered: each level includes the ones below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Look only: every HTTP read, the WS reads and `watch`.
    Read,
    /// Also drive the replay (practice) market: play, pause, step, seek, speed, day.
    Replay,
    /// Also write: synced settings, paper orders, push registrations, desktop notify opt-ins.
    Full,
}

impl Level {
    pub fn parse(raw: Option<&str>) -> Result<Level, String> {
        let s = raw
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        match s.as_str() {
            "" | "full" => Ok(Level::Full),
            "replay" => Ok(Level::Replay),
            "read" => Ok(Level::Read),
            other => Err(format!(
                "SW_MCP_LEVEL must be read, replay or full, got {other:?}"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Level::Read => "read",
            Level::Replay => "replay",
            Level::Full => "full",
        }
    }
}

#[derive(Clone)]
pub struct Config {
    /// No trailing slash.
    pub base: String,
    pub token: Option<String>,
    pub level: Level,
    pub log_path: PathBuf,
}

// By hand, so the token can never reach a log line through `{:?}`.
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("base", &self.base)
            .field("token", &self.token.as_ref().map(|_| "<set>"))
            .field("level", &self.level)
            .field("log_path", &self.log_path)
            .finish()
    }
}

impl Config {
    pub fn from_env() -> Result<Config, String> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Config, String> {
        let base = get("SW_BASE_URL")
            .map(|s| s.trim().trim_end_matches('/').to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_owned());
        if !base.starts_with("https://") && !base.starts_with("http://") {
            return Err("SW_BASE_URL must start with http:// or https://".into());
        }
        let token =
            match get("SW_TOKEN")
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
            {
                Some(t) => Some(t),
                None => match get("SW_ENV_FILE").filter(|p| !p.trim().is_empty()) {
                    Some(path) => {
                        let text = std::fs::read_to_string(path.trim())
                            .map_err(|e| format!("SW_ENV_FILE could not be read: {e}"))?;
                        Some(token_from_dotenv(&text).ok_or(
                            "SW_ENV_FILE has no STOCKWATCHER_API_TOKEN= line with a value",
                        )?)
                    }
                    None => None,
                },
            };
        let level = Level::parse(get("SW_MCP_LEVEL").as_deref())?;
        let log_path = get("SW_MCP_LOG")
            .filter(|p| !p.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let root = get("LOCALAPPDATA")
                    .map(PathBuf::from)
                    .or_else(|| get("HOME").map(|h| PathBuf::from(h).join(".local/share")))
                    .unwrap_or_else(|| PathBuf::from("."));
                root.join("stockwatcher-mcp").join("actions.log")
            });
        Ok(Config {
            base,
            token,
            level,
            log_path,
        })
    }

    /// `/ws` on the same host: http -> ws, https -> wss.
    pub fn ws_url(&self) -> String {
        if let Some(rest) = self.base.strip_prefix("https://") {
            format!("wss://{rest}/ws")
        } else {
            let rest = self.base.strip_prefix("http://").unwrap_or(&self.base);
            format!("ws://{rest}/ws")
        }
    }
}

/// The value of the first `STOCKWATCHER_API_TOKEN=` line (quotes and `export ` allowed).
pub fn token_from_dotenv(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        let line = line.strip_prefix("export ").unwrap_or(line);
        let v = line.strip_prefix("STOCKWATCHER_API_TOKEN=")?;
        let v = v.trim().trim_matches('"').trim_matches('\'').trim();
        (!v.is_empty()).then(|| v.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(pairs: &[(&str, &str)]) -> Result<Config, String> {
        let m: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_lookup(|k| m.get(k).cloned())
    }

    #[test]
    fn level_defaults_to_full_and_parses_the_opt_downs() {
        assert_eq!(Level::parse(None), Ok(Level::Full));
        assert_eq!(Level::parse(Some(" Read ")), Ok(Level::Read));
        assert_eq!(Level::parse(Some("replay")), Ok(Level::Replay));
        assert!(Level::parse(Some("admin")).is_err());
        assert!(Level::Read < Level::Replay && Level::Replay < Level::Full);
    }

    #[test]
    fn base_and_ws_url() {
        let c = cfg(&[]).unwrap();
        assert_eq!(c.base, DEFAULT_BASE_URL);
        assert_eq!(c.ws_url(), "wss://stockwatcher.wavystyle.io/ws");
        let c = cfg(&[("SW_BASE_URL", "http://127.0.0.1:8790/")]).unwrap();
        assert_eq!(c.ws_url(), "ws://127.0.0.1:8790/ws");
        assert!(cfg(&[("SW_BASE_URL", "ftp://x")]).is_err());
    }

    #[test]
    fn token_from_env_file_and_never_in_debug() {
        assert_eq!(
            token_from_dotenv("A=1\nexport STOCKWATCHER_API_TOKEN=\"abc\"\n"),
            Some("abc".into())
        );
        assert_eq!(token_from_dotenv("STOCKWATCHER_API_TOKEN=\n"), None);
        let c = cfg(&[("SW_TOKEN", "secret-value-123")]).unwrap();
        assert!(!format!("{c:?}").contains("secret-value-123"));
    }
}
