//! The scheduler (design decision 5): one task that sleeps until the earliest due item — a target,
//! a processing poll, a token refresh, an expired claim or the daily cleanup — and is woken early
//! when any of these change. There is no fixed polling interval.
//!
//! A target is claimed by one conditional update; only the process whose update changed the row
//! publishes it, so two processes on one data directory never publish a target twice. The claim is
//! named per attempt: an attempt whose claim ran out cannot write over the one that replaced it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::app::App;
use crate::connectors::{ConnectorError, ErrorClass, Outcome, ProgressSink, PublishCx, TargetContent};
use crate::core::accounts;
use crate::core::validation::{PartInput, resolve_parts};

/// Publishes running at once, to bound memory.
pub const MAX_CONCURRENT: usize = 2;
/// Attempts before a temporary failure becomes final.
pub const MAX_ATTEMPTS: i64 = 5;
/// First wait after a temporary failure; doubled after each attempt.
pub const FIRST_BACKOFF_SECS: i64 = 30;
/// A claim not renewed for this long belongs to a process that stopped.
pub const LEASE_SECS: i64 = 180;
/// How often a running publish renews its claim.
const HEARTBEAT_SECS: u64 = 60;
/// Refresh tokens this long before they expire.
pub const REFRESH_AHEAD_SECS: i64 = 600;
/// Renewals running at once, apart from publishing, so a slow account server holds up neither.
const MAX_REFRESHES: usize = 4;
/// Longest a platform may take to renew an account's access.
const REFRESH_TIMEOUT: Duration = Duration::from_secs(60);
/// Wait after a renewal that failed for a temporary reason.
const REFRESH_RETRY_SECS: i64 = 300;
/// Longest sleep, so a suspended machine catches up within the hour.
const MAX_SLEEP_SECS: i64 = 3600;

pub struct Scheduler {
    app: Arc<App>,
    slots: Arc<Semaphore>,
    /// Analytics collection runs in its own single slot and never takes a publishing slot.
    analytics_slot: Arc<Semaphore>,
    /// Times the timer woke up (for the idle test and diagnostics).
    pub wakeups: AtomicU64,
    refresh_slots: Arc<Semaphore>,
    refreshes: Arc<std::sync::Mutex<Refreshes>>,
    /// Told after each look at the queue, so alerts go out from their own task.
    looked: Arc<tokio::sync::Notify>,
}

#[derive(Default)]
struct Refreshes {
    /// Accounts being renewed now.
    running: HashSet<String>,
    /// Accounts whose renewal failed for a temporary reason: retry after this time.
    retry_at: HashMap<String, i64>,
}

impl Refreshes {
    /// When to renew an account whose renewal is due at `due`; `None` while it is being renewed.
    fn next(&self, id: &str, due: i64) -> Option<i64> {
        if self.running.contains(id) {
            return None;
        }
        Some(self.retry_at.get(id).map_or(due, |t| due.max(*t)))
    }
}

/// Ends a renewal's entry in `running`, also when its task is dropped or panics.
struct Running {
    id: String,
    refreshes: Arc<std::sync::Mutex<Refreshes>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.refreshes.lock().unwrap_or_else(|e| e.into_inner()).running.remove(&self.id);
    }
}

impl Scheduler {
    pub fn new(app: Arc<App>) -> Arc<Scheduler> {
        Arc::new(Scheduler {
            app,
            slots: Arc::new(Semaphore::new(MAX_CONCURRENT)),
            analytics_slot: Arc::new(Semaphore::new(1)),
            wakeups: AtomicU64::new(0),
            refresh_slots: Arc::new(Semaphore::new(MAX_REFRESHES)),
            refreshes: Default::default(),
            looked: Default::default(),
        })
    }

