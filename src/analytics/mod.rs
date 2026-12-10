//! Post analytics (change add-post-analytics): tracked posts, their snapshots, account days and
//! imports. This module owns the tables of migration 3; the scheduler and the operations call it.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Result;

pub mod collect;
pub mod ids;
pub mod import;
pub mod report;
pub mod xlsx;

/// The six numbers every platform names the same way. `None` means the platform did not give it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Numbers {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub views: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reach: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reactions: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comments: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shares: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saves: Option<i64>,
    /// Numbers only one platform has (watch time, link clicks), by their own names.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, Value>,
}

/// A post the store keeps, as written by discovery, publishing or an import.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewTracked {
    pub account_id: String,
    pub connector: String,
    /// Already normalised ([`ids::normalise`]).
    pub external_id: String,
    pub url: Option<String>,
    pub kind: Option<String>,
    pub excerpt: Option<String>,
    pub published_at: i64,
}

/// A snapshot to store.
#[derive(Debug, Clone, PartialEq)]
pub struct NewSnapshot {
    pub taken_at: i64,
    pub source: Source,
    pub import_id: Option<String>,
    pub partial: bool,
    pub numbers: Numbers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Collected,
    Imported,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Collected => "collected",
            Source::Imported => "imported",
        }
    }
    pub fn parse(s: &str) -> Source {
        if s == "imported" { Source::Imported } else { Source::Collected }
    }
}

/// Account-level numbers for one UTC day (`YYYY-MM-DD`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AccountDay {
    pub day: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub followers: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub followers_gained: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub followers_lost: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub views: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reach: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engagements: Option<i64>,
}

/// Cut a post's text to the stored excerpt (140 characters).
pub fn excerpt(text: &str) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= 140 { t } else { format!("{}…", t.chars().take(139).collect::<String>()) }
}

/// Insert a tracked post or update the one with the same `(account_id, external_id)`. Values the
/// new record lacks keep what was stored. Returns its id and whether it was new.
pub fn upsert_tracked(
    tx: &rusqlite::Transaction,
    p: &NewTracked,
    now: i64,
    next_check_at: Option<i64>,
) -> Result<(String, bool)> {
    let existing: Option<String> = tx
        .query_row(
            "SELECT id FROM tracked_posts WHERE account_id = ?1 AND external_id = ?2",
            params![p.account_id, p.external_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        tx.execute(
            "UPDATE tracked_posts SET url = COALESCE(?2, url), kind = COALESCE(?3, kind),
                 excerpt = COALESCE(?4, excerpt) WHERE id = ?1",
            params![id, p.url, p.kind, p.excerpt],
        )?;
        return Ok((id, false));
    }
    let id = crate::new_id("tp");
    tx.execute(
        "INSERT INTO tracked_posts (id, account_id, connector, external_id, url, kind, excerpt, published_at,
             discovered_at, next_check_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            id,
            p.account_id,
            p.connector,
            p.external_id,
            p.url,
            p.kind,
            p.excerpt,
            p.published_at,
            now,
            next_check_at
        ],
    )?;
    link_target(tx, &id)?;
    Ok((id, true))
}

