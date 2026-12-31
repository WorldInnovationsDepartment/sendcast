//! SQLite storage: WAL mode, a capped page cache, one writer connection and a small pool of
//! readers. Migrations are numbered SQL files embedded in the binary, tracked by `user_version`.
//!
//! Never hold a connection across an `.await`: take it, run the queries, give it back.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::error::{Error, Result};

/// Numbered migrations; the index plus one is the schema version after it runs.
const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_init.sql"),
    include_str!("migrations/0002_pending_logins.sql"),
    include_str!("migrations/0003_upload_links.sql"),
    include_str!("migrations/0004_analytics.sql"),
    include_str!("migrations/0005_two_factor.sql"),
    include_str!("migrations/0006_comments.sql"),
    include_str!("migrations/0007_dismiss_attention.sql"),
    include_str!("migrations/0008_queue_tools.sql"),
    include_str!("migrations/0009_session_binding.sql"),
];

/// Page cache per connection, in KiB (negative values are KiB for SQLite).
const CACHE_KIB: i64 = 2048;
const READERS: usize = 2;

pub struct Store {
    path: PathBuf,
    writer: Mutex<Connection>,
    readers: Mutex<Vec<Connection>>,
}

impl Store {
    /// Open (creating if needed) the database at `path` and apply pending migrations.
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut writer = open_conn(path, false)?;
        migrate(&mut writer)?;
        let mut readers = Vec::with_capacity(READERS);
        for _ in 0..READERS {
            readers.push(open_conn(path, true)?);
        }
        Ok(Store { path: path.to_path_buf(), writer: Mutex::new(writer), readers: Mutex::new(readers) })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Run `f` with the writer connection inside one transaction.
    pub fn write<T>(&self, f: impl FnOnce(&rusqlite::Transaction) -> Result<T>) -> Result<T> {
        let mut conn = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    /// Run `f` with a reader connection (or a fresh one when every reader is in use).
    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let taken = self.readers.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let conn = match taken {
            Some(c) => c,
            None => open_conn(&self.path, true)?,
        };
        let out = f(&conn);
        let mut pool = self.readers.lock().unwrap_or_else(|e| e.into_inner());
        if pool.len() < READERS {
            pool.push(conn);
        }
        out
    }

    /// Current schema version.
    pub fn version(&self) -> Result<i64> {
        self.read(|c| Ok(c.query_row("PRAGMA user_version", [], |r| r.get(0))?))
    }

    /// Write a consistent copy of the database to `dest` while the instance keeps running.
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        if dest.exists() {
            return Err(Error::invalid(vec![
                crate::error::Problem::new("backup_exists", format!("{} already exists", dest.display()))
                    .hint("Choose a new file name, or move the old backup away first."),
            ]));
        }
        // The copy holds everything the database does. Made empty first, readable by its owner only;
        // SQLite writes into an empty file and keeps its mode.
        let mut new = std::fs::OpenOptions::new();
        new.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
        new.open(dest)?;
        // VACUUM INTO reads one snapshot of the database, so concurrent writes do not tear it.
        let copied = open_conn(&self.path, true)
            .and_then(|src| Ok(src.execute("VACUUM INTO ?1", [dest.display().to_string()])?));
        if let Err(e) = copied {
            let _ = std::fs::remove_file(dest);
            return Err(e);
        }
        Ok(())
    }
}

