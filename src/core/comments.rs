//! Comments under published posts (change add-post-comments). A target may carry one comment that
//! its account posts under its own published post. The text may link to other targets of the same
//! post with `{link:<account id>}` or `{link:<connector id>}`; each link becomes that target's
//! published address when the comment is posted.
//!
//! A comment is its own scheduled item (table `comments`): it waits until its target and every
//! linked target are published, is claimed by one conditional update, saves `sending` before the
//! request that makes it public, and is retried or reported like a target. Its state never changes
//! its target's state.

use std::sync::Arc;
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::App;
use crate::connectors::{CommentCx, Connector, ConnectorError, Counting, ErrorClass, Outcome, ProgressSink};
use crate::core::accounts;
use crate::core::time::to_rfc3339;
use crate::error::{Error, Problem, Result};
use crate::scheduler::{FIRST_BACKOFF_SECS, LEASE_SECS, MAX_ATTEMPTS};

/// How often a running comment renews its claim.
const HEARTBEAT_SECS: u64 = 60;
/// Validation counts a link on a platform that counts characters as an address this long.
pub const ASSUMED_LINK_CHARS: usize = 100;

// ---------------------------------------------------------------------------------------------
// Input and output

/// A comment the account posts under its own post once it is published.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommentInput {
    /// The comment's text. `{link:<account id>}` or `{link:<connector id>}` (when the post has one
    /// account of that connector, such as `{link:git_site}`) is replaced with the address of that
    /// target's published post; the comment waits until it is published.
    pub text: String,
}

/// The seven comment states.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommentState {
    /// Saved; waits until its post and every linked post are published.
    Waiting,
    /// Due to be posted.
    Scheduled,
    Posting,
    Posted,
    Failed,
    /// It may already be on the platform; check before retrying.
    NeedsAttention,
    Cancelled,
}

impl CommentState {
    pub const ALL: [CommentState; 7] = [
        CommentState::Waiting,
        CommentState::Scheduled,
        CommentState::Posting,
        CommentState::Posted,
        CommentState::Failed,
        CommentState::NeedsAttention,
        CommentState::Cancelled,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            CommentState::Waiting => "waiting",
            CommentState::Scheduled => "scheduled",
            CommentState::Posting => "posting",
            CommentState::Posted => "posted",
            CommentState::Failed => "failed",
            CommentState::NeedsAttention => "needs_attention",
            CommentState::Cancelled => "cancelled",
        }
    }
    pub fn parse(s: &str) -> CommentState {
        CommentState::ALL.into_iter().find(|st| st.as_str() == s).unwrap_or(CommentState::Failed)
    }
}

/// A target's comment as reported with the post.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct CommentView {
    pub text: String,
    pub state: CommentState,
    pub attempts: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub posted_at: Option<String>,
    /// Address of the posted comment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_id: Option<String>,
    /// What it waits for, or why it failed or needs attention.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Links

/// One `{link:<ref>}` in a text: its byte range and its reference.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub range: std::ops::Range<usize>,
    pub reference: String,
}

/// Every link in `text`, in order. A reference is letters, digits, `_` and `-`; anything else
/// between the braces is left as plain text.
pub fn links(text: &str) -> Vec<Link> {
    const OPEN: &str = "{link:";
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = text[from..].find(OPEN) {
        let start = from + i;
        let body_start = start + OPEN.len();
        match text[body_start..].find('}') {
            Some(j) => {
                let reference = &text[body_start..body_start + j];
                let ok = !reference.is_empty()
                    && reference.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
                if ok {
                    out.push(Link { range: start..body_start + j + 1, reference: reference.to_string() });
                    from = body_start + j + 1;
                } else {
                    from = body_start;
                }
            }
            None => break,
        }
    }
    out
}

/// `text` with every link replaced by `with(reference)`.
pub fn substitute(text: &str, mut with: impl FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for l in links(text) {
        out.push_str(&text[at..l.range.start]);
        out.push_str(&with(&l.reference));
        at = l.range.end;
    }
    out.push_str(&text[at..]);
    out
}

/// A stand-in address of the length validation assumes for a link not published yet: 23 on X
/// (X counts every address as 23), 100 characters elsewhere.
pub fn assumed_link(counting: Counting) -> String {
    let n = match counting {
        Counting::XWeighted => 23,
        Counting::Chars => ASSUMED_LINK_CHARS,
    };
    let head = "https://example.com/";
    format!("{head}{}", "x".repeat(n - head.len()))
}

