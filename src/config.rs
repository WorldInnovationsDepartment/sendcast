//! Instance configuration, read from environment variables with defaults.
//! Every variable is documented in `docs/configuration.md`.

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
}

#[derive(Debug, thiserror::Error, PartialEq)]
#[error("{var}: {message}")]
pub struct ConfigError {
    pub var: &'static str,
    pub message: String,
}

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8484";

impl Config {
    /// Read the configuration from the process environment.
    pub fn from_env() -> Result<Config, ConfigError> {
        let vars: HashMap<String, String> = std::env::vars().collect();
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
        ]))
        .unwrap();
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
    fn bad_values_name_the_variable() {
        let e = Config::from_map(&map(&[("SENDCAST_TIME_ZONE", "Mars/Olympus")])).unwrap_err();
        assert_eq!(e.var, "SENDCAST_TIME_ZONE");
        let e = Config::from_map(&map(&[("SENDCAST_GRACE_HOURS", "-1")])).unwrap_err();
        assert_eq!(e.var, "SENDCAST_GRACE_HOURS");
        let e = Config::from_map(&map(&[("SENDCAST_LISTEN", "nope")])).unwrap_err();
        assert_eq!(e.var, "SENDCAST_LISTEN");
        let e = Config::from_map(&map(&[("SENDCAST_PUBLIC_URL", "pi.local")])).unwrap_err();
        assert_eq!(e.var, "SENDCAST_PUBLIC_URL");
    }
}
