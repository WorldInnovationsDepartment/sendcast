//! Collecting analytics (design §3): which accounts are due, claiming one, and running its
//! discovery and checks as one job. The scheduler calls in here; publishing never waits for it.

use std::sync::Arc;
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::{NewSnapshot, NewTracked, Source, ids};
use crate::app::App;
use crate::connectors::{AnalyticsCx, Connector, ConnectorError, Discovery, ErrorClass, TrackedRef};
use crate::core::accounts;
use crate::error::Result;

/// Ages after publishing at which a post's numbers are collected; none after the last.
pub const CHECK_POINTS: [i64; 6] = [3600, 86_400, 3 * 86_400, 7 * 86_400, 30 * 86_400, 90 * 86_400];
/// Checks of one account due within this long of each other run together.
pub const GROUP_SECS: i64 = 1800;
/// Discovery runs this often.
pub const DISCOVERY_SECS: i64 = 86_400;
/// How far back the first discovery looks, and the most posts it tracks.
pub const BACKFILL_SECS: i64 = 90 * 86_400;
pub const BACKFILL_POSTS: usize = 200;
/// The most posts a full scan tracks, and how many days of account numbers it asks for.
pub const SCAN_POSTS: usize = 5_000;
const SCAN_DAYS: i64 = 365;
/// Shortest time between two collections of one account asked for by hand.
pub const COLLECT_NOW_SECS: i64 = 900;
/// Failures in a row after which the error is shown.
pub const SHOW_ERROR_AFTER: i64 = 3;
/// A claim not renewed for this long belongs to a process that stopped.
pub const LEASE_SECS: i64 = 180;
const HEARTBEAT_SECS: u64 = 60;
/// Days of account numbers asked for in each daily run (platforms report some days late).
const ACCOUNT_DAYS: i64 = 7;

/// The next check point of a post published at `published_at` that is after `now`.
pub fn next_point(published_at: i64, now: i64) -> Option<i64> {
    CHECK_POINTS.iter().map(|p| published_at + p).find(|t| *t > now)
}

/// When a newly found post is first checked: at its first point if that is still ahead, else
/// at once (a post found late is checked on discovery, then joins the schedule).
pub fn first_check(published_at: i64, now: i64) -> Option<i64> {
    let first = published_at + CHECK_POINTS[0];
    if first > now { Some(first) } else { Some(now) }
}

/// The UTC day of a time, `YYYY-MM-DD`.
pub fn day_of(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0).unwrap_or_default().format("%Y-%m-%d").to_string()
}

// ---------------------------------------------------------------------------------------------
// Per-account state

#[derive(Debug, Clone, PartialEq)]
pub struct StateRow {
    pub enabled: bool,
    pub started_at: Option<i64>,
    pub next_discovery_at: Option<i64>,
    pub last_collected_at: Option<i64>,
    pub failures: i64,
    pub last_error: Option<String>,
    pub last_error_at: Option<i64>,
    pub permission_denied: bool,
}

/// The account's analytics state, created on first use with the connector's default: on for
/// automatic collection that costs nothing, off when reads cost money or there is no collection.
pub fn ensure_state(app: &App, account_id: &str, connector: &dyn Connector) -> Result<StateRow> {
    let auto = connector.analytics().auto;
    let enabled = auto.as_ref().is_some_and(|a| !a.paid);
    let now = app.now();
    app.store.write(|tx| {
        tx.execute(
            "INSERT OR IGNORE INTO account_analytics (account_id, enabled, started_at, next_discovery_at)
             VALUES (?1, ?2, ?3, ?3)",
            params![account_id, enabled as i64, enabled.then_some(now)],
        )?;
        Ok(())
    })?;
    Ok(read_state(app, account_id)?.expect("just created"))
}

pub fn read_state(app: &App, account_id: &str) -> Result<Option<StateRow>> {
    app.store.read(|c| {
        Ok(c.query_row(
            "SELECT enabled, started_at, next_discovery_at, last_collected_at, failures, last_error, last_error_at,
                    permission_denied
             FROM account_analytics WHERE account_id = ?1",
            [account_id],
            |r| {
                Ok(StateRow {
                    enabled: r.get::<_, i64>(0)? == 1,
                    started_at: r.get(1)?,
                    next_discovery_at: r.get(2)?,
                    last_collected_at: r.get(3)?,
                    failures: r.get(4)?,
                    last_error: r.get(5)?,
                    last_error_at: r.get(6)?,
                    permission_denied: r.get::<_, i64>(7)? == 1,
                })
            },
        )
        .optional()?)
    })
}