/// A target of the post, as links see it.
#[derive(Debug, Clone)]
pub struct Peer {
    pub account_id: String,
    pub connector: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RefError {
    /// Names no other target of the post.
    Unknown,
    /// A connector id that several targets use; holds their account ids.
    Ambiguous(Vec<String>),
    /// Names the comment's own target.
    ToItself,
}

/// The target a reference names: an account id first, then a connector id that exactly one other
/// target of the post uses.
pub fn resolve<'a>(
    reference: &str,
    own_account: &str,
    peers: &'a [Peer],
) -> std::result::Result<&'a Peer, RefError> {
    if reference == own_account {
        return Err(RefError::ToItself);
    }
    if let Some(p) = peers.iter().find(|p| p.account_id == reference) {
        return Ok(p);
    }
    let same: Vec<&Peer> =
        peers.iter().filter(|p| p.connector == reference && p.account_id != own_account).collect();
    match same.len() {
        1 => Ok(same[0]),
        0 if peers.iter().any(|p| p.account_id == own_account && p.connector == reference) => {
            Err(RefError::ToItself)
        }
        0 => Err(RefError::Unknown),
        _ => Err(RefError::Ambiguous(same.iter().map(|p| p.account_id.clone()).collect())),
    }
}

/// Problems with the links of a comment, at `comment.text` (relative to the target).
pub fn link_problems(text: &str, own_account: &str, peers: &[Peer]) -> Vec<Problem> {
    let others: Vec<String> = peers
        .iter()
        .filter(|p| p.account_id != own_account)
        .map(|p| format!("{{link:{}}} ({} on {})", p.account_id, p.name, p.connector))
        .collect();
    let can = if others.is_empty() {
        "The post has no other target to link to.".to_string()
    } else {
        format!("It can link to: {}.", others.join(", "))
    };
    links(text)
        .into_iter()
        .filter_map(|l| {
            let r = &l.reference;
            match resolve(r, own_account, peers) {
                Ok(_) => None,
                Err(RefError::ToItself) => Some(
                    Problem::new(
                        "comment_link_to_itself",
                        format!("{{link:{r}}} names this comment's own post"),
                    )
                    .hint("A comment is posted under its own post; link to another account of the post."),
                ),
                Err(RefError::Unknown) => Some(
                    Problem::new(
                        "comment_link_unknown",
                        format!("{{link:{r}}} names no other account of this post"),
                    )
                    .hint(can.clone()),
                ),
                Err(RefError::Ambiguous(ids)) => Some(
                    Problem::new(
                        "comment_link_ambiguous",
                        format!("{{link:{r}}} matches {} accounts of this post", ids.len()),
                    )
                    .hint(format!(
                        "Use the account id instead: {}.",
                        ids.iter().map(|i| format!("{{link:{i}}}")).collect::<Vec<_>>().join(" or ")
                    )),
                ),
            }
            .map(|p| p.at("comment.text"))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Storage with the post

/// Save, replace or remove a target's comment while saving its post. A posted comment is kept.
pub fn store(tx: &rusqlite::Transaction, target_id: &str, text: Option<&str>, now: i64) -> Result<()> {
    match text {
        Some(text) => {
            tx.execute(
                "INSERT INTO comments (target_id, text, state, updated_at) VALUES (?1, ?2, 'waiting', ?3)
                 ON CONFLICT(target_id) DO UPDATE SET text = excluded.text, state = 'waiting', due_at = NULL,
                     attempts = 0, claimed_by = NULL, claimed_at = NULL, progress = '{}', processing_deadline = NULL,
                     result_id = NULL, result_url = NULL, posted_at = NULL, reason = NULL, updated_at = excluded.updated_at
                 WHERE comments.state NOT IN ('posted', 'posting')",
                params![target_id, text, now],
            )?;
        }
        None => {
            tx.execute(
                "DELETE FROM comments WHERE target_id = ?1 AND state NOT IN ('posted', 'posting')",
                [target_id],
            )?;
        }
    }
    Ok(())
}

/// The comment's text as saved, if the target has one.
pub fn text_of(app: &App, target_id: &str) -> Result<Option<String>> {
    app.store.read(|c| {
        Ok(c.query_row("SELECT text FROM comments WHERE target_id = ?1", [target_id], |r| r.get(0))
            .optional()?)
    })
}

pub fn view(app: &App, target_id: &str) -> Result<Option<CommentView>> {
    type Row =
        (String, String, i64, Option<i64>, Option<i64>, Option<String>, Option<String>, Option<String>);
    let row: Option<Row> = app.store.read(|c| {
        Ok(c.query_row(
            "SELECT text, state, attempts, due_at, posted_at, result_url, result_id, reason FROM comments WHERE target_id = ?1",
            [target_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
        )
        .optional()?)
    })?;
    Ok(row.map(|(text, state, attempts, due_at, posted_at, url, result_id, reason)| CommentView {
        text,
        state: CommentState::parse(&state),
        attempts,
        due_at: due_at.map(to_rfc3339),
        posted_at: posted_at.map(to_rfc3339),
        url,
        result_id,
        reason,
    }))
}

/// Post a `failed` or `needs_attention` comment again, with fresh attempts. It waits again if a
/// linked target is not published.
pub fn retry(app: &App, target_id: &str) -> Result<crate::core::posts::Post> {
    let row: Option<(String, String)> = app.store.read(|c| {
        Ok(c.query_row(
            "SELECT t.post_id, c.state FROM comments c JOIN targets t ON t.id = c.target_id WHERE c.target_id = ?1",
            [target_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
    })?;
    let (post_id, state) = row.ok_or_else(|| {
        Error::not_found("unknown_comment", format!("The target '{target_id}' has no comment"))
            .with_hint("Get the post with `sendcast get-post` to see which targets have a comment.")
    })?;
    let state = CommentState::parse(&state);
    if !matches!(state, CommentState::Failed | CommentState::NeedsAttention) {
        return Err(Error::conflict(
            Problem::new(
                "comment_not_retryable",
                format!(
                    "The comment of target {target_id} is {}; only failed or needs-attention comments can be retried",
                    state.as_str()
                ),
            )
            .at("target_id"),
        ));
    }
    let now = app.now();
    app.store.write(|tx| {
        tx.execute(
            "UPDATE comments SET state = 'waiting', attempts = 0, reason = NULL, claimed_by = NULL, due_at = NULL,
                 processing_deadline = NULL, progress = '{}', updated_at = ?2
             WHERE target_id = ?1 AND state IN ('failed', 'needs_attention')",
            params![target_id, now],
        )?;
        Ok(())
    })?;
    app.poke();
    crate::core::posts::get(app, &post_id)
}

// ---------------------------------------------------------------------------------------------
// Scheduling

/// A target of a post with what links need from it.
struct PostTarget {
    account_id: String,
    connector: String,
    name: String,
    state: String,
    url: Option<String>,
}

fn post_targets(app: &App, post_id: &str) -> Result<Vec<PostTarget>> {
    let rows: Vec<(String, String, String, Option<String>)> = app.store.read(|c| {
        let mut st =
            c.prepare("SELECT account_id, connector, state, result_url FROM targets WHERE post_id = ?1")?;
        let rows = st
            .query_map([post_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })?;
    rows.into_iter()
        .map(|(account_id, connector, state, url)| {
            let name =
                accounts::name_of(app, &account_id)?.map(|n| n.0).unwrap_or_else(|| account_id.clone());
            Ok(PostTarget { account_id, connector, name, state, url })
        })
        .collect()
}

fn peers(targets: &[PostTarget]) -> Vec<Peer> {
    targets
        .iter()
        .filter(|t| t.state != "cancelled")
        .map(|t| Peer {
            account_id: t.account_id.clone(),
            connector: t.connector.clone(),
            name: t.name.clone(),
        })
        .collect()
}

fn state_words(state: &str) -> String {
    match state {
        "failed" | "partial" | "needs_attention" => {
            format!("{}; retry it to post this comment", state.replace('_', " "))
        }
        s => s.replace('_', " "),
    }
}

/// What a waiting comment should become now.
enum Next {
    Wait(String),
    Schedule,
    Cancel(String),
    Fail(String),
}

fn decide(text: &str, own: &PostTarget, targets: &[PostTarget]) -> Next {
    if own.state == "cancelled" {
        return Next::Cancel("Its post was cancelled".into());
    }
    let mut waits: Vec<String> = vec![];
    if own.state != "published" {
        waits.push(format!("this post ({})", state_words(&own.state)));
    }
    let all = peers(targets);
    for l in links(text) {
        let linked = match resolve(&l.reference, &own.account_id, &all) {
            Ok(p) => targets.iter().find(|t| t.account_id == p.account_id),
            Err(_) => {
                // A cancelled target is left out of `all`: cancelling it cancels the comment.
                if let Some(t) = targets.iter().find(|t| {
                    t.state == "cancelled" && (t.account_id == l.reference || t.connector == l.reference)
                }) {
                    return Next::Cancel(format!("{} was cancelled, so its link is unknown", t.name));
                }
                return Next::Fail(format!("{{link:{}}} names no other target of this post", l.reference));
            }
        };
        let Some(t) = linked else { continue };
        if t.state != "published" {
            let w = format!("{} ({})", t.name, state_words(&t.state));
            if !waits.contains(&w) {
                waits.push(w);
            }
        } else if t.url.as_deref().is_none_or(str::is_empty) {
            return Next::Fail(format!("{} was published without an address to link to", t.name));
        }
    }
    if waits.is_empty() { Next::Schedule } else { Next::Wait(format!("Waiting for {}", waits.join(" and "))) }
}

/// Move waiting comments on: schedule those whose posts are all published, cancel those whose
/// post or linked post was cancelled, and keep a reason on the rest naming what they wait for.
pub fn promote(app: &App, now: i64) -> Result<()> {
    let waiting: Vec<(String, String, Option<String>, String)> = app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT c.target_id, c.text, c.reason, t.post_id FROM comments c JOIN targets t ON t.id = c.target_id
             WHERE c.state = 'waiting'",
        )?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })?;
    for (target_id, text, reason, post_id) in waiting {
        let targets = post_targets(app, &post_id)?;
        let own_account: Option<String> = app.store.read(|c| {
            Ok(c.query_row("SELECT account_id FROM targets WHERE id = ?1", [&target_id], |r| r.get(0))
                .optional()?)
        })?;
        let Some(own) = own_account.and_then(|a| targets.iter().find(|t| t.account_id == a)) else {
            continue;
        };
        let (state, new_reason, due) = match decide(&text, own, &targets) {
            Next::Wait(why) if reason.as_deref() == Some(why.as_str()) => continue,
            Next::Wait(why) => ("waiting", Some(why), None),
            Next::Schedule => ("scheduled", None, Some(now)),
            Next::Cancel(why) => ("cancelled", Some(why), None),
            Next::Fail(why) => ("failed", Some(why), None),
        };
        app.store.write(|tx| {
            tx.execute(
                "UPDATE comments SET state = ?2, reason = ?3, due_at = ?4, updated_at = ?5
                 WHERE target_id = ?1 AND state = 'waiting'",
                params![target_id, state, new_reason, due, now],
            )?;
            Ok(())
        })?;
    }
    Ok(())
}

/// Comments due now, oldest first.
pub fn due(app: &App, now: i64) -> Result<Vec<String>> {
    app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT target_id FROM comments WHERE state = 'scheduled' AND due_at IS NOT NULL AND due_at <= ?1
             ORDER BY due_at LIMIT 50",
        )?;
        Ok(st.query_map([now], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?)
    })
}

/// The earliest time a comment needs the scheduler: one due, or a claim running out.
pub fn next_wake(app: &App) -> Result<Option<i64>> {
    app.store.read(|c| {
        let due: Option<i64> = c.query_row(
            "SELECT MIN(due_at) FROM comments WHERE state = 'scheduled' AND due_at IS NOT NULL",
            [],
            |r| r.get(0),
        )?;
        let lease: Option<i64> = c.query_row(
            "SELECT MIN(claimed_at) + ?1 FROM comments WHERE state = 'posting'",
            [LEASE_SECS],
            |r| r.get(0),
        )?;
        Ok([due, lease].into_iter().flatten().min())
    })
}

/// Take a due comment for this process. Returns the claim's token only to the process whose update
/// changed the row; every later write about this attempt is conditional on that token, so a
/// stale task of the same process (after a suspend) cannot record an outcome.
pub fn claim(app: &App, target_id: &str, now: i64) -> Result<Option<String>> {
    let token = format!("{}:{}", app.worker_id, crate::new_id("claim"));
    let n = app.store.write(|tx| {
        Ok(tx.execute(
            "UPDATE comments SET state = 'posting', claimed_by = ?2, claimed_at = ?3, attempts = attempts + 1,
                 due_at = NULL, updated_at = ?3
             WHERE target_id = ?1 AND state = 'scheduled' AND due_at IS NOT NULL AND due_at <= ?3",
            params![target_id, token, now],
        )?)
    })?;
    Ok((n == 1).then_some(token))
}

/// Reclaim comments whose claim ran out: one that may have been sent needs attention, any other
/// is posted again.
pub fn expire_leases(app: &App, now: i64) -> Result<usize> {
    let stale: Vec<(String, String, i64)> = app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT target_id, progress, attempts FROM comments WHERE state = 'posting' AND claimed_at < ?1",
        )?;
        let rows = st
            .query_map([now - LEASE_SECS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })?;
    let mut n = 0;
    for (id, progress, attempts) in stale {
        let sent = serde_json::from_str::<Value>(&progress).ok().is_some_and(|p| p["sending"] == json!(true));
        n += app.store.write(|tx| {
            Ok(if sent {
                tx.execute(
                    "UPDATE comments SET state = 'needs_attention', claimed_by = NULL, updated_at = ?2,
                         reason = 'Posting the comment was interrupted after it was sent; check the post before retrying so it is not posted twice'
                     WHERE target_id = ?1 AND state = 'posting' AND claimed_at < ?3",
                    params![id, now, now - LEASE_SECS],
                )?
            } else if attempts >= MAX_ATTEMPTS {
                // What stopped the process may be this comment's own server: not for ever.
                tx.execute(
                    "UPDATE comments SET state = 'failed', claimed_by = NULL, due_at = NULL, updated_at = ?2,
                         reason = 'Posting the comment was interrupted too many times before it was sent'
                     WHERE target_id = ?1 AND state = 'posting' AND claimed_at < ?3",
                    params![id, now, now - LEASE_SECS],
                )?
            } else {
                tx.execute(
                    "UPDATE comments SET state = 'scheduled', due_at = ?2, claimed_by = NULL, updated_at = ?2
                     WHERE target_id = ?1 AND state = 'posting' AND claimed_at < ?3",
                    params![id, now, now - LEASE_SECS],
                )?
            })
        })?;
    }
    Ok(n)
}

/// Writes a comment's progress, only while this attempt holds its claim.
struct CommentSink {
    app: Arc<App>,
    target: String,
    token: String,
}

impl ProgressSink for CommentSink {
    fn save(&self, progress: &Value) -> std::result::Result<(), ConnectorError> {
        let now = self.app.now();
        let n = self
            .app
            .store
            .write(|tx| {
                Ok(tx.execute(
                    "UPDATE comments SET progress = ?2, claimed_at = ?3, updated_at = ?3
                     WHERE target_id = ?1 AND claimed_by = ?4 AND state = 'posting'",
                    params![self.target, progress.to_string(), now, self.token],
                )?)
            })
            .map_err(|e| ConnectorError::unknown(format!("saving comment progress: {e}")))?;
        if n == 0 {
            return Err(ConnectorError::unknown("this process no longer holds the comment"));
        }
        Ok(())
    }
}

/// One claimed attempt: the comment's target and the token every write is conditional on.
struct Claimed<'a> {
    app: &'a Arc<App>,
    target_id: &'a str,
    token: &'a str,
}

impl Claimed<'_> {
    /// Update the comment while this attempt still holds it; `sql` uses ?1 for the target, ?2 for
    /// the token, ?3 for now and ?4… for `extra`.
    fn write(&self, set: &str, extra: &[&dyn rusqlite::ToSql]) -> Result<()> {
        let now = self.app.now();
        let sql = format!(
            "UPDATE comments SET {set}, claimed_by = NULL, updated_at = ?3
             WHERE target_id = ?1 AND claimed_by = ?2 AND state = 'posting'"
        );
        let mut args: Vec<&dyn rusqlite::ToSql> = vec![&self.target_id, &self.token, &now];
        args.extend_from_slice(extra);
        self.app.store.write(|tx| {
            tx.execute(&sql, args.as_slice())?;
            Ok(())
        })
    }

    fn finish(&self, state: &str, reason: &str) -> Result<()> {
        self.write("state = ?4, reason = ?5, due_at = NULL, processing_deadline = NULL", &[&state, &reason])
    }

    /// Back to `scheduled` at `at` without using an attempt (a wait, not a failure).
    fn later(&self, at: i64, deadline: i64, reason: &str) -> Result<()> {
        self.write(
            "state = 'scheduled', due_at = ?4, processing_deadline = ?5, reason = ?6, attempts = MAX(attempts - 1, 0)",
            &[&at, &deadline, &reason],
        )
    }
}

struct Loaded {
    text: String,
    attempts: i64,
    deadline: Option<i64>,
    account_id: String,
    connector: String,
    post_id: String,
    post_url: Option<String>,
    post_progress: Value,
    options: Value,
}

fn load(app: &App, target_id: &str) -> Result<(Loaded, String)> {
    type Row =
        (String, i64, Option<i64>, String, String, Option<String>, Option<String>, String, String, String);
    let (text, attempts, deadline, account_id, connector, result_id, result_url, options, post, progress): Row =
        app.store.read(|c| {
            Ok(c.query_row(
                "SELECT c.text, c.attempts, c.processing_deadline, t.account_id, t.connector, t.result_id, t.result_url,
                        t.options, t.post_id, t.progress
                 FROM comments c JOIN targets t ON t.id = c.target_id WHERE c.target_id = ?1",
                [target_id],
                |r| {
                    Ok((
                        r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?,
                        r.get(9)?,
                    ))
                },
            )?)
        })?;
    Ok((
        Loaded {
            text,
            attempts,
            deadline,
            account_id,
            connector,
            post_id: result_id.unwrap_or_default(),
            post_url: result_url,
            post_progress: serde_json::from_str(&progress).unwrap_or(json!({})),
            options: serde_json::from_str(&options).unwrap_or(json!({})),
        },
        post,
    ))
}

/// A link resolved to a published address.
struct Resolved {
    url: String,
    /// The target's name, and whether its address answers only a while after publishing.
    name: String,
    lags: bool,
}

/// Longest published address put into a comment.
const MAX_ADDRESS: usize = 2048;

/// Whether what a platform returned as a post's address is one, and nothing else. A self-hosted
/// server chooses it, and it goes into text published on the owner's other accounts.
fn is_address(u: &str) -> bool {
    u.len() <= MAX_ADDRESS
        && (u.starts_with("https://") || u.starts_with("http://"))
        && !u.chars().any(|c| c.is_whitespace() || c.is_control() || "<>\"`{}|\\^".contains(c))
        && reqwest::Url::parse(u)
            .is_ok_and(|p| p.has_host() && p.username().is_empty() && p.password().is_none())
}

/// The comment's text with every link replaced by the linked target's published address.
fn resolved_text(app: &App, l: &Loaded, post: &str) -> std::result::Result<(String, Vec<Resolved>), String> {
    let targets = post_targets(app, post).map_err(|e| e.to_string())?;
    let all = peers(&targets);
    let mut missing = None;
    let mut bad = None;
    let mut used = vec![];
    let text = substitute(&l.text, |r| {
        let t = resolve(r, &l.account_id, &all)
            .ok()
            .and_then(|p| targets.iter().find(|t| t.account_id == p.account_id && t.state == "published"))
            .filter(|t| t.url.as_deref().is_some_and(|u| !u.is_empty()));
        match t {
            Some(t) => {
                let url = t.url.clone().unwrap_or_default();
                if !is_address(&url) {
                    bad.get_or_insert_with(|| t.name.clone());
                }
                let lags = app.registry.get(&t.connector).is_some_and(|c| c.published_address_lags());
                used.push(Resolved { url: url.clone(), name: t.name.clone(), lags });
                url
            }
            None => {
                missing.get_or_insert_with(|| r.to_string());
                String::new()
            }
        }
    });
    match (missing, bad) {
        (Some(r), _) => Err(format!("{{link:{r}}} has no published address to link to")),
        (_, Some(name)) => Err(format!("{name} returned something that is not a web address for its post")),
        (None, None) => Ok((text, used)),
    }
}

/// How long a comment waits for a linked page that answers only after publishing (a site's build).
pub const LINK_WAIT_SECS: i64 = 30 * 60;
const LINK_CHECK_SECS: i64 = 60;

/// The first linked address that does not answer yet, of a target whose address lags.
async fn unreachable_link(app: &App, links: &[Resolved]) -> Option<String> {
    for l in links.iter().filter(|l| l.lags) {
        let ok = match app.downloads.get(&l.url).timeout(Duration::from_secs(15)).send().await {
            Ok(r) => r.status().is_success(),
            Err(_) => false,
        };
        if !ok {
            return Some(format!("Waiting for {} to answer at {}", l.name, l.url));
        }
    }
    None
}

/// Post one claimed comment and record the outcome.
pub async fn run_claimed(app: &Arc<App>, target_id: &str, token: &str) {
    let heartbeat = {
        let app = app.clone();
        let id = target_id.to_string();
        let token = token.to_string();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(HEARTBEAT_SECS)).await;
                let now = app.now();
                let _ = app.store.write(|tx| {
                    tx.execute(
                        "UPDATE comments SET claimed_at = ?2 WHERE target_id = ?1 AND claimed_by = ?3 AND state = 'posting'",
                        params![id, now, token],
                    )?;
                    Ok(())
                });
            }
        })
    };
    let result = attempt(&Claimed { app, target_id, token }).await;
    heartbeat.abort();
    if let Err(e) = result {
        tracing::error!(target_id, "recording the comment's outcome failed: {e}");
    }
}

