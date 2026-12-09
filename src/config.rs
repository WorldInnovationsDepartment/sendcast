//! Instance configuration, read from environment variables with defaults.
//! Every variable is documented in `docs/configuration.md`. Variables may also come from
//! the settings file (`~/.config/sendcast/env`); the process environment wins over it.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;

use chrono_tz::Tz;

/// The values an instance runs with.
#[derive(Debug, Clone)]
pub struct Config {
    /// Where the database, secret key and media live.
    pub data_dir: PathBuf,
    /// Address the HTTP server listens on.
    pub listen: SocketAddr,
    /// The one address people and platforms use to reach this instance.
    pub public_url: String,
    /// Time zone the composer shows and accepts times in, until setup stores one.
    pub time_zone: Tz,
    /// How long after its time a missed target is still published on start, in seconds.
    pub grace_secs: i64,
    /// Upper bound for stored media, in bytes.
    pub storage_limit: u64,
    /// Days after the last use before a published file is deleted.
    pub media_retention_days: i64,
    /// Secret key given through the environment instead of the key file (base64 or hex).
    pub secret_key: Option<String>,
    /// Base address of the OpenAI API, for image generation (a proxy or a test stand-in).
    pub openai_url: String,
    /// Base address of the Google AI (Gemini) API, for image generation.
    pub google_ai_url: String,
}

pub const DEFAULT_OPENAI_URL: &str = "https://api.openai.com";
pub const DEFAULT_GOOGLE_AI_URL: &str = "https://generativelanguage.googleapis.com";

#[derive(Debug, thiserror::Error, PartialEq)]
#[error("{var}: {message}")]
pub struct ConfigError {
    pub var: &'static str,
    pub message: String,
}

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8484";

impl Config {
    /// Read the configuration from the process environment and the settings file.
    pub fn from_env() -> Result<Config, ConfigError> {
        let vars = with_settings_file(std::env::vars().collect())?;
        Config::from_map(&vars)
    }

    /// Read the configuration from a map of variables (used by tests and `from_env`).
    pub fn from_map(vars: &HashMap<String, String>) -> Result<Config, ConfigError> {
        let get = |k: &str| vars.get(k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());

        let data_dir = match get("SENDCAST_DATA_DIR") {
            Some(d) => PathBuf::from(d),
            None => default_data_dir(vars),
        };

        let listen_raw = get("SENDCAST_LISTEN").unwrap_or_else(|| DEFAULT_LISTEN.to_string());
        let listen: SocketAddr = listen_raw.parse().map_err(|_| ConfigError {
            var: "SENDCAST_LISTEN",
            message: format!("'{listen_raw}' is not an address and port, for example 127.0.0.1:8484"),
        })?;

        let public_url = match get("SENDCAST_PUBLIC_URL") {
            Some(u) => {
                let u = u.trim_end_matches('/').to_string();
                if !(u.starts_with("http://") || u.starts_with("https://")) {
                    return Err(ConfigError {
                        var: "SENDCAST_PUBLIC_URL",
                        message: format!("'{u}' must start with http:// or https://"),
                    });
                }
                u
            }
            None => format!("http://{listen}"),
        };

        let tz_raw = get("SENDCAST_TIME_ZONE").unwrap_or_else(|| "UTC".to_string());
        let time_zone: Tz = tz_raw.parse().map_err(|_| ConfigError {
            var: "SENDCAST_TIME_ZONE",
            message: format!("'{tz_raw}' is not an IANA time zone, for example Europe/Kyiv"),
        })?;

        let grace_hours = parse_num(&get, "SENDCAST_GRACE_HOURS", 12)?;
        let storage_mb = parse_num(&get, "SENDCAST_STORAGE_LIMIT_MB", 10_240)?;
        let media_retention_days = parse_num(&get, "SENDCAST_MEDIA_RETENTION_DAYS", 30)?;

        Ok(Config {
            data_dir,
            listen,
            public_url,
            time_zone,
            grace_secs: grace_hours * 3600,
            storage_limit: (storage_mb as u64) * 1024 * 1024,
            media_retention_days,
            secret_key: get("SENDCAST_SECRET_KEY"),
            openai_url: base_url(&get, "SENDCAST_OPENAI_URL", DEFAULT_OPENAI_URL)?,
            google_ai_url: base_url(&get, "SENDCAST_GOOGLE_AI_URL", DEFAULT_GOOGLE_AI_URL)?,
        })
    }

