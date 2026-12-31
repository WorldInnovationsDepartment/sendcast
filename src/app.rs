//! The shared state of one instance: configuration, store, vault, connectors, media and the
//! scheduler's wake-up signal. Built once at start and passed to every operation.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::Notify;

use crate::config::Config;
use crate::connectors::Registry;
use crate::core::time::{Clock, SystemClock};
use crate::error::Result;
use crate::media::MediaStore;
use crate::store::Store;
use crate::vault::Vault;

pub struct App {
    pub config: Config,
    pub store: Store,
    pub vault: Vault,
    pub registry: Registry,
    pub media: MediaStore,
    /// For platforms and entered servers: carries credentials, stays on the server it was sent to.
    pub http: reqwest::Client,
    /// For files and pages anywhere, without credentials: follows redirects between hosts.
    pub downloads: reqwest::Client,
    pub clock: Arc<dyn Clock>,
    /// Wakes the scheduler when due times change.
    pub wake: Notify,
    /// Name of this process in claims (two processes may share a data directory).
    pub worker_id: String,
    /// One lock per account that serialises its token refreshes (see `refresh_lock`).
    refresh_locks: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Failed sign-ins, kept in memory.
    pub throttle: std::sync::Mutex<crate::core::auth::Throttle>,
    /// When this process opened the instance, for the uptime in the web footer.
    pub started: std::time::Instant,
}

impl App {
    /// Signed public links to stored media under the public address (none unless it is https).
    pub fn media_links(&self) -> crate::links::MediaLinks {
        crate::links::MediaLinks::new(&self.config.public_url, self.vault.link_key())
    }

    /// Open the data directory: create it, the database and the key on first start.
    pub fn open(config: Config) -> Result<Arc<App>> {
        Self::open_with(config, Registry::builtin(), Arc::new(SystemClock))
    }

    /// Open a data directory that already holds an instance. Creates nothing: without a
    /// database there it fails with `no_instance`, naming the directory it looked in.
    pub fn open_existing(config: Config) -> Result<Arc<App>> {
        if !config.db_path().is_file() {
            return Err(crate::error::Error::not_found(
                "no_instance",
                format!("There is no Sendcast instance in {}", config.data_dir.display()),
            )
            .with_hint(
                "Start one with `sendcast serve` or the installer. A system install (install.sh --system) \
                 keeps its data elsewhere; read its setup link with `sudo journalctl -u sendcast`.",
            ));
        }
        Self::open(config)
    }

    pub fn open_with(config: Config, registry: Registry, clock: Arc<dyn Clock>) -> Result<Arc<App>> {
        std::fs::create_dir_all(&config.data_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&config.data_dir, std::fs::Permissions::from_mode(0o700));
        }
        let store = Store::open(&config.db_path())?;
        let vault = Vault::load(config.secret_key.as_deref(), &config.key_path())?;
        let media = MediaStore::new(config.media_dir(), config.storage_limit);
        std::fs::create_dir_all(media.dir())?;
        Ok(Arc::new(App {
            config,
            store,
            vault,
            registry,
            media,
            http: crate::connectors::http_client(),
            downloads: crate::connectors::download_client(),
            clock,
            wake: Notify::new(),
            worker_id: crate::new_id("worker"),
            refresh_locks: Default::default(),
            throttle: Default::default(),
            started: std::time::Instant::now(),
        }))
    }

    pub fn now(&self) -> i64 {
        self.clock.now()
    }

    /// The lock held while an account's access is renewed, so a replaced refresh token is never
    /// used twice.
    pub fn refresh_lock(&self, account: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.refresh_locks.lock().unwrap_or_else(|e| e.into_inner());
        locks.entry(account.to_string()).or_default().clone()
    }

    /// Tell the scheduler something changed.
    pub fn poke(&self) {
        self.wake.notify_one();
    }

    /// The instance's time zone: the one chosen at setup, else the configured one.
    /// The instance's time zone offset from UTC at `ts`, in seconds.
    pub fn utc_offset_at(&self, ts: i64) -> i32 {
        use chrono::{Offset, TimeZone};
        let utc = chrono::DateTime::from_timestamp(ts, 0).unwrap_or_default().naive_utc();
        self.time_zone().offset_from_utc_datetime(&utc).fix().local_minus_utc()
    }

    pub fn time_zone(&self) -> chrono_tz::Tz {
        self.setting("time_zone").ok().flatten().and_then(|s| s.parse().ok()).unwrap_or(self.config.time_zone)
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        self.store.read(|c| {
            Ok(c.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?)
        })
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.store.write(|tx| {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [key, value],
            )?;
            Ok(())
        })
    }

    /// Whether the MCP server (`/mcp` and `sendcast mcp`) is on. A new instance has no row, which
    /// means on; only the value `false` turns it off.
    pub fn mcp_enabled(&self) -> bool {
        self.setting(MCP_SETTING).ok().flatten().is_none_or(|v| v != "false")
    }

    pub fn set_mcp_enabled(&self, on: bool) -> Result<()> {
        self.set_setting(MCP_SETTING, if on { "true" } else { "false" })
    }

    /// The redirect address a platform sends the browser back to after a login.
    pub fn redirect_uri(&self, connector: &str) -> String {
        format!("{}/connect/{connector}/callback", self.config.public_url)
    }
}

/// The `settings` key of the MCP switch.
pub const MCP_SETTING: &str = "mcp_enabled";

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mcp_is_on_by_default_and_can_be_turned_off_and_on() {
        let (app, _d) = crate::testing::test_app().await;
        assert!(app.mcp_enabled(), "a new instance has MCP on");
        app.set_mcp_enabled(false).unwrap();
        assert!(!app.mcp_enabled());
        app.set_mcp_enabled(true).unwrap();
        assert!(app.mcp_enabled());
    }

    #[test]
    fn open_existing_creates_nothing_in_an_empty_place() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let e = App::open_existing(Config::for_dir(&data)).err().expect("no instance");
        assert_eq!(e.errors[0].code, "no_instance");
        assert!(e.errors[0].message.contains(&data.display().to_string()));
        assert!(!data.exists(), "nothing was created");

        App::open(Config::for_dir(&data)).unwrap();
        assert!(App::open_existing(Config::for_dir(&data)).is_ok());
    }
}