async fn attempt(cl: &Claimed<'_>) -> Result<()> {
    let (app, target_id) = (cl.app, cl.target_id);
    let (loaded, post) = match load(app, target_id) {
        Ok(l) => l,
        Err(e) => return cl.finish("failed", &e.to_string()),
    };
    let Some(connector) = app.registry.get(&loaded.connector) else {
        return cl.finish("failed", &format!("the connector '{}' is not in this build", loaded.connector));
    };
    let (text, used) = match resolved_text(app, &loaded, &post) {
        Ok(t) => t,
        Err(why) => return cl.finish("failed", &why),
    };
    let now = app.now();
    if let Some(why) = unreachable_link(app, &used).await {
        let deadline = loaded.deadline.unwrap_or(now + LINK_WAIT_SECS);
        if now >= deadline {
            return cl.finish(
                "failed",
                &format!(
                    "{why}, which did not answer within {} minutes; retry the comment once it is up",
                    LINK_WAIT_SECS / 60
                ),
            );
        }
        return cl.later((now + LINK_CHECK_SECS).min(deadline), deadline, &why);
    }
    let timeout = connector.descriptor().processing_timeout_secs as i64;
    let mut refreshed = false;
    loop {
        let Ok(secret) = accounts::secret(app, &loaded.account_id) else {
            return cl.finish("failed", "the account is no longer connected");
        };
        let progress: Value = app
            .store
            .read(|c| {
                Ok(c.query_row("SELECT progress FROM comments WHERE target_id = ?1", [target_id], |r| {
                    r.get::<_, String>(0)
                })?)
            })
            .ok()
            .and_then(|p| serde_json::from_str(&p).ok())
            .unwrap_or(json!({}));
        let mut cx = CommentCx {
            http: app.http.clone(),
            account: accounts::view(app, &loaded.account_id)?,
            secret,
            app: accounts::app_keys(app, &loaded.connector)?,
            post_id: loaded.post_id.clone(),
            post_url: loaded.post_url.clone(),
            post_progress: loaded.post_progress.clone(),
            options: loaded.options.clone(),
            text: text.clone(),
            progress,
            sink: Arc::new(CommentSink {
                app: app.clone(),
                target: target_id.into(),
                token: cl.token.into(),
            }),
        };
        let c: Arc<dyn Connector> = connector.clone();
        // Its own task: a panic in a connector fails this comment only.
        let joined = tokio::spawn(async move { c.comment(&mut cx).await }).await;
        let result = joined.unwrap_or_else(|e| {
            Err(ConnectorError::unknown(if e.is_panic() {
                "the connector stopped with an internal error"
            } else {
                "the comment task was cancelled"
            }))
        });
        let now = app.now();
        match result {
            Ok(Outcome::Published { id, url }) => {
                return cl.write(
                    "state = 'posted', result_id = ?4, result_url = ?5, posted_at = ?3, reason = NULL, due_at = NULL,
                         processing_deadline = NULL",
                    &[&id, &url],
                );
            }
            Ok(Outcome::Processing { poll_after_secs }) => {
                let deadline = loaded.deadline.unwrap_or(now + timeout);
                if now >= deadline {
                    let name = connector.descriptor().name;
                    return cl.finish(
                        "needs_attention",
                        &format!(
                            "{name} was still processing the post after {} minutes; retry the comment later",
                            timeout / 60
                        ),
                    );
                }
                let next = (now + poll_after_secs.max(1) as i64).min(deadline);
                return cl.later(next, deadline, "Waiting for the platform to finish processing the post");
            }
            Err(e) if e.maybe_sent => return cl.finish("needs_attention", &e.to_string()),
            Err(e) => {
                // The platform answered, so the comment was not posted: a retry may send it.
                clear_sending(cl)?;
                match e.class {
                    ErrorClass::Credentials if !refreshed => {
                        refreshed = true;
                        match crate::scheduler::refresh_account(app, &loaded.account_id).await {
                            Ok(true) => continue,
                            _ => return reconnect(cl, &loaded.account_id, &e),
                        }
                    }
                    ErrorClass::Credentials => return reconnect(cl, &loaded.account_id, &e),
                    ErrorClass::Temporary if loaded.attempts < MAX_ATTEMPTS => {
                        let backoff = FIRST_BACKOFF_SECS << (loaded.attempts - 1).clamp(0, 10);
                        let wait = backoff.max(e.retry_after.unwrap_or(0) as i64);
                        return cl.write(
                            "state = 'scheduled', due_at = ?3 + ?4, reason = ?5",
                            &[&wait, &e.to_string()],
                        );
                    }
                    _ => return cl.finish("failed", &e.to_string()),
                }
            }
        }
    }
}