/// Turn collection on or off. Turning it on the first time starts the 90-day window and asks
/// for a discovery now; turning it off keeps everything stored.
pub fn set_enabled(app: &App, account_id: &str, connector: &dyn Connector, on: bool) -> Result<StateRow> {
    ensure_state(app, account_id, connector)?;
    let now = app.now();
    app.store.write(|tx| {
        if on {
            tx.execute(
                "UPDATE account_analytics SET enabled = 1, started_at = COALESCE(started_at, ?2),
                     next_discovery_at = COALESCE(next_discovery_at, ?2), failures = 0 WHERE account_id = ?1",
                params![account_id, now],
            )?;
        } else {
            tx.execute("UPDATE account_analytics SET enabled = 0 WHERE account_id = ?1", [account_id])?;
        }
        Ok(())
    })?;
    app.poke();
    Ok(read_state(app, account_id)?.expect("exists"))
}

/// Accounts whose analytics may send requests now: connected, the connector collects
/// automatically, analytics on, the login granted the permission and the platform did not refuse it.
pub fn active_accounts(app: &App) -> Result<Vec<String>> {
    let rows: Vec<(String, String)> = app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT a.id, a.connector FROM accounts a JOIN account_analytics s ON s.account_id = a.id
             WHERE s.enabled = 1 AND s.permission_denied = 0 AND a.state = 'ok'",
        )?;
        Ok(st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    Ok(rows
        .into_iter()
        .filter(|(id, connector)| {
            app.registry.get(connector).is_some_and(|c| {
                c.analytics().auto.is_some()
                    && accounts::secret(app, id).is_ok_and(|s| c.analytics_permitted(&s))
            })
        })
        .map(|(id, _)| id)
        .collect())
}

/// Create the state of every connected account whose connector collects automatically, so an
/// account connected after this change starts with its default.
fn ensure_all(app: &App) -> Result<()> {
    let rows: Vec<(String, String)> = app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT a.id, a.connector FROM accounts a LEFT JOIN account_analytics s ON s.account_id = a.id
             WHERE s.account_id IS NULL AND a.state != 'disconnected'",
        )?;
        Ok(st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    for (id, connector) in rows {
        if let Some(c) = app.registry.get(&connector)
            && c.analytics().auto.is_some()
        {
            ensure_state(app, &id, c.as_ref())?;
        }
    }
    Ok(())
}