/// Link a tracked post to the published target on its account whose result normalises to the
/// same identifier. Returns whether a link was made.
pub fn link_target(tx: &rusqlite::Transaction, tracked_id: &str) -> Result<bool> {
    let (account, connector, ext, linked): (String, String, String, Option<String>) = tx.query_row(
        "SELECT account_id, connector, external_id, target_id FROM tracked_posts WHERE id = ?1",
        [tracked_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    if linked.is_some() {
        return Ok(false);
    }
    let mut st = tx.prepare(
        "SELECT id, result_id, result_url FROM targets WHERE account_id = ?1 AND state IN ('published', 'partial')
         AND (result_id IS NOT NULL OR result_url IS NOT NULL)",
    )?;
    let rows = st
        .query_map([&account], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (target, result_id, result_url) in rows {
        let hit = [result_id, result_url]
            .into_iter()
            .flatten()
            .any(|v| ids::normalise(&connector, &v).as_deref() == Some(ext.as_str()));
        if hit {
            tx.execute("UPDATE tracked_posts SET target_id = ?2 WHERE id = ?1", params![tracked_id, target])?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// Store a snapshot. A second snapshot with the same `(post, taken_at, source)` is ignored;
/// returns whether this one was stored.
pub fn insert_snapshot(tx: &rusqlite::Transaction, tracked_id: &str, s: &NewSnapshot) -> Result<bool> {
    let n = &s.numbers;
    let changed = tx.execute(
        "INSERT OR IGNORE INTO post_snapshots (tracked_post_id, taken_at, source, import_id, partial,
             views, reach, reactions, comments, shares, saves, extra)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            tracked_id,
            s.taken_at,
            s.source.as_str(),
            s.import_id,
            s.partial as i64,
            n.views,
            n.reach,
            n.reactions,
            n.comments,
            n.shares,
            n.saves,
            Value::Object(n.extra.clone()).to_string()
        ],
    )?;
    Ok(changed == 1)
}

/// Store an account's numbers for a day. A row that exists is overwritten when the new values
/// come from an import (the latest export wins) or from collection over collected values;
/// values the new row lacks keep what was stored.
pub fn upsert_day(
    tx: &rusqlite::Transaction,
    account_id: &str,
    d: &AccountDay,
    source: Source,
    now: i64,
) -> Result<()> {
    tx.execute(
        "INSERT INTO account_days (account_id, day, followers, followers_gained, followers_lost, views, reach,
             engagements, source, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT (account_id, day) DO UPDATE SET
             followers = COALESCE(excluded.followers, followers),
             followers_gained = COALESCE(excluded.followers_gained, followers_gained),
             followers_lost = COALESCE(excluded.followers_lost, followers_lost),
             views = COALESCE(excluded.views, views),
             reach = COALESCE(excluded.reach, reach),
             engagements = COALESCE(excluded.engagements, engagements),
             source = excluded.source,
             updated_at = excluded.updated_at
         WHERE excluded.updated_at >= account_days.updated_at",
        params![
            account_id,
            d.day,
            d.followers,
            d.followers_gained,
            d.followers_lost,
            d.views,
            d.reach,
            d.engagements,
            source.as_str(),
            now
        ],
    )?;
    Ok(())
}

/// A recorded import.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImportRecord {
    pub id: String,
    pub filename: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period_from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub period_to: Option<String>,
    pub imported_at: String,
    pub matched: i64,
    pub added: i64,
    pub skipped: i64,
}

/// The import of this file for this account, if it was imported before.
pub fn find_import(c: &rusqlite::Connection, account_id: &str, sha256: &str) -> Result<Option<ImportRecord>> {
    Ok(c.query_row(
        "SELECT id, filename, period_from, period_to, imported_at, matched, added, skipped
         FROM analytics_imports WHERE account_id = ?1 AND sha256 = ?2",
        params![account_id, sha256],
        import_row,
    )
    .optional()?)
}

fn import_row(r: &rusqlite::Row) -> rusqlite::Result<ImportRecord> {
    Ok(ImportRecord {
        id: r.get(0)?,
        filename: r.get(1)?,
        period_from: r.get(2)?,
        period_to: r.get(3)?,
        imported_at: crate::core::time::to_rfc3339(r.get(4)?),
        matched: r.get(5)?,
        added: r.get(6)?,
        skipped: r.get(7)?,
    })
}

/// The latest import of an account.
pub fn last_import(c: &rusqlite::Connection, account_id: &str) -> Result<Option<ImportRecord>> {
    Ok(c.query_row(
        "SELECT id, filename, period_from, period_to, imported_at, matched, added, skipped
         FROM analytics_imports WHERE account_id = ?1 ORDER BY imported_at DESC LIMIT 1",
        [account_id],
        import_row,
    )
    .optional()?)
}

/// An import about to be recorded.
pub struct ImportStart<'a> {
    pub account_id: &'a str,
    pub sha256: &'a str,
    pub filename: &'a str,
    pub period_from: Option<&'a str>,
    pub period_to: Option<&'a str>,
}

/// Record an import by its file's sha256. `Ok(None)` when this account already has that file.
pub fn record_import(tx: &rusqlite::Transaction, i: &ImportStart, now: i64) -> Result<Option<String>> {
    let id = crate::new_id("imp");
    let n = tx.execute(
        "INSERT OR IGNORE INTO analytics_imports (id, account_id, sha256, filename, period_from, period_to, imported_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![id, i.account_id, i.sha256, i.filename, i.period_from, i.period_to, now],
    )?;
    Ok((n == 1).then_some(id))
}

/// Set the counts of a recorded import.
pub fn finish_import(
    tx: &rusqlite::Transaction,
    id: &str,
    matched: i64,
    added: i64,
    skipped: i64,
) -> Result<()> {
    tx.execute(
        "UPDATE analytics_imports SET matched = ?2, added = ?3, skipped = ?4 WHERE id = ?1",
        params![id, matched, added, skipped],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