fn clear_sending(cl: &Claimed<'_>) -> Result<()> {
    cl.app.store.write(|tx| {
        tx.execute(
            "UPDATE comments SET progress = json_remove(progress, '$.sending') WHERE target_id = ?1 AND claimed_by = ?2",
            params![cl.target_id, cl.token],
        )?;
        Ok(())
    })
}

fn reconnect(cl: &Claimed<'_>, account: &str, e: &ConnectorError) -> Result<()> {
    accounts::mark_reconnect_required(
        cl.app,
        account,
        &format!("The platform refused the credentials: {}", e.message),
    )?;
    cl.finish("needs_attention", &format!("The account needs reconnecting: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(a: &str, c: &str) -> Peer {
        Peer { account_id: a.into(), connector: c.into(), name: format!("{a} name") }
    }

    #[test]
    fn finds_links_and_leaves_other_braces() {
        let l = links("Read {link:git_site} and {link:acc_1-x}, not {link:} or {link:a b} or {other}");
        assert_eq!(l.iter().map(|l| l.reference.as_str()).collect::<Vec<_>>(), vec!["git_site", "acc_1-x"]);
        assert_eq!(substitute("A {link:x} B", |r| format!("<{r}>")), "A <x> B");
        assert_eq!(substitute("no links", |_| unreachable!()), "no links");
    }

    #[test]
    fn resolves_account_then_unique_connector() {
        let peers = vec![
            peer("acc_x", "x"),
            peer("acc_site", "git_site"),
            peer("acc_m1", "mastodon"),
            peer("acc_m2", "mastodon"),
        ];
        assert_eq!(resolve("acc_site", "acc_x", &peers).unwrap().account_id, "acc_site");
        assert_eq!(resolve("git_site", "acc_x", &peers).unwrap().account_id, "acc_site");
        assert_eq!(resolve("acc_x", "acc_x", &peers).unwrap_err(), RefError::ToItself);
        assert_eq!(resolve("x", "acc_x", &peers).unwrap_err(), RefError::ToItself);
        assert_eq!(resolve("linkedin", "acc_x", &peers).unwrap_err(), RefError::Unknown);
        assert!(
            matches!(resolve("mastodon", "acc_x", &peers), Err(RefError::Ambiguous(ids)) if ids.len() == 2)
        );
    }

    #[test]
    fn link_problems_name_the_link_and_the_choices() {
        let peers = vec![peer("acc_x", "x"), peer("acc_site", "git_site")];
        let p = link_problems("See {link:youtube}", "acc_x", &peers);
        assert_eq!(p[0].code, "comment_link_unknown");
        assert_eq!(p[0].path.as_deref(), Some("comment.text"));
        assert!(p[0].hint.as_ref().unwrap().contains("{link:acc_site}"), "{:?}", p[0].hint);
        assert_eq!(link_problems("{link:acc_x}", "acc_x", &peers)[0].code, "comment_link_to_itself");
        assert!(link_problems("{link:git_site}", "acc_x", &peers).is_empty());
    }

    #[test]
    fn assumed_link_lengths() {
        assert_eq!(assumed_link(Counting::XWeighted).chars().count(), 23);
        assert_eq!(assumed_link(Counting::Chars).chars().count(), ASSUMED_LINK_CHARS);
        let x = substitute("Read it: {link:git_site}", |_| assumed_link(Counting::XWeighted));
        assert_eq!(crate::connectors::x::count::weighted_length(&x), 32);
    }

    fn pt(a: &str, c: &str, state: &str, url: Option<&str>) -> PostTarget {
        PostTarget {
            account_id: a.into(),
            connector: c.into(),
            name: format!("{a} name"),
            state: state.into(),
            url: url.map(String::from),
        }
    }

    #[test]
    fn decides_wait_schedule_cancel() {
        let own = pt("acc_x", "x", "published", Some("https://x.com/a/status/1"));
        let site = |st: &str, url: Option<&str>| pt("acc_site", "git_site", st, url);
        let text = "More: {link:git_site}";
        let all = |s: PostTarget| vec![own.clone_like(), s];
        match decide(text, &own, &all(site("publishing", None))) {
            Next::Wait(w) => assert_eq!(w, "Waiting for acc_site name (publishing)"),
            _ => panic!("should wait"),
        }
        match decide(text, &own, &all(site("failed", None))) {
            Next::Wait(w) => assert!(w.contains("failed; retry it"), "{w}"),
            _ => panic!("should wait"),
        }
        assert!(matches!(decide(text, &own, &all(site("published", Some("https://s/a/")))), Next::Schedule));
        assert!(matches!(decide(text, &own, &all(site("cancelled", None))), Next::Cancel(_)));
        assert!(matches!(decide(text, &own, &all(site("published", None))), Next::Fail(_)));
        let draft = pt("acc_x", "x", "scheduled", None);
        assert!(matches!(decide("plain", &draft, &[draft.clone_like()]), Next::Wait(_)));
        let cancelled = pt("acc_x", "x", "cancelled", None);
        assert!(matches!(decide("plain", &cancelled, &[cancelled.clone_like()]), Next::Cancel(_)));
    }

    impl PostTarget {
        fn clone_like(&self) -> PostTarget {
            PostTarget {
                account_id: self.account_id.clone(),
                connector: self.connector.clone(),
                name: self.name.clone(),
                state: self.state.clone(),
                url: self.url.clone(),
            }
        }
    }
}

#[cfg(test)]
#[path = "comments_tests.rs"]
mod scheduling_tests;