    /// A configuration for tests: everything under `dir`, nothing read from the environment.
    pub fn for_dir(dir: impl Into<PathBuf>) -> Config {
        let mut vars = HashMap::new();
        vars.insert("SENDCAST_DATA_DIR".to_string(), dir.into().display().to_string());
        Config::from_map(&vars).expect("defaults are valid")
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("sendcast.db")
    }
    pub fn key_path(&self) -> PathBuf {
        self.data_dir.join("secret.key")
    }
    pub fn media_dir(&self) -> PathBuf {
        self.data_dir.join("media")
    }

    /// Whether the public address uses https.
    pub fn public_https(&self) -> bool {
        self.public_url.starts_with("https://")
    }

    /// Whether the listening address accepts connections from other machines.
    pub fn listens_beyond_localhost(&self) -> bool {
        !self.listen.ip().is_loopback()
    }
}

/// A base web address from a variable, without a trailing slash.
fn base_url(
    get: &impl Fn(&str) -> Option<String>,
    var: &'static str,
    default: &str,
) -> Result<String, ConfigError> {
    let u = get(var).unwrap_or_else(|| default.to_string());
    if !(u.starts_with("http://") || u.starts_with("https://")) {
        return Err(ConfigError { var, message: format!("'{u}' must start with http:// or https://") });
    }
    Ok(u.trim_end_matches('/').to_string())
}

fn parse_num(
    get: &impl Fn(&str) -> Option<String>,
    var: &'static str,
    default: i64,
) -> Result<i64, ConfigError> {
    match get(var) {
        None => Ok(default),
        Some(v) => v
            .parse::<i64>()
            .ok()
            .filter(|n| *n >= 0)
            .ok_or(ConfigError { var, message: format!("'{v}' is not a whole number of 0 or more") }),
    }
}

/// The settings file: `$XDG_CONFIG_HOME/sendcast/env`, else `~/.config/sendcast/env`.
pub fn settings_file(vars: &HashMap<String, String>) -> Option<PathBuf> {
    if let Some(x) = vars.get("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(x).join("sendcast/env"));
    }
    vars.get("HOME").filter(|v| !v.is_empty()).map(|h| PathBuf::from(h).join(".config/sendcast/env"))
}

/// Add the variables of the settings file to `env`, unless `env` already sets them.
/// A missing file adds nothing.
pub fn with_settings_file(mut env: HashMap<String, String>) -> Result<HashMap<String, String>, ConfigError> {
    let Some(path) = settings_file(&env) else { return Ok(env) };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(env),
        Err(e) => {
            return Err(ConfigError {
                var: "settings file",
                message: format!("cannot read {}: {e}", path.display()),
            });
        }
    };
    let pairs = parse_settings(&text).map_err(|line| ConfigError {
        var: "settings file",
        message: format!("{} line {line} is not NAME=value, a # comment or blank", path.display()),
    })?;
    for (k, v) in pairs {
        env.entry(k).or_insert(v);
    }
    Ok(env)
}

/// Parse `NAME=value` lines, `#` comments and blank lines (the systemd `EnvironmentFile`
/// subset). A value may be wrapped in single or double quotes. Err is the 1-based bad line.
fn parse_settings(text: &str) -> Result<Vec<(String, String)>, usize> {
    let mut out = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let (name, value) = line.split_once('=').ok_or(i + 1)?;
        let name = name.trim();
        let valid = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            return Err(i + 1);
        }
        let value = value.trim();
        let value = ['"', '\'']
            .iter()
            .find_map(|q| value.strip_prefix(*q).and_then(|v| v.strip_suffix(*q)))
            .unwrap_or(value);
        out.push((name.to_string(), value.to_string()));
    }
    Ok(out)
}

