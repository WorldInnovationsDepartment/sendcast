//! Importing a platform export into the store (design §7): the connector parses the file, this
//! module matches its posts to tracked posts and targets and writes everything in one transaction.

use std::io::Read;
use std::path::Path;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{ImportRecord, ImportStart, NewSnapshot, NewTracked, Source, ids};
use crate::app::App;
use crate::core::accounts;
use crate::error::{Error, Problem, Result};

/// The largest export accepted.
pub const MAX_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct ImportResult {
    /// True when this file was imported before for this account; nothing was added.
    pub already_imported: bool,
    pub import: ImportRecord,
    /// Posts matched to a post Sendcast published.
    pub matched: i64,
    /// Posts added as new tracked posts.
    pub added: i64,
    /// Posts already tracked that got a new snapshot.
    pub updated: i64,
    /// Values or rows that could not be read.
    pub skipped: i64,
    /// Why each was skipped.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skipped_reasons: Vec<String>,
    /// Days of account numbers written.
    pub days: i64,
}

fn too_large() -> Error {
    Error::invalid(vec![
        Problem::new("file_too_large", "The export is over 10 MB, the most Sendcast imports")
            .hint("Export a shorter period."),
    ])
}

fn sha256_of(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// Import the export at `path` (named `filename`) for an account.
pub async fn import_file(app: &App, account_id: &str, path: &Path, filename: &str) -> Result<ImportResult> {
    let a = accounts::get(app, account_id)?;
    let c = app.registry.get(&a.connector).ok_or_else(|| Error::internal("connector missing"))?;
    let Some(kind) = c.analytics().import else {
        return Err(Error::invalid(vec![
            Problem::new("no_export_import", format!("{} does not import an export", c.descriptor().name))
                .at("account"),
        ]));
    };
    let size = std::fs::metadata(path)
        .map_err(|e| {
            Error::invalid(vec![
                Problem::new("file_unreadable", format!("Cannot read {filename}: {e}")).at("path"),
            ])
        })?
        .len();
    if size > MAX_BYTES {
        return Err(too_large());
    }
    let sha = sha256_of(path)?;
    if let Some(import) = app.store.read(|c| super::find_import(c, account_id, &sha))? {
        return Ok(ImportResult {
            already_imported: true,
            matched: 0,
            added: 0,
            updated: 0,
            skipped: 0,
            skipped_reasons: vec![],
            days: 0,
            import,
        });
    }
    let parsed = {
        let c = c.clone();
        let p = path.to_path_buf();
        tokio::task::spawn_blocking(move || c.import_export(&p))
            .await
            .map_err(|_| Error::internal("reading the export stopped with an internal error"))?
    }
    .map_err(|e| {
        let mut p = Problem::new("export_unreadable", e.message.clone()).at("path");
        p = p.hint(e.hint.unwrap_or_else(|| {
            format!("Upload {}'s {} (.{}).", c.descriptor().name, kind.name, kind.extension)
        }));
        Error::invalid(vec![p])
    })?;
    let now = app.now();
    let connector = a.connector.clone();
    let mut skipped_reasons = parsed.skipped.clone();
    let result = app.store.write(|tx| {
        let start = ImportStart {
            account_id,
            sha256: &sha,
            filename,
            period_from: parsed.period_from.as_deref(),
            period_to: parsed.period_to.as_deref(),
        };
        let Some(import_id) = super::record_import(tx, &start, now)? else {
            return Ok(None); // imported by another request a moment ago
        };
        let (mut matched, mut added, mut updated) = (0i64, 0i64, 0i64);
        for p in &parsed.posts {
            let Some(ext) = ids::normalise(&connector, &p.external_id) else {
                skipped_reasons.push(format!("post {}: no identifier in its address", p.external_id));
                continue;
            };
            let existing: Option<i64> = tx
                .query_row(
                    "SELECT published_at FROM tracked_posts WHERE account_id = ?1 AND external_id = ?2",
                    rusqlite::params![account_id, ext],
                    |r| r.get(0),
                )
                .ok();
            let Some(published_at) = p.published_at.or(existing) else {
                skipped_reasons.push(format!("post {}: no publish date", p.url.as_deref().unwrap_or(&ext)));
                continue;
            };
            let t = NewTracked {
                account_id: account_id.into(),
                connector: connector.clone(),
                external_id: ext,
                url: p.url.clone(),
                kind: p.kind.clone(),
                excerpt: None,
                published_at,
            };
            let (id, new) = super::upsert_tracked(tx, &t, now, None)?;
            if !new {
                super::link_target(tx, &id)?;
            }
            let linked: bool =
                tx.query_row("SELECT target_id IS NOT NULL FROM tracked_posts WHERE id = ?1", [&id], |r| {
                    r.get(0)
                })?;
            match (linked, new) {
                (true, _) => matched += 1,
                (false, true) => added += 1,
                (false, false) => updated += 1,
            }
            let snap = NewSnapshot {
                taken_at: now,
                source: Source::Imported,
                import_id: Some(import_id.clone()),
                partial: false,
                numbers: p.numbers.clone(),
            };
            super::insert_snapshot(tx, &id, &snap)?;
        }
        for d in &parsed.days {
            super::upsert_day(tx, account_id, d, Source::Imported, now)?;
        }
        let skipped = skipped_reasons.len() as i64;
        super::finish_import(tx, &import_id, matched, added, skipped)?;
        Ok(Some((matched, added, updated, skipped)))
    })?;
    let import = app
        .store
        .read(|c| super::find_import(c, account_id, &sha))?
        .ok_or_else(|| Error::internal("the import was not recorded"))?;
    Ok(match result {
        Some((matched, added, updated, skipped)) => ImportResult {
            already_imported: false,
            import,
            matched,
            added,
            updated,
            skipped,
            skipped_reasons,
            days: parsed.days.len() as i64,
        },
        None => ImportResult {
            already_imported: true,
            import,
            matched: 0,
            added: 0,
            updated: 0,
            skipped: 0,
            skipped_reasons: vec![],
            days: 0,
        },
    })
}

/// Copy a stream into a temporary file under the data directory, refusing more than 10 MB.
pub async fn spool<S, E>(app: &App, mut stream: S) -> Result<tempfile::NamedTempFile>
where
    S: futures_util::Stream<Item = std::result::Result<bytes::Bytes, E>> + Unpin,
    E: std::fmt::Display,
{
    use futures_util::StreamExt;
    use std::io::Write;
    let mut file = tempfile::NamedTempFile::new_in(&app.config.data_dir)?;
    let mut total = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| Error::internal(format!("receiving the file: {e}")))?;
        total += chunk.len() as u64;
        if total > MAX_BYTES {
            return Err(too_large());
        }
        file.write_all(&chunk)?;
    }
    file.flush()?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::*;
    use crate::testing::{T0, test_app_using};

    pub(crate) fn fixture() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/linkedin-export.xlsx")
    }

    pub(crate) async fn linkedin_app() -> (Arc<App>, tempfile::TempDir, String) {
        let (app, dir) = test_app_using(vec![
            Arc::new(crate::connectors::linkedin::LinkedIn::default()),
            Arc::new(crate::connectors::fake::Fake::new("http://127.0.0.1:9")),
        ])
        .await;
        let acc = accounts::save_new(
            &app,
            "linkedin",
            vec![crate::connectors::NewAccount {
                external_id: "li-person".into(),
                name: "Sample Creator".into(),
                handle: None,
                picture: None,
                secret: json!({"access_token": "t"}),
                expires_in: None,
                has_refresh: false,
                settings: json!({}),
            }],
        )
        .unwrap()
        .remove(0)
        .id;
        (app, dir, acc)
    }

    #[tokio::test]
    async fn an_export_matches_a_published_target_and_adds_the_rest() {
        let (app, _d, acc) = linkedin_app().await;
        let target = crate::analytics::tests::published_target(
            &app,
            &acc,
            "linkedin",
            "urn:li:share:7273001112223334445",
        );
        let r = import_file(&app, &acc, &fixture(), "Content_2027-01-14.xlsx").await.unwrap();
        assert!(!r.already_imported);
        assert_eq!((r.matched, r.added, r.updated, r.skipped), (1, 4, 0, 1), "{r:?}");
        assert_eq!(r.days, 14);
        assert_eq!(r.import.period_from.as_deref(), Some("2027-01-01"));
        assert_eq!(r.import.filename, "Content_2027-01-14.xlsx");

        let (linked, views, source): (Option<String>, i64, String) = app
            .store
            .read(|c| {
                Ok(c.query_row(
                    "SELECT t.target_id, s.views, s.source FROM tracked_posts t JOIN post_snapshots s ON s.tracked_post_id = t.id
                     WHERE t.external_id = 'share:7273001112223334445'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?)
            })
            .unwrap();
        assert_eq!((linked, views, source.as_str()), (Some(target), 4200, "imported"));
        let (kind, url): (Option<String>, Option<String>) = app
            .store
            .read(|c| {
                Ok(c.query_row(
                    "SELECT kind, url FROM tracked_posts WHERE external_id = 'ugcPost:7272000000000000001'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?)
            })
            .unwrap();
        assert_eq!(kind.as_deref(), Some("video"));
        assert!(url.unwrap().contains("studio-tour"));
        let followers: i64 = app
            .store
            .read(|c| {
                Ok(c.query_row("SELECT followers FROM account_days WHERE day = '2027-01-14'", [], |r| {
                    r.get(0)
                })?)
            })
            .unwrap();
        assert_eq!(followers, 1500);
    }

    #[tokio::test]
    async fn the_same_file_twice_adds_nothing() {
        let (app, _d, acc) = linkedin_app().await;
        import_file(&app, &acc, &fixture(), "a.xlsx").await.unwrap();
        crate::testing::manual_clock(&app).advance(3600);
        let count = |app: &App| -> i64 {
            app.store
                .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM post_snapshots", [], |r| r.get(0))?))
                .unwrap()
        };
        let before = count(&app);
        let r = import_file(&app, &acc, &fixture(), "a-copy.xlsx").await.unwrap();
        assert!(r.already_imported);
        assert_eq!(r.import.imported_at, crate::core::time::to_rfc3339(T0), "says when it was imported");
        assert_eq!(count(&app), before);
    }

    #[tokio::test]
    async fn a_newer_export_updates_posts_and_days() {
        let (app, _d, acc) = linkedin_app().await;
        import_file(&app, &acc, &fixture(), "a.xlsx").await.unwrap();
        // Another file (different bytes) with the same posts: tracked posts get a new snapshot.
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("b.xlsx");
        let mut bytes = std::fs::read(fixture()).unwrap();
        bytes.extend_from_slice(b"\0"); // trailing byte: same content, another sha256
        std::fs::write(&copy, bytes).unwrap();
        crate::testing::manual_clock(&app).advance(86_400);
        let r = import_file(&app, &acc, &copy, "b.xlsx").await.unwrap();
        assert!(!r.already_imported);
        assert_eq!((r.matched, r.added, r.updated), (0, 0, 5), "{r:?}");
    }

    #[tokio::test]
    async fn refused_files_add_nothing() {
        let (app, _d, acc) = linkedin_app().await;
        let dir = tempfile::tempdir().unwrap();
        let wrong = dir.path().join("notes.xlsx");
        std::fs::write(&wrong, b"not a workbook").unwrap();
        let e = import_file(&app, &acc, &wrong, "notes.xlsx").await.unwrap_err();
        assert_eq!(e.errors[0].code, "export_unreadable");
        let big = dir.path().join("big.xlsx");
        std::fs::write(&big, vec![0u8; MAX_BYTES as usize + 1]).unwrap();
        let e = import_file(&app, &acc, &big, "big.xlsx").await.unwrap_err();
        assert_eq!(e.errors[0].code, "file_too_large");
        let n: i64 = app
            .store
            .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM analytics_imports", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(n, 0);
        // An account whose connector has no export.
        let fake = crate::testing::connect_fake(&app, "f").await;
        let e = import_file(&app, &fake, &fixture(), "x.xlsx").await.unwrap_err();
        assert_eq!(e.errors[0].code, "no_export_import");
    }
}