    /// Run until the process ends: recover, then publish what is due and sleep until the next item.
    pub async fn run(self: Arc<Self>) {
        match recover_at_start(&self.app) {
            Ok(r) if r.any() => tracing::info!(
                missed = r.missed,
                resumed = r.resumed,
                attention = r.attention,
                "recovered after start"
            ),
            Err(e) => tracing::error!("recovery failed: {e}"),
            _ => {}
        }
        // Dropped, and so stopped, together with this loop.
        let mut alerts = tokio::task::JoinSet::new();
        alerts.spawn(crate::core::alerts::watch(self.app.clone(), self.looked.clone()));
        loop {
            if let Err(e) = self.clone().dispatch().await {
                tracing::error!("scheduler: {e}");
            }
            self.looked.notify_one();
            let wait = match self.next_wake() {
                Ok(Some(t)) => (t - self.app.now()).clamp(0, MAX_SLEEP_SECS),
                Ok(None) => MAX_SLEEP_SECS,
                Err(e) => {
                    tracing::error!("scheduler: {e}");
                    60
                }
            };
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(wait as u64)) => {}
                _ = self.app.wake.notified() => {}
            }
            self.wakeups.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Start everything due now. Returns the spawned tasks.
    pub async fn dispatch(self: Arc<Self>) -> crate::Result<Vec<tokio::task::JoinHandle<()>>> {
        let app = &self.app;
        let now = app.now();
        let mut tasks = vec![];
        expire_leases(app, now)?;
        crate::core::comments::expire_leases(app, now)?;
        crate::core::comments::promote(app, now)?;
        crate::core::oauth::purge_pending(app, now)?;
        tasks.extend(self.refresh_due(now));
        if cleanup_due(app, now)? {
            match app.media.cleanup(&app.store, now, app.config.media_retention_days) {
                Ok(n) if n > 0 => tracing::info!(deleted = n, "media cleanup"),
                Err(e) => tracing::error!("media cleanup: {e}"),
                _ => {}
            }
            app.set_setting("last_cleanup", &now.to_string())?;
        }
        let due: Vec<(String, String)> = app.store.read(|c| {
            let mut st = c.prepare(
                "SELECT id, state FROM targets WHERE state IN ('scheduled', 'processing') AND due_at IS NOT NULL
                 AND due_at <= ?1 ORDER BY due_at LIMIT 50",
            )?;
            let rows = st.query_map([now], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })?;
        for (id, state) in due {
            let Ok(permit) = self.slots.clone().try_acquire_owned() else { break };
            let job = if state == "processing" { Job::Poll } else { Job::Publish };
            let Some(token) = claim(app, &id, job, now)? else { continue };
            let app = app.clone();
            tasks.push(tokio::spawn(async move {
                run_target(&app, &id, job, &token).await;
                drop(permit);
                app.poke();
            }));
        }
        // Comments share the publishing slots, after the targets.
        for id in crate::core::comments::due(app, now)? {
            let Ok(permit) = self.slots.clone().try_acquire_owned() else { break };
            let Some(token) = crate::core::comments::claim(app, &id, now)? else { continue };
            let app = app.clone();
            tasks.push(tokio::spawn(async move {
                crate::core::comments::run_claimed(&app, &id, &token).await;
                drop(permit);
                app.poke();
            }));
        }
        // Analytics: one account at a time, after publishing has taken what it needs.
        if let Ok(permit) = self.analytics_slot.clone().try_acquire_owned() {
            for account in crate::analytics::collect::due_accounts(app, now)? {
                if !crate::analytics::collect::claim(app, &account, now)? {
                    continue;
                }
                let app = app.clone();
                tasks.push(tokio::spawn(async move {
                    crate::analytics::collect::run_claimed(
                        &app,
                        &account,
                        crate::analytics::collect::Mode::Due,
                    )
                    .await;
                    drop(permit);
                }));
                break;
            }
        }
        Ok(tasks)
    }

    /// Dispatch and wait for the started work (tests).
    pub async fn step(self: &Arc<Self>) {
        if let Ok(tasks) = self.clone().dispatch().await {
            for t in tasks {
                let _ = t.await;
            }
        }
    }

    /// Start renewing every account whose access ends soon, each in its own task.
    fn refresh_due(&self, now: i64) -> Vec<tokio::task::JoinHandle<()>> {
        let mut tasks = vec![];
        for (id, due) in refresh_times(&self.app).unwrap_or_default() {
            let running = {
                let mut r = self.refreshes.lock().unwrap_or_else(|e| e.into_inner());
                if r.next(&id, due).is_none_or(|t| t > now) {
                    continue;
                }
                let Ok(permit) = self.refresh_slots.clone().try_acquire_owned() else { break };
                r.running.insert(id.clone());
                (Running { id: id.clone(), refreshes: self.refreshes.clone() }, permit)
            };
            let app = self.app.clone();
            tasks.push(tokio::spawn(async move {
                renew(&app, &id, &running.0.refreshes).await;
                drop(running);
                app.poke();
            }));
        }
        tasks
    }

    /// The earliest time this scheduler has something to do. Renewals that run now or wait to be
    /// tried again do not wake it; with every slot taken, the next one starts when one ends.
    fn next_wake(&self) -> crate::Result<Option<i64>> {
        let full = self.refresh_slots.available_permits() == 0;
        let refresh = refresh_times(&self.app)?
            .into_iter()
            .filter(|_| !full)
            .filter_map(|(id, due)| self.refreshes.lock().unwrap_or_else(|e| e.into_inner()).next(&id, due))
            .min();
        Ok([next_work(&self.app)?, refresh].into_iter().flatten().min())
    }
}

/// Renew one account in the background and note what came of it.
async fn renew(app: &App, id: &str, refreshes: &std::sync::Mutex<Refreshes>) {
    let before = accounts::sealed_secret(app, id).ok();
    let result = refresh_account(app, id).await;
    let mut r = refreshes.lock().unwrap_or_else(|e| e.into_inner());
    match result {
        Ok(true) => {
            r.retry_at.remove(id);
        }
        Err(e) if e.class != ErrorClass::Temporary => {
            r.retry_at.remove(id);
            // Not for an account that was disconnected or connected again meanwhile.
            if before.is_some() && before == accounts::sealed_secret(app, id).ok() {
                let _ = accounts::mark_reconnect_required(
                    app,
                    id,
                    &format!("Renewing access failed: {}", e.message),
                );
            }
        }
        // Counted from the end, by a fresh look at the clock: the attempt may have been slow.
        _ => {
            r.retry_at.insert(id.to_string(), app.now() + REFRESH_RETRY_SECS);
        }
    }
}

/// When each account's access should be renewed.
fn refresh_times(app: &App) -> crate::Result<Vec<(String, i64)>> {
    app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT id, expires_at FROM accounts WHERE has_refresh = 1 AND state = 'ok' AND expires_at IS NOT NULL
             ORDER BY expires_at",
        )?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)?.saturating_sub(REFRESH_AHEAD_SECS))))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Job {
    Publish,
    Poll,
}