fn open_conn(path: &Path, read_only: bool) -> Result<Connection> {
    let flags = if read_only {
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_URI
    };
    let conn = Connection::open_with_flags(path, flags)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    if !read_only {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
    }
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "cache_size", -CACHE_KIB)?;
    conn.pragma_update(None, "temp_store", "FILE")?;
    // Keep memory-mapped I/O off so resident memory does not grow with the database file.
    conn.pragma_update(None, "mmap_size", 0)?;
    Ok(conn)
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate() {
        let version = i as i64 + 1;
        if version <= current {
            continue;
        }
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
        tracing::info!(version, "applied database migration");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_empty_dir_and_reopens_without_rerunning() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/sendcast.db");
        let store = Store::open(&path).unwrap();
        assert_eq!(store.version().unwrap(), MIGRATIONS.len() as i64);
        store
            .write(|tx| {
                tx.execute("INSERT INTO settings (key, value) VALUES ('probe', '1')", [])?;
                Ok(())
            })
            .unwrap();
        let mode: String = store.read(|c| Ok(c.query_row("PRAGMA journal_mode", [], |r| r.get(0))?)).unwrap();
        assert_eq!(mode, "wal");
        drop(store);

        // A second open must not run migration 1 again (it would fail on CREATE TABLE).
        let store = Store::open(&path).unwrap();
        assert_eq!(store.version().unwrap(), MIGRATIONS.len() as i64);
        let v: String = store
            .read(|c| Ok(c.query_row("SELECT value FROM settings WHERE key = 'probe'", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(v, "1");
    }

    #[test]
    fn sessions_from_before_two_step_sign_in_need_the_second_step() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sendcast.db");
        {
            let mut conn = open_conn(&path, false).unwrap();
            let tx = conn.transaction().unwrap();
            for sql in &MIGRATIONS[..4] {
                tx.execute_batch(sql).unwrap();
            }
            tx.pragma_update(None, "user_version", 4).unwrap();
            tx.execute_batch(
                "INSERT INTO sessions (hash, created_at, expires_at) VALUES ('h', 1, 99999999999);",
            )
            .unwrap();
            tx.commit().unwrap();
        }
        let store = Store::open(&path).unwrap();
        let second: i64 =
            store.read(|c| Ok(c.query_row("SELECT second_factor FROM sessions", [], |r| r.get(0))?)).unwrap();
        assert_eq!(second, 0);
    }

    #[test]
    fn comments_migration_adds_an_empty_table_and_keeps_targets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sendcast.db");
        {
            let mut conn = open_conn(&path, false).unwrap();
            let tx = conn.transaction().unwrap();
            for sql in &MIGRATIONS[..5] {
                tx.execute_batch(sql).unwrap();
            }
            tx.pragma_update(None, "user_version", 5).unwrap();
            tx.execute_batch(
                "INSERT INTO accounts (id, connector, external_id, name, secret, created_at, updated_at)
                     VALUES ('acc_1', 'x', 'u1', 'Me', x'00', 1, 1);
                 INSERT INTO posts (id, content, created_at, updated_at) VALUES ('post_1', '{}', 1, 1);
                 INSERT INTO targets (id, post_id, account_id, connector, state, result_id, updated_at)
                     VALUES ('tgt_1', 'post_1', 'acc_1', 'x', 'published', '123', 1);",
            )
            .unwrap();
            tx.commit().unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.version().unwrap(), MIGRATIONS.len() as i64);
        let (targets, comments): (i64, i64) = store
            .read(|c| {
                Ok(c.query_row(
                    "SELECT (SELECT COUNT(*) FROM targets), (SELECT COUNT(*) FROM comments)",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?)
            })
            .unwrap();
        assert_eq!((targets, comments), (1, 0));
    }

    #[test]
    fn analytics_migration_keeps_existing_posts_and_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sendcast.db");
        // A database as the previous release left it: migrations 1 to 3, with data.
        {
            let mut conn = open_conn(&path, false).unwrap();
            let tx = conn.transaction().unwrap();
            for sql in &MIGRATIONS[..3] {
                tx.execute_batch(sql).unwrap();
            }
            tx.pragma_update(None, "user_version", 3).unwrap();
            tx.execute_batch(
                "INSERT INTO accounts (id, connector, external_id, name, secret, created_at, updated_at)
                     VALUES ('acc_1', 'x', 'u1', 'Me', x'00', 1, 1);
                 INSERT INTO posts (id, content, created_at, updated_at) VALUES ('post_1', '{\"text\":\"hi\"}', 1, 1);
                 INSERT INTO targets (id, post_id, account_id, connector, state, result_id, updated_at)
                     VALUES ('tgt_1', 'post_1', 'acc_1', 'x', 'published', '123', 1);",
            )
            .unwrap();
            tx.commit().unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.version().unwrap(), MIGRATIONS.len() as i64);
        let (acc, post, result): (String, String, String) = store
            .read(|c| {
                Ok(c.query_row(
                    "SELECT a.name, p.content, t.result_id FROM accounts a, posts p, targets t",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?)
            })
            .unwrap();
        assert_eq!((acc.as_str(), post.as_str(), result.as_str()), ("Me", "{\"text\":\"hi\"}", "123"));
        for table in
            ["tracked_posts", "post_snapshots", "account_days", "account_analytics", "analytics_imports"]
        {
            let n: i64 = store
                .read(|c| Ok(c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?))
                .unwrap();
            assert_eq!(n, 0, "{table} exists and is empty");
        }
    }

    #[test]
    fn backup_during_writes_opens_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(Store::open(&dir.path().join("sendcast.db")).unwrap());
        let writer = {
            let store = store.clone();
            std::thread::spawn(move || {
                for i in 0..2000 {
                    store
                        .write(|tx| {
                            tx.execute(
                                "INSERT INTO settings (key, value) VALUES (?1, 'v')",
                                [format!("k{i}")],
                            )?;
                            Ok(())
                        })
                        .unwrap();
                }
            })
        };
        std::thread::sleep(Duration::from_millis(5));
        let dest = dir.path().join("backup.db");
        store.backup_to(&dest).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "only its owner can read a backup");
        }
        writer.join().unwrap();

        let copy = Connection::open(&dest).unwrap();
        let ok: String = copy.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
        assert_eq!(ok, "ok");
        let v: i64 = copy.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, MIGRATIONS.len() as i64);
        assert!(store.backup_to(&dest).is_err(), "never overwrites an existing backup");
    }
}