fn default_data_dir(vars: &HashMap<String, String>) -> PathBuf {
    if let Some(x) = vars.get("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(x).join("sendcast");
    }
    if let Some(h) = vars.get("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(h).join(".local/share/sendcast");
    }
    PathBuf::from("./sendcast-data")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn defaults() {
        let c = Config::from_map(&map(&[("HOME", "/home/a")])).unwrap();
        assert_eq!(c.data_dir, PathBuf::from("/home/a/.local/share/sendcast"));
        assert_eq!(c.listen.to_string(), "127.0.0.1:8484");
        assert_eq!(c.public_url, "http://127.0.0.1:8484");
        assert_eq!(c.time_zone, chrono_tz::UTC);
        assert_eq!(c.grace_secs, 12 * 3600);
        assert_eq!(c.storage_limit, 10_240 * 1024 * 1024);
        assert_eq!(c.media_retention_days, 30);
        assert!(!c.listens_beyond_localhost());
        assert!(!c.public_https());
        assert!(c.secret_key.is_none());
        assert_eq!(c.openai_url, DEFAULT_OPENAI_URL);
        assert_eq!(c.google_ai_url, DEFAULT_GOOGLE_AI_URL);
    }

    #[test]
    fn overrides() {
        let c = Config::from_map(&map(&[
            ("SENDCAST_DATA_DIR", "/srv/sendcast"),
            ("SENDCAST_LISTEN", "0.0.0.0:9000"),
            ("SENDCAST_PUBLIC_URL", "https://pi.tail1234.ts.net/"),
            ("SENDCAST_TIME_ZONE", "Europe/Kyiv"),
            ("SENDCAST_GRACE_HOURS", "2"),
            ("SENDCAST_STORAGE_LIMIT_MB", "100"),
            ("SENDCAST_MEDIA_RETENTION_DAYS", "7"),
            ("SENDCAST_OPENAI_URL", "http://127.0.0.1:7001/"),
            ("SENDCAST_GOOGLE_AI_URL", "https://proxy.example/google"),
        ]))
        .unwrap();
        assert_eq!(c.openai_url, "http://127.0.0.1:7001");
        assert_eq!(c.google_ai_url, "https://proxy.example/google");
        assert_eq!(c.data_dir, PathBuf::from("/srv/sendcast"));
        assert_eq!(c.listen.port(), 9000);
        assert_eq!(c.public_url, "https://pi.tail1234.ts.net");
        assert_eq!(c.time_zone, chrono_tz::Europe::Kyiv);
        assert_eq!(c.grace_secs, 7200);
        assert_eq!(c.storage_limit, 100 * 1024 * 1024);
        assert_eq!(c.media_retention_days, 7);
        assert!(c.listens_beyond_localhost());
        assert!(c.public_https());
    }

    #[test]
    fn settings_file_fills_in_and_environment_wins() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("sendcast");
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(
            cfg.join("env"),
            "# set by install.sh\n\nSENDCAST_PUBLIC_URL=https://pi.ts.net\nSENDCAST_TIME_ZONE=\"Europe/Kyiv\"\n",
        )
        .unwrap();
        let xdg = dir.path().display().to_string();
        let vars = with_settings_file(map(&[("XDG_CONFIG_HOME", &xdg), ("HOME", "/home/a")])).unwrap();
        let c = Config::from_map(&vars).unwrap();
        assert_eq!(c.public_url, "https://pi.ts.net");
        assert_eq!(c.time_zone, chrono_tz::Europe::Kyiv);

        let vars =
            with_settings_file(map(&[("XDG_CONFIG_HOME", &xdg), ("SENDCAST_TIME_ZONE", "UTC")])).unwrap();
        assert_eq!(Config::from_map(&vars).unwrap().time_zone, chrono_tz::UTC);
    }

    #[test]
    fn missing_settings_file_adds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().display().to_string();
        let vars = with_settings_file(map(&[("HOME", &home)])).unwrap();
        assert_eq!(vars, map(&[("HOME", &home)]));
        assert_eq!(settings_file(&vars), Some(dir.path().join(".config/sendcast/env")));
    }

    #[test]
    fn bad_settings_line_names_file_and_line() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sendcast")).unwrap();
        std::fs::write(dir.path().join("sendcast/env"), "A=1\nexport B=2\n").unwrap();
        let xdg = dir.path().display().to_string();
        let e = with_settings_file(map(&[("XDG_CONFIG_HOME", &xdg)])).unwrap_err();
        assert!(e.message.contains("sendcast/env line 2"), "{}", e.message);
        assert_eq!(parse_settings("NOEQUALS"), Err(1));
    }

    #[test]
    fn bad_values_name_the_variable() {
        let e = Config::from_map(&map(&[("SENDCAST_TIME_ZONE", "Mars/Olympus")])).unwrap_err();
        assert_eq!(e.var, "SENDCAST_TIME_ZONE");
        let e = Config::from_map(&map(&[("SENDCAST_GRACE_HOURS", "-1")])).unwrap_err();
        assert_eq!(e.var, "SENDCAST_GRACE_HOURS");
        let e = Config::from_map(&map(&[("SENDCAST_LISTEN", "nope")])).unwrap_err();
        assert_eq!(e.var, "SENDCAST_LISTEN");
        let e = Config::from_map(&map(&[("SENDCAST_PUBLIC_URL", "pi.local")])).unwrap_err();
        assert_eq!(e.var, "SENDCAST_PUBLIC_URL");
        let e = Config::from_map(&map(&[("SENDCAST_OPENAI_URL", "api.openai.com")])).unwrap_err();
        assert_eq!(e.var, "SENDCAST_OPENAI_URL");
    }
}