/// The earliest time any scheduler has something to do.
pub fn next_wake(app: &App) -> crate::Result<Option<i64>> {
    let refresh = refresh_times(app)?.into_iter().map(|(_, t)| t).min();
    Ok([next_work(app)?, refresh].into_iter().flatten().min())
}

/// The earliest time for anything but renewing access.
fn next_work(app: &App) -> crate::Result<Option<i64>> {
    app.store.read(|c| {
        let targets: Option<i64> = c.query_row(
            "SELECT MIN(due_at) FROM targets WHERE state IN ('scheduled', 'processing') AND due_at IS NOT NULL",
            [],
            |r| r.get(0),
        )?;
        let leases: Option<i64> = c.query_row(
            "SELECT MIN(claimed_at) + ?1 FROM targets WHERE (state = 'publishing') OR (state = 'processing' AND due_at IS NULL)",
            [LEASE_SECS],
            |r| r.get(0),
        )?;
        let last_cleanup: Option<String> =
            c.query_row("SELECT value FROM settings WHERE key = 'last_cleanup'", [], |r| r.get(0)).optional()?;
        let cleanup = last_cleanup.and_then(|v| v.parse::<i64>().ok()).map(|t| t + 86_400);
        let pending: Option<i64> =
            c.query_row("SELECT MIN(expires_at) + 1 FROM pending_logins", [], |r| r.get(0))?;
        Ok([targets, leases, cleanup, pending].into_iter().flatten().min())
    })
    .and_then(|t| {
        Ok([t, crate::analytics::collect::next_due(app)?, crate::core::comments::next_wake(app)?]
            .into_iter()
            .flatten()
            .min())
    })
}

fn cleanup_due(app: &App, now: i64) -> crate::Result<bool> {
    match app.setting("last_cleanup")?.and_then(|v| v.parse::<i64>().ok()) {
        None => {
            // First start: the first cleanup is a day away.
            app.set_setting("last_cleanup", &now.to_string())?;
            Ok(false)
        }
        Some(t) => Ok(now >= t + 86_400),
    }
}