/// The earliest time analytics work is due: a discovery, a check or an expired claim.
pub fn next_due(app: &App) -> Result<Option<i64>> {
    ensure_all(app)?;
    let active = active_accounts(app)?;
    if active.is_empty() {
        return Ok(None);
    }
    let mut best: Option<i64> = None;
    for id in &active {
        let (disc, check, claim): (Option<i64>, Option<i64>, Option<i64>) = app.store.read(|c| {
            Ok(c.query_row(
                "SELECT s.next_discovery_at,
                        (SELECT MIN(next_check_at) FROM tracked_posts WHERE account_id = s.account_id),
                        CASE WHEN s.claimed_by IS NOT NULL THEN s.claimed_at + ?2 END
                 FROM account_analytics s WHERE s.account_id = ?1",
                params![id, LEASE_SECS],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })?;
        // While claimed, the job's end wakes the scheduler; only a stale claim needs a timer.
        let t = match claim {
            Some(expiry) => Some(expiry),
            None => [disc, check].into_iter().flatten().min(),
        };
        best = [best, t].into_iter().flatten().min();
    }
    Ok(best)
}

/// Accounts with work due now, unclaimed or with an expired claim.
pub fn due_accounts(app: &App, now: i64) -> Result<Vec<String>> {
    let active = active_accounts(app)?;
    let mut due = vec![];
    for id in active {
        let yes: bool = app.store.read(|c| {
            Ok(c.query_row(
                "SELECT (s.claimed_by IS NULL OR s.claimed_at < ?2 - ?3)
                        AND (s.next_discovery_at <= ?2
                             OR EXISTS (SELECT 1 FROM tracked_posts t WHERE t.account_id = s.account_id
                                        AND t.next_check_at <= ?2))
                 FROM account_analytics s WHERE s.account_id = ?1",
                params![id, now, LEASE_SECS],
                |r| r.get(0),
            )?)
        })?;
        if yes {
            due.push(id);
        }
    }
    Ok(due)
}

/// Take an account's analytics for this process. `true` only for the process whose update
/// changed the row, so two processes never send the same (possibly paid) reads.
pub fn claim(app: &App, account_id: &str, now: i64) -> Result<bool> {
    app.store.write(|tx| {
        let n = tx.execute(
            "UPDATE account_analytics SET claimed_by = ?2, claimed_at = ?3
             WHERE account_id = ?1 AND (claimed_by IS NULL OR claimed_at < ?3 - ?4)",
            params![account_id, app.worker_id, now, LEASE_SECS],
        )?;
        Ok(n == 1)
    })
}

fn release(app: &App, account_id: &str) -> Result<()> {
    app.store.write(|tx| {
        tx.execute(
            "UPDATE account_analytics SET claimed_by = NULL, claimed_at = NULL WHERE account_id = ?1 AND claimed_by = ?2",
            params![account_id, app.worker_id],
        )?;
        Ok(())
    })
}

// ---------------------------------------------------------------------------------------------
// Tracking a published target

/// Track the post a target just published, from the target's own result: no platform call.
/// Discovery later fills in what only the platform knows.
pub fn track_published(app: &App, target_id: &str) -> Result<()> {
    type Row = (String, String, Option<String>, Option<String>, Option<i64>, Option<String>, String);
    let row: Option<Row> = app.store.read(|c| {
        Ok(c.query_row(
            "SELECT t.account_id, t.connector, t.result_id, t.result_url, t.published_at, t.content, p.content
             FROM targets t JOIN posts p ON p.id = t.post_id WHERE t.id = ?1",
            [target_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()?)
    })?;
    let Some((account, connector, result_id, url, published_at, own, shared)) = row else { return Ok(()) };
    let Some(c) = app.registry.get(&connector) else { return Ok(()) };
    if c.analytics().auto.is_none() {
        return Ok(());
    }
    let state = ensure_state(app, &account, c.as_ref())?;
    if !state.enabled {
        return Ok(());
    }
    let Some(ext) = result_id.as_deref().and_then(|r| ids::normalise(&connector, r)) else { return Ok(()) };
    let text = own
        .and_then(|o| serde_json::from_str::<serde_json::Value>(&o).ok())
        .and_then(|v| v["parts"][0]["text"].as_str().map(String::from))
        .or_else(|| {
            serde_json::from_str::<serde_json::Value>(&shared)
                .ok()
                .and_then(|v| v["text"].as_str().map(String::from))
        })
        .filter(|t| !t.trim().is_empty());
    let published_at = published_at.unwrap_or_else(|| app.now());
    let p = NewTracked {
        account_id: account,
        connector,
        external_id: ext,
        url,
        kind: None,
        excerpt: text.as_deref().map(super::excerpt),
        published_at,
    };
    let now = app.now();
    app.store.write(|tx| {
        let (id, new) = super::upsert_tracked(tx, &p, now, first_check(published_at, now))?;
        if !new {
            super::link_target(tx, &id)?;
        }
        Ok(())
    })?;
    app.poke();
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// One account's job

/// What one run did.
#[derive(Debug, Clone, Default, PartialEq, Serialize, schemars::JsonSchema)]
pub struct RunReport {
    pub discovered: usize,
    pub checked: usize,
    pub days: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// The scheduler's run: what is due.
    Due,
    /// Asked for by hand: discovery, account numbers and every post still on its schedule.
    Now,
    /// Asked for by hand: every post the account ever published (up to `SCAN_POSTS`), a year of
    /// account numbers, and one check of every post found.
    Scan,
}

/// Run a claimed account's analytics and release the claim. Errors are recorded on the account,
/// never returned to the scheduler, so one account cannot affect another.
pub async fn run_claimed(app: &Arc<App>, account_id: &str, mode: Mode) -> RunReport {
    let heartbeat = {
        let app = app.clone();
        let id = account_id.to_string();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(HEARTBEAT_SECS)).await;
                let now = app.now();
                let _ = app.store.write(|tx| {
                    tx.execute(
                        "UPDATE account_analytics SET claimed_at = ?2 WHERE account_id = ?1 AND claimed_by = ?3",
                        params![id, now, app.worker_id],
                    )?;
                    Ok(())
                });
            }
        })
    };
    let report = run(app, account_id, mode).await;
    heartbeat.abort();
    if let Err(e) = release(app, account_id) {
        tracing::error!(account_id, "releasing analytics claim: {e}");
    }
    app.poke();
    report
}

async fn run(app: &Arc<App>, account_id: &str, mode: Mode) -> RunReport {
    let mut report = RunReport::default();
    let result = run_inner(app, account_id, mode, &mut report).await;
    let now = app.now();
    let recorded = match &result {
        Ok(()) => app.store.write(|tx| {
            tx.execute(
                "UPDATE account_analytics SET last_collected_at = ?2, failures = 0 WHERE account_id = ?1",
                params![account_id, now],
            )?;
            Ok(())
        }),
        Err(e) => {
            report.error = Some(e.to_string());
            record_failure(app, account_id, e, now)
        }
    };
    if let Err(e) = recorded {
        tracing::error!(account_id, "recording analytics run: {e}");
    }
    report
}

fn record_failure(app: &App, account_id: &str, e: &ConnectorError, now: i64) -> Result<()> {
    tracing::warn!(account_id, "analytics collection failed: {e}");
    app.store.write(|tx| {
        tx.execute(
            "UPDATE account_analytics SET failures = failures + 1, last_error = ?2, last_error_at = ?3,
                 permission_denied = CASE WHEN ?4 THEN 1 ELSE permission_denied END
             WHERE account_id = ?1",
            params![account_id, e.to_string(), now, e.is_analytics_permission()],
        )?;
        // A failed run moves its due work to the next point, so it is retried there.
        tx.execute(
            "UPDATE account_analytics SET next_discovery_at = ?2 WHERE account_id = ?1 AND next_discovery_at <= ?3",
            params![account_id, now + DISCOVERY_SECS, now],
        )?;
        let due: Vec<(String, i64)> = {
            let mut st = tx.prepare(
                "SELECT id, published_at FROM tracked_posts WHERE account_id = ?1 AND next_check_at <= ?2",
            )?;
            st.query_map(params![account_id, now + GROUP_SECS], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (id, published) in due {
            tx.execute(
                "UPDATE tracked_posts SET next_check_at = ?2 WHERE id = ?1",
                params![id, next_point(published, now + GROUP_SECS)],
            )?;
        }
        Ok(())
    })
}

/// Build the context, refreshing credentials once on a credentials error like publishing does.
async fn with_credentials<T, F, Fut>(
    app: &Arc<App>,
    account_id: &str,
    connector: &str,
    f: F,
) -> Result<T, ConnectorError>
where
    F: Fn(AnalyticsCx) -> Fut,
    Fut: std::future::Future<Output = Result<T, ConnectorError>>,
{
    let mut refreshed = false;
    loop {
        let cx = context(app, account_id, connector)?;
        match f(cx).await {
            Err(e) if e.class == ErrorClass::Credentials && !refreshed => {
                refreshed = true;
                match crate::scheduler::refresh_account(app, account_id).await {
                    Ok(true) => continue,
                    _ => {
                        let _ = accounts::mark_reconnect_required(
                            app,
                            account_id,
                            &format!("The platform refused the credentials: {}", e.message),
                        );
                        return Err(e);
                    }
                }
            }
            Err(e) if e.class == ErrorClass::Credentials => {
                let _ = accounts::mark_reconnect_required(
                    app,
                    account_id,
                    &format!("The platform refused the credentials: {}", e.message),
                );
                return Err(e);
            }
            other => return other,
        }
    }
}

fn context(app: &App, account_id: &str, connector: &str) -> Result<AnalyticsCx, ConnectorError> {
    let err = |e: crate::Error| ConnectorError::unknown(e.to_string());
    Ok(AnalyticsCx {
        http: app.http.clone(),
        account: accounts::view(app, account_id).map_err(err)?,
        secret: accounts::secret(app, account_id).map_err(err)?,
        app: accounts::app_keys(app, connector).map_err(err)?,
        now: app.now(),
    })
}

async fn run_inner(
    app: &Arc<App>,
    account_id: &str,
    mode: Mode,
    report: &mut RunReport,
) -> Result<(), ConnectorError> {
    let to_err = |e: crate::Error| ConnectorError::unknown(e.to_string());
    let a = accounts::get(app, account_id).map_err(to_err)?;
    let connector = app.registry.get(&a.connector).ok_or_else(|| {
        ConnectorError::invalid(format!("the connector '{}' is not in this build", a.connector))
    })?;
    let state = ensure_state(app, account_id, connector.as_ref()).map_err(to_err)?;
    let now = app.now();
    let started = state.started_at.unwrap_or(now);

    // Discovery and the account's days, once a day (or when asked).
    if mode != Mode::Due || state.next_discovery_at.is_some_and(|t| t <= now) {
        let (since, cap) =
            if mode == Mode::Scan { (0, SCAN_POSTS) } else { (started - BACKFILL_SECS, BACKFILL_POSTS) };
        let first = mode == Mode::Scan || state.last_collected_at.is_none();
        report.discovered = discover(app, account_id, &a.connector, since, cap, first).await?;
        let days_back = if mode == Mode::Scan { SCAN_DAYS } else { ACCOUNT_DAYS };
        let from = day_of(now - (days_back - 1) * 86_400);
        let to = day_of(now);
        let c = connector.clone();
        let days = with_credentials(app, account_id, &a.connector, |cx| {
            let c = c.clone();
            let (from, to) = (from.clone(), to.clone());
            async move { c.account_numbers(&cx, &from, &to).await }
        })
        .await?;
        let now = app.now();
        app.store
            .write(|tx| {
                for d in &days {
                    super::upsert_day(tx, account_id, d, Source::Collected, now)?;
                }
                tx.execute(
                    "UPDATE account_analytics SET next_discovery_at = ?2 WHERE account_id = ?1",
                    params![account_id, now + DISCOVERY_SECS],
                )?;
                Ok(())
            })
            .map_err(to_err)?;
        report.days = days.len();
    }

    // Checks due now or within the grouping window.
    let now = app.now();
    let horizon = if mode == Mode::Due { now + GROUP_SECS } else { i64::MAX };
    let due: Vec<(String, String, Option<String>, i64)> = app
        .store
        .read(|c| {
            let mut st = c.prepare(
                "SELECT id, external_id, kind, published_at FROM tracked_posts
                 WHERE account_id = ?1 AND next_check_at IS NOT NULL AND next_check_at <= ?2 ORDER BY published_at DESC",
            )?;
            Ok(st
                .query_map(params![account_id, horizon], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .map_err(to_err)?;
    if due.is_empty() {
        return Ok(());
    }
    let refs: Vec<TrackedRef> = due
        .iter()
        .map(|(_, ext, kind, published)| TrackedRef {
            external_id: ext.clone(),
            kind: kind.clone(),
            published_at: *published,
        })
        .collect();
    let c = connector.clone();
    let numbers = with_credentials(app, account_id, &a.connector, |cx| {
        let c = c.clone();
        let refs = refs.clone();
        async move { c.post_numbers(&cx, &refs).await }
    })
    .await?;
    let now = app.now();
    app.store
        .write(|tx| {
            for (id, ext, _, published) in &due {
                if let Some(n) = numbers.iter().find(|n| &n.external_id == ext) {
                    let snap = NewSnapshot {
                        taken_at: now,
                        source: Source::Collected,
                        import_id: None,
                        partial: n.partial,
                        numbers: n.numbers.clone(),
                    };
                    if super::insert_snapshot(tx, id, &snap)? {
                        report.checked += 1;
                    }
                }
                // A post the platform no longer returns (deleted) is not asked for again.
                // Points inside the grouping window were covered by this check.
                let next = if numbers.iter().any(|n| &n.external_id == ext) {
                    next_point(*published, now + GROUP_SECS)
                } else {
                    None
                };
                tx.execute("UPDATE tracked_posts SET next_check_at = ?2 WHERE id = ?1", params![id, next])?;
            }
            Ok(())
        })
        .map_err(to_err)?;
    Ok(())
}

/// Page through the account's posts, newest first, back to `since` or `cap` posts. Returns how
/// many new posts were tracked.
async fn discover(
    app: &Arc<App>,
    account_id: &str,
    connector_id: &str,
    since: i64,
    cap: usize,
    first: bool,
) -> Result<usize, ConnectorError> {
    let to_err = |e: crate::Error| ConnectorError::unknown(e.to_string());
    let newest_known: Option<String> = app
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT external_id FROM tracked_posts WHERE account_id = ?1 ORDER BY published_at DESC LIMIT 1",
                [account_id],
                |r| r.get(0),
            )
            .optional()?)
        })
        .map_err(to_err)?;
    let mut cursor: Option<String> = None;
    let mut found = 0usize;
    let mut added = 0usize;
    let connector_arc = app.registry.get(connector_id).expect("connector is registered");
    loop {
        let at = Discovery {
            since,
            cursor: cursor.clone(),
            newest_known: if first { None } else { newest_known.clone() },
        };
        let c = connector_arc.clone();
        let page = with_credentials(app, account_id, connector_id, |cx| {
            let c = c.clone();
            let at = at.clone();
            async move { c.discover_posts(&cx, &at).await }
        })
        .await?;
        let now = app.now();
        let mut reached_end = false;
        let posts: Vec<NewTracked> = page
            .items
            .iter()
            .filter(|p| {
                if p.published_at < since {
                    reached_end = true;
                }
                p.published_at >= since
            })
            .filter_map(|p| {
                Some(NewTracked {
                    account_id: account_id.into(),
                    connector: connector_id.into(),
                    external_id: ids::normalise(connector_id, &p.external_id)?,
                    url: p.url.clone(),
                    kind: p.kind.clone(),
                    excerpt: p.text.as_deref().filter(|t| !t.trim().is_empty()).map(super::excerpt),
                    published_at: p.published_at,
                })
            })
            .take(cap - found)
            .collect();
        found += posts.len();
        let hit_known = newest_known.as_ref().is_some_and(|k| posts.iter().any(|p| &p.external_id == k));
        app.store
            .write(|tx| {
                for p in &posts {
                    let (_, new) = super::upsert_tracked(tx, p, now, first_check(p.published_at, now))?;
                    if new {
                        added += 1;
                    }
                }
                Ok(())
            })
            .map_err(to_err)?;
        cursor = page.next;
        if cursor.is_none() || reached_end || found >= cap || (!first && hit_known) {
            break;
        }
    }
    Ok(added)
}

// ---------------------------------------------------------------------------------------------
// Collect now

/// Collect one account now. Refused, with the time the next collection is allowed, when it was
/// collected less than 15 minutes ago.
pub async fn collect_now(app: &Arc<App>, account_id: &str) -> Result<RunReport> {
    collect_by_hand(app, account_id, Mode::Now).await
}

/// Find every post the account ever published (up to 5,000) and collect each one's numbers once,
/// with a year of account numbers. Refused for a platform that charges per read, and within 15
/// minutes of the last collection.
pub async fn scan_all(app: &Arc<App>, account_id: &str) -> Result<RunReport> {
    let a = accounts::get(app, account_id)?;
    if let Some(c) = app.registry.get(&a.connector)
        && c.analytics_cost(30).is_some()
    {
        return Err(crate::Error::invalid(vec![
            crate::Problem::new(
                "scan_costs_money",
                format!(
                    "{} charges for every read, so Sendcast does not scan all its posts",
                    c.descriptor().name
                ),
            )
            .hint("Use analytics-collect, which reads only new posts."),
        ]));
    }
    collect_by_hand(app, account_id, Mode::Scan).await
}

async fn collect_by_hand(app: &Arc<App>, account_id: &str, mode: Mode) -> Result<RunReport> {
    let a = accounts::get(app, account_id)?;
    let c = app.registry.get(&a.connector).ok_or_else(|| crate::Error::internal("connector missing"))?;
    if c.analytics().auto.is_none() {
        return Err(crate::Error::invalid(vec![
            crate::Problem::new(
                "no_automatic_analytics",
                format!("{} does not collect analytics automatically", c.descriptor().name),
            )
            .hint(if c.analytics().import.is_some() {
                "Import the platform's export instead."
            } else {
                ""
            }),
        ]));
    }
    let state = ensure_state(app, account_id, c.as_ref())?;
    let now = app.now();
    if let Some(last) = state.last_collected_at
        && now < last + COLLECT_NOW_SECS
    {
        let next = crate::core::time::to_rfc3339(last + COLLECT_NOW_SECS);
        return Err(crate::Error::invalid(vec![crate::Problem::new(
            "collected_recently",
            format!("This account was collected less than 15 minutes ago; the next collection is allowed at {next}"),
        )
        .hint(format!("next_allowed_at={next}"))]));
    }
    let secret = accounts::secret(app, account_id)?;
    if !state.enabled || state.permission_denied || !c.analytics_permitted(&secret) {
        let why = if !state.enabled {
            "Turn analytics on for this account first."
        } else {
            "Reconnect the account to collect analytics."
        };
        return Err(crate::Error::invalid(vec![crate::Problem::new("analytics_unavailable", why)]));
    }
    if !claim(app, account_id, now)? {
        return Err(crate::Error::invalid(vec![crate::Problem::new(
            "collecting",
            "This account's analytics are being collected right now",
        )]));
    }
    Ok(run_claimed(app, account_id, mode).await)
}

#[cfg(test)]
#[path = "collect_tests.rs"]
mod tests;