/// Take a target for one attempt. The claim's name comes back only when this update changed the row.
fn claim(app: &App, id: &str, job: Job, now: i64) -> crate::Result<Option<String>> {
    let token = format!("{}:{}", app.worker_id, crate::new_id("run"));
    let worker = &token;
    app.store.write(|tx| {
        let n = match job {
            Job::Publish => tx.execute(
                "UPDATE targets SET state = 'publishing', claimed_by = ?2, claimed_at = ?3, attempts = attempts + 1,
                     due_at = NULL, updated_at = ?3
                 WHERE id = ?1 AND state = 'scheduled' AND due_at IS NOT NULL AND due_at <= ?3",
                params![id, worker, now],
            )?,
            Job::Poll => tx.execute(
                "UPDATE targets SET claimed_by = ?2, claimed_at = ?3, due_at = NULL, updated_at = ?3
                 WHERE id = ?1 AND state = 'processing' AND due_at IS NOT NULL AND due_at <= ?3",
                params![id, worker, now],
            )?,
        };
        if n == 1 && job == Job::Publish {
            tx.execute(
                "INSERT OR REPLACE INTO target_attempts (target_id, n, started_at)
                 SELECT id, attempts, ?2 FROM targets WHERE id = ?1",
                params![id, now],
            )?;
        }
        Ok(n == 1)
    })
    .map(|taken| taken.then_some(token))
}

/// Writes a target's progress, only while this attempt holds its claim.
struct DbSink {
    app: Arc<App>,
    target: String,
    claim: String,
}

impl ProgressSink for DbSink {
    fn save(&self, progress: &Value) -> Result<(), ConnectorError> {
        let now = self.app.now();
        let n = self
            .app
            .store
            .write(|tx| {
                Ok(tx.execute(
                    "UPDATE targets SET progress = ?2, claimed_at = ?3, updated_at = ?3 WHERE id = ?1 AND claimed_by = ?4",
                    params![self.target, progress.to_string(), now, self.claim],
                )?)
            })
            .map_err(|e| ConnectorError::unknown(format!("saving progress: {e}")))?;
        if n == 0 {
            return Err(ConnectorError::unknown("this attempt no longer holds the target"));
        }
        Ok(())
    }

    fn processing(&self) -> Result<(), ConnectorError> {
        let now = self.app.now();
        self.app
            .store
            .write(|tx| {
                tx.execute(
                    "UPDATE targets SET state = 'processing', updated_at = ?2 WHERE id = ?1 AND claimed_by = ?3",
                    params![self.target, now, self.claim],
                )?;
                Ok(())
            })
            .map_err(|e| ConnectorError::unknown(format!("saving state: {e}")))
    }
}

struct Loaded {
    account_id: String,
    connector: String,
    content: TargetContent,
    progress: Value,
    attempts: i64,
    deadline: Option<i64>,
}

fn load(app: &App, id: &str) -> crate::Result<Loaded> {
    type Row = (String, String, Option<String>, String, String, i64, Option<i64>, String, Option<i64>);
    let (account_id, connector, own, options, progress, attempts, deadline, shared, scheduled_at): Row = app.store.read(|c| {
        Ok(c.query_row(
            "SELECT t.account_id, t.connector, t.content, t.options, t.progress, t.attempts, t.processing_deadline,
                    p.content, p.scheduled_at
             FROM targets t JOIN posts p ON p.id = t.post_id WHERE t.id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)),
        )?)
    })?;
    let parts_in: Vec<PartInput> = match own.and_then(|o| serde_json::from_str::<Value>(&o).ok()) {
        Some(v) => serde_json::from_value(v["parts"].clone()).unwrap_or_default(),
        None => vec![serde_json::from_str(&shared).unwrap_or_default()],
    };
    let mut problems = vec![];
    let parts = resolve_parts(app, &parts_in, "parts", &mut problems);
    if let Some(p) = problems.first() {
        return Err(crate::Error::invalid(vec![p.clone()]));
    }
    let mut content = TargetContent {
        target_id: id.into(),
        parts,
        options: serde_json::from_str(&options).unwrap_or(json!({})),
        publish_at: Some(scheduled_at.unwrap_or_else(|| app.now()).min(app.now())),
        utc_offset_secs: app.utc_offset_at(scheduled_at.unwrap_or_else(|| app.now()).min(app.now())),
    };
    if let Some(c) = app.registry.get(&connector) {
        let mut opts = std::mem::take(&mut content.options);
        c.normalise_options(&mut opts, &content);
        content.options = opts;
    }
    Ok(Loaded {
        account_id,
        connector,
        content,
        progress: serde_json::from_str(&progress).unwrap_or(json!({})),
        attempts,
        deadline,
    })
}

/// Publish or poll one claimed target and record the outcome.
async fn run_target(app: &Arc<App>, id: &str, job: Job, claim: &str) {
    let heartbeat = {
        let app = app.clone();
        let id = id.to_string();
        let claim = claim.to_string();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(HEARTBEAT_SECS)).await;
                let now = app.now();
                let _ = app.store.write(|tx| {
                    tx.execute(
                        "UPDATE targets SET claimed_at = ?2 WHERE id = ?1 AND claimed_by = ?3",
                        params![id, now, claim],
                    )?;
                    Ok(())
                });
            }
        })
    };
    let result = attempt(app, id, job, claim).await;
    heartbeat.abort();
    if let Err(e) = result {
        tracing::error!(target_id = id, "recording outcome failed: {e}");
    }
}

async fn attempt(app: &Arc<App>, id: &str, job: Job, claim: &str) -> crate::Result<()> {
    let loaded = match load(app, id) {
        Ok(l) => l,
        Err(e) => return finish_failed(app, id, claim, &ConnectorError::invalid(e.to_string()), false),
    };
    let Some(connector) = app.registry.get(&loaded.connector) else {
        return finish_failed(
            app,
            id,
            claim,
            &ConnectorError::invalid(format!("the connector '{}' is not in this build", loaded.connector)),
            false,
        );
    };
    let timeout = connector.descriptor().processing_timeout_secs as i64;
    let mut refreshed = false;
    loop {
        let secret = match accounts::secret(app, &loaded.account_id) {
            Ok(s) => s,
            Err(_) => {
                return finish_failed(
                    app,
                    id,
                    claim,
                    &ConnectorError::invalid("the account is no longer connected"),
                    false,
                );
            }
        };
        let current_progress: Value = app
            .store
            .read(|c| {
                Ok(c.query_row("SELECT progress FROM targets WHERE id = ?1", [id], |r| {
                    r.get::<_, String>(0)
                })?)
            })
            .ok()
            .and_then(|p| serde_json::from_str(&p).ok())
            .unwrap_or_else(|| loaded.progress.clone());
        let mut cx = PublishCx {
            links: app.media_links(),
            http: app.http.clone(),
            account: accounts::view(app, &loaded.account_id)?,
            secret,
            app: accounts::app_keys(app, &loaded.connector)?,
            content: loaded.content.clone(),
            progress: current_progress,
            sink: Arc::new(DbSink { app: app.clone(), target: id.into(), claim: claim.into() }),
        };
        let c = connector.clone();
        // Each call runs as its own task: a panic in a connector fails this target only.
        let joined = tokio::spawn(async move {
            let r = match job {
                Job::Publish => c.publish(&mut cx).await,
                Job::Poll => c.poll(&mut cx).await,
            };
            (r, cx.progress)
        })
        .await;
        let (result, progress) = match joined {
            Ok(v) => v,
            Err(e) => {
                let msg = if e.is_panic() {
                    "the connector stopped with an internal error"
                } else {
                    "the publish task was cancelled"
                };
                (Err(ConnectorError::unknown(msg)), loaded.progress.clone())
            }
        };
        let now = app.now();
        match result {
            Ok(Outcome::Published { id: result_id, url }) => {
                let written = app.store.write(|tx| {
                    // A claim that ran out while the platform took its time still ends as published,
                    // unless another attempt has taken the target since.
                    let n = tx.execute(
                        "UPDATE targets SET state = 'published', result_id = ?2, result_url = ?3, published_at = ?4,
                             reason = NULL, claimed_by = NULL, due_at = NULL, processing_deadline = NULL, updated_at = ?4
                         WHERE id = ?1 AND (claimed_by = ?5
                             OR (claimed_by IS NULL AND state IN ('scheduled', 'processing', 'needs_attention')))",
                        params![id, result_id, url, now, claim],
                    )?;
                    if n == 0 {
                        return lost_claim(id);
                    }
                    record_attempt(tx, id, now, "published", None)?;
                    Ok(true)
                });
                if matches!(written, Ok(true))
                    && let Err(e) = crate::analytics::collect::track_published(app, id)
                {
                    tracing::warn!(target_id = id, "tracking the published post for analytics: {e}");
                }
                return written.map(|_| ());
            }
            Ok(Outcome::Processing { poll_after_secs }) => {
                let deadline = loaded.deadline.unwrap_or(now + timeout);
                if now >= deadline {
                    let name = connector.descriptor().name;
                    return set_state(
                        app,
                        id,
                        claim,
                        "needs_attention",
                        &format!(
                            "{name} reported no result within {} minutes; check the post on {name} before retrying",
                            timeout / 60
                        ),
                    );
                }
                let next = (now + poll_after_secs.max(1) as i64).min(deadline);
                return app.store.write(|tx| {
                    let n = tx.execute(
                        "UPDATE targets SET state = 'processing', due_at = ?2, processing_deadline = ?3, claimed_by = NULL,
                             updated_at = ?4 WHERE id = ?1 AND claimed_by = ?5",
                        params![id, next, deadline, now, claim],
                    )?;
                    if n == 0 {
                        return lost_claim(id).map(|_| ());
                    }
                    record_attempt(tx, id, now, "processing", None)?;
                    Ok(())
                });
            }
            Err(e) if e.class == ErrorClass::Credentials && !refreshed => {
                refreshed = true;
                match refresh_account(app, &loaded.account_id).await {
                    Ok(true) => continue, // repeat the request once
                    _ => return needs_reconnect(app, id, claim, &loaded.account_id, &e),
                }
            }
            Err(e) if e.class == ErrorClass::Credentials => {
                return needs_reconnect(app, id, claim, &loaded.account_id, &e);
            }
            Err(e) if e.class == ErrorClass::Temporary => {
                if job == Job::Poll {
                    let deadline = loaded.deadline.unwrap_or(now + timeout);
                    if now >= deadline {
                        return set_state(
                            app,
                            id,
                            claim,
                            "needs_attention",
                            &format!("no processing result: {}", e.message),
                        );
                    }
                    return app.store.write(|tx| {
                        tx.execute(
                            "UPDATE targets SET due_at = ?2, claimed_by = NULL, reason = ?3, updated_at = ?4
                             WHERE id = ?1 AND claimed_by = ?5",
                            params![id, (now + FIRST_BACKOFF_SECS).min(deadline), e.to_string(), now, claim],
                        )?;
                        Ok(())
                    });
                }
                if loaded.attempts >= MAX_ATTEMPTS {
                    return finish_failed(app, id, claim, &e, connector.published_partly(&progress));
                }
                let backoff = FIRST_BACKOFF_SECS << (loaded.attempts - 1).clamp(0, 10);
                let wait = backoff.max(i64::try_from(e.retry_after.unwrap_or(0)).unwrap_or(i64::MAX));
                return app.store.write(|tx| {
                    let n = tx.execute(
                        "UPDATE targets SET state = 'scheduled', due_at = ?2, reason = ?3, claimed_by = NULL, updated_at = ?4
                         WHERE id = ?1 AND claimed_by = ?5",
                        params![id, now.saturating_add(wait), e.to_string(), now, claim],
                    )?;
                    if n == 0 {
                        return lost_claim(id).map(|_| ());
                    }
                    record_attempt(tx, id, now, "retry", Some(&e.to_string()))?;
                    Ok(())
                });
            }
            Err(e) => return finish_failed(app, id, claim, &e, connector.published_partly(&progress)),
        }
    }
}

/// Another attempt took the target: this one's result is not its state any more.
fn lost_claim(id: &str) -> crate::Result<bool> {
    tracing::warn!(target_id = id, "an attempt ended after its claim ran out; its result is not recorded");
    Ok(false)
}

fn record_attempt(
    tx: &rusqlite::Transaction,
    id: &str,
    now: i64,
    outcome: &str,
    error: Option<&str>,
) -> crate::Result<()> {
    tx.execute(
        "UPDATE target_attempts SET finished_at = ?2, outcome = ?3, error = ?4
         WHERE target_id = ?1 AND n = (SELECT attempts FROM targets WHERE id = ?1)",
        params![id, now, outcome, error],
    )?;
    Ok(())
}

fn finish_failed(app: &App, id: &str, claim: &str, e: &ConnectorError, partly: bool) -> crate::Result<()> {
    let state = if partly { "partial" } else { "failed" };
    let now = app.now();
    app.store.write(|tx| {
        let n = tx.execute(
            "UPDATE targets SET state = ?2, reason = ?3, claimed_by = NULL, due_at = NULL, processing_deadline = NULL,
                 updated_at = ?4 WHERE id = ?1 AND claimed_by = ?5",
            params![id, state, e.to_string(), now, claim],
        )?;
        if n == 0 {
            return lost_claim(id).map(|_| ());
        }
        record_attempt(tx, id, now, state, Some(&e.to_string()))?;
        Ok(())
    })
}

fn set_state(app: &App, id: &str, claim: &str, state: &str, reason: &str) -> crate::Result<()> {
    let now = app.now();
    app.store.write(|tx| {
        let n = tx.execute(
            "UPDATE targets SET state = ?2, reason = ?3, claimed_by = NULL, due_at = NULL, processing_deadline = NULL,
                 updated_at = ?4 WHERE id = ?1 AND claimed_by = ?5",
            params![id, state, reason, now, claim],
        )?;
        if n == 0 {
            return lost_claim(id).map(|_| ());
        }
        record_attempt(tx, id, now, state, Some(reason))?;
        Ok(())
    })
}

fn needs_reconnect(app: &App, id: &str, claim: &str, account: &str, e: &ConnectorError) -> crate::Result<()> {
    accounts::mark_reconnect_required(
        app,
        account,
        &format!("The platform refused the credentials: {}", e.message),
    )?;
    set_state(app, id, claim, "needs_attention", &format!("The account needs reconnecting: {e}"))
}

/// Renew one account's access. `Ok(false)` when the platform cannot renew it.
/// Renewals of one account are serialised so a replaced refresh token is never used twice; a
/// server that does not answer holds up only its own account, and only for `REFRESH_TIMEOUT`.
pub async fn refresh_account(app: &App, account_id: &str) -> Result<bool, ConnectorError> {
    let lock = app.refresh_lock(account_id);
    let _guard = lock.lock().await;
    let a = accounts::get(app, account_id).map_err(|e| ConnectorError::invalid(e.to_string()))?;
    let connector =
        app.registry.get(&a.connector).ok_or_else(|| ConnectorError::invalid("connector missing"))?;
    let unknown = |e: crate::Error| ConnectorError::unknown(e.to_string());
    let sealed = accounts::sealed_secret(app, account_id).map_err(unknown)?;
    let secret = app.vault.open_json(&sealed).map_err(unknown)?;
    let keys = accounts::app_keys(app, &a.connector).map_err(unknown)?;
    let renewed = tokio::time::timeout(REFRESH_TIMEOUT, connector.refresh(&app.http, keys.as_ref(), &secret))
        .await
        .map_err(|_| {
            ConnectorError::new(
                ErrorClass::Temporary,
                format!("{} did not renew the access in time", connector.descriptor().name),
            )
        })??;
    match renewed {
        Some(renewed) => {
            if accounts::save_renewed(app, account_id, &sealed, &renewed).map_err(unknown)? {
                return Ok(true);
            }
            // Disconnected meanwhile: an error. Connected again meanwhile: the new access is there.
            accounts::get(app, account_id).map_err(|e| ConnectorError::invalid(e.to_string()))?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Reclaim targets whose claim ran out (their process stopped). What stopped the process may be
/// the target itself, so the limits on attempts and processing time hold here too.
fn expire_leases(app: &App, now: i64) -> crate::Result<usize> {
    struct Stale {
        id: String,
        state: String,
        connector: String,
        progress: String,
        attempts: i64,
        deadline: Option<i64>,
    }
    let stale: Vec<Stale> = app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT id, state, connector, progress, attempts, processing_deadline FROM targets
             WHERE ((state = 'publishing') OR (state = 'processing' AND due_at IS NULL)) AND claimed_at < ?1",
        )?;
        let rows = st
            .query_map([now - LEASE_SECS], |r| {
                Ok(Stale {
                    id: r.get(0)?,
                    state: r.get(1)?,
                    connector: r.get(2)?,
                    progress: r.get(3)?,
                    attempts: r.get(4)?,
                    deadline: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })?;
    let mut n = 0;
    for t in stale {
        let progress: Value = serde_json::from_str(&t.progress).unwrap_or(json!({}));
        let c = app.registry.get(&t.connector);
        let d = c.as_ref().map(|c| c.descriptor());
        let name = d.as_ref().map_or(t.connector.clone(), |d| d.name.clone());
        let timeout = d.as_ref().map_or(0, |d| d.processing_timeout_secs as i64);
        // The new state, when it is due, its processing deadline, and why.
        let (state, due, deadline, reason) = if t.state == "processing" {
            // Polling only reads the platform: safe to poll again, until the deadline.
            let deadline = t.deadline.unwrap_or(now + timeout);
            if now < deadline {
                ("processing", Some(now), Some(deadline), None)
            } else {
                let why = format!(
                    "Checking {name} was interrupted and its time is over; check the post on {name} before retrying"
                );
                ("needs_attention", None, None, Some(why))
            }
        } else if c.as_ref().is_some_and(|c| c.nothing_sent(&progress)) {
            if t.attempts < MAX_ATTEMPTS {
                // At once after the first interruption, then with growing waits.
                let wait = if t.attempts <= 1 { 0 } else { FIRST_BACKOFF_SECS << (t.attempts - 1).min(10) };
                ("scheduled", Some(now + wait), None, None)
            } else {
                let why = format!("Publishing was interrupted {} times before anything was sent", t.attempts);
                ("failed", None, None, Some(why))
            }
        } else {
            let partly = c.as_ref().is_some_and(|c| c.published_partly(&progress));
            let why = format!(
                "Publishing was interrupted{}; check {name} before retrying so nothing is posted twice",
                if partly { " after some parts were published" } else { "" }
            );
            ("needs_attention", None, None, Some(why))
        };
        n += app.store.write(|tx| {
            Ok(tx.execute(
                "UPDATE targets SET state = ?2, due_at = ?3, processing_deadline = ?4, reason = COALESCE(?5, reason),
                     claimed_by = NULL, updated_at = CASE WHEN state = ?2 THEN updated_at ELSE ?6 END
                 WHERE id = ?1 AND state = ?7 AND claimed_at < ?8",
                params![t.id, state, due, deadline, reason, now, t.state, now - LEASE_SECS],
            )?)
        })?;
    }
    Ok(n)
}

#[derive(Debug, Default, PartialEq)]
pub struct Recovery {
    pub missed: usize,
    pub resumed: usize,
    pub attention: usize,
}

impl Recovery {
    fn any(&self) -> bool {
        self.missed + self.resumed + self.attention > 0
    }
}

/// On start: targets missed by more than the grace period need attention instead of publishing;
/// targets left publishing by a stopped process are resumed only when nothing was sent.
pub fn recover_at_start(app: &App) -> crate::Result<Recovery> {
    let now = app.now();
    let grace = app.config.grace_secs;
    let missed = app.store.write(|tx| {
        Ok(tx.execute(
            "UPDATE targets SET state = 'needs_attention', due_at = NULL, updated_at = ?1,
                 reason = 'missed: the instance was not running at the scheduled time; publish it again if it is still wanted'
             WHERE state = 'scheduled' AND due_at < ?2 AND attempts = 0",
            params![now, now - grace],
        )?)
    })?;
    // Claims held by a process that is gone: at start, ours cannot be live, and a claim older
    // than the lease cannot belong to a live process either.
    let before: Vec<String> = app.store.read(|c| {
        let mut st = c.prepare("SELECT id FROM targets WHERE state = 'publishing' AND claimed_at < ?1")?;
        Ok(st.query_map([now - LEASE_SECS], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    expire_leases(app, now)?;
    let (mut resumed, mut attention) = (0, 0);
    for id in before {
        let st: String = app
            .store
            .read(|c| Ok(c.query_row("SELECT state FROM targets WHERE id = ?1", [&id], |r| r.get(0))?))?;
        match st.as_str() {
            "scheduled" => resumed += 1,
            "needs_attention" => attention += 1,
            _ => {}
        }
    }
    Ok(Recovery { missed, resumed, attention })
}

#[cfg(test)]
#[path = "scheduler_tests.rs"]
mod tests;
