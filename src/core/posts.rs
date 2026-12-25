//! Posts and targets. A post holds shared content and one target per account; a target may carry
//! its own content. Targets are validated, published and reported on independently.

use std::collections::{BTreeMap, HashSet};

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::app::App;
use crate::core::accounts;
use crate::core::groups;
use crate::core::time::to_rfc3339;
use crate::core::validation::{Candidate, MediaRef, PartInput, TargetReport, validate_with_comments};
use crate::error::{Error, Problem, Result};

/// The nine target states.
#[derive(
    Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Draft,
    Scheduled,
    Publishing,
    Processing,
    Published,
    Partial,
    Failed,
    NeedsAttention,
    Cancelled,
}

impl State {
    pub const ALL: [State; 9] = [
        State::Draft,
        State::Scheduled,
        State::Publishing,
        State::Processing,
        State::Published,
        State::Partial,
        State::Failed,
        State::NeedsAttention,
        State::Cancelled,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            State::Draft => "draft",
            State::Scheduled => "scheduled",
            State::Publishing => "publishing",
            State::Processing => "processing",
            State::Published => "published",
            State::Partial => "partial",
            State::Failed => "failed",
            State::NeedsAttention => "needs_attention",
            State::Cancelled => "cancelled",
        }
    }
    pub fn parse(s: &str) -> State {
        State::ALL.into_iter().find(|st| st.as_str() == s).unwrap_or(State::Failed)
    }
    /// Whether content, time and options may still change.
    pub fn editable(self) -> bool {
        matches!(self, State::Draft | State::Scheduled | State::Failed | State::NeedsAttention)
    }
}

// ---------------------------------------------------------------------------------------------
// Input

/// Per-account settings in a post.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TargetInput {
    /// Account id.
    pub account: String,
    /// The target's own content: one part, or several for a thread. Leave out to use the shared content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<PartInput>>,
    /// Connector options (see `list-connectors` for each connector's options).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Value>,
    /// A comment the account posts under this post once it is published (X, LinkedIn, YouTube; see
    /// `comments` in `list-connectors`). Its text may link to another account of the post.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<crate::core::comments::CommentInput>,
}

/// The content and targets of a post.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, schemars::JsonSchema)]
pub struct PostInput {
    /// Shared text, used by every target without its own content.
    #[serde(default)]
    pub text: String,
    /// Shared media ids (from `stage-media`).
    #[serde(default)]
    pub media: Vec<MediaRef>,
    /// Account ids to post to.
    #[serde(default)]
    pub accounts: Vec<String>,
    /// Groups (names or ids) whose accounts to post to, expanded now.
    #[serde(default)]
    pub groups: Vec<String>,
    /// Own content or options for some accounts. An account named here is added to the targets.
    #[serde(default)]
    pub targets: Vec<TargetInput>,
}

// ---------------------------------------------------------------------------------------------
// Output

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Attempt {
    pub n: i64,
    pub started_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Target {
    pub id: String,
    pub account_id: String,
    pub account_name: String,
    pub connector: String,
    pub state: State,
    /// Own content, absent when the target uses the shared content.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<PartInput>>,
    pub options: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_at: Option<String>,
    pub attempts: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    /// Address of the published item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_id: Option<String>,
    /// Why it failed or needs attention.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Connector progress (published thread parts, upload state).
    pub progress: Value,
    pub history: Vec<Attempt>,
    /// The comment under the post, with its own state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<crate::core::comments::CommentView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Summary {
    /// How many targets are in each state.
    pub states: BTreeMap<String, usize>,
    /// One word for the whole post: a shared state, or `mixed`.
    pub status: String,
    /// True only when every target is published.
    pub fully_published: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Post {
    pub id: String,
    pub text: String,
    pub media: Vec<MediaRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub targets: Vec<Target>,
    pub summary: Summary,
}

pub fn summarise(states: &[State]) -> Summary {
    let mut counts = BTreeMap::new();
    for s in states {
        *counts.entry(s.as_str().to_string()).or_insert(0) += 1;
    }
    let status = if counts.len() == 1 {
        counts.keys().next().cloned().unwrap_or_default()
    } else if counts.is_empty() {
        "empty".into()
    } else {
        "mixed".into()
    };
    Summary {
        fully_published: !states.is_empty() && states.iter().all(|s| *s == State::Published),
        states: counts,
        status,
    }
}

// ---------------------------------------------------------------------------------------------
// Reading

pub fn unknown_post(id: &str) -> Error {
    Error::not_found("unknown_post", format!("No post has the id '{id}'"))
        .with_hint("List posts with `sendcast list-posts`.")
}

pub fn get(app: &App, id: &str) -> Result<Post> {
    let row: Option<(String, Option<i64>, i64, i64)> = app.store.read(|c| {
        Ok(c.query_row(
            "SELECT content, scheduled_at, created_at, updated_at FROM posts WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?)
    })?;
    let (content, scheduled_at, created_at, updated_at) = row.ok_or_else(|| unknown_post(id))?;
    let shared: PartInput = serde_json::from_str(&content).unwrap_or_default();
    let targets = targets_of(app, id)?;
    let summary = summarise(&targets.iter().map(|t| t.state).collect::<Vec<_>>());
    Ok(Post {
        id: id.into(),
        text: shared.text,
        media: shared.media,
        scheduled_at: scheduled_at.map(to_rfc3339),
        created_at: to_rfc3339(created_at),
        updated_at: to_rfc3339(updated_at),
        targets,
        summary,
    })
}

fn targets_of(app: &App, post_id: &str) -> Result<Vec<Target>> {
    type Row = (
        String,
        String,
        String,
        String,
        Option<String>,
        String,
        Option<i64>,
        i64,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
    );
    let rows: Vec<Row> = app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT id, account_id, connector, state, content, options, due_at, attempts, published_at, result_url,
                    result_id, reason, progress FROM targets WHERE post_id = ?1 ORDER BY connector, id",
        )?;
        let rows = st
            .query_map([post_id], |r| {
                Ok((
                    r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?,
                    r.get(9)?, r.get(10)?, r.get(11)?, r.get(12)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })?;
    let mut out = vec![];
    for (
        id,
        account_id,
        connector,
        state,
        content,
        options,
        due_at,
        attempts,
        published_at,
        url,
        result_id,
        reason,
        progress,
    ) in rows
    {
        let account_name =
            accounts::name_of(app, &account_id)?.map(|n| n.0).unwrap_or_else(|| account_id.clone());
        let parts = content
            .and_then(|c| serde_json::from_str::<Value>(&c).ok())
            .and_then(|v| v.get("parts").cloned())
            .and_then(|p| serde_json::from_value::<Vec<PartInput>>(p).ok());
        let history = app.store.read(|c| {
            let mut st = c.prepare(
                "SELECT n, started_at, outcome, error FROM target_attempts WHERE target_id = ?1 ORDER BY n",
            )?;
            let rows = st
                .query_map([&id], |r| {
                    Ok(Attempt {
                        n: r.get(0)?,
                        started_at: to_rfc3339(r.get(1)?),
                        outcome: r.get(2)?,
                        error: r.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })?;
        let comment = crate::core::comments::view(app, &id)?;
        out.push(Target {
            comment,
            id,
            account_id,
            account_name,
            connector,
            state: State::parse(&state),
            parts,
            options: serde_json::from_str(&options).unwrap_or(json!({})),
            due_at: due_at.map(to_rfc3339),
            attempts,
            published_at: published_at.map(to_rfc3339),
            url,
            result_id,
            reason,
            progress: serde_json::from_str(&progress).unwrap_or(json!({})),
            history,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListFilter {
    /// Earliest scheduled or published time (RFC 3339).
    #[serde(default)]
    pub from: Option<String>,
    /// Latest scheduled or published time (RFC 3339).
    #[serde(default)]
    pub to: Option<String>,
    /// Only posts with a target for this account.
    #[serde(default)]
    pub account: Option<String>,
    /// Only posts with a target in this group (name or id).
    #[serde(default)]
    pub group: Option<String>,
    /// Only posts with a target in this state.
    #[serde(default)]
    pub state: Option<State>,
    /// Include drafts without a time.
    #[serde(default)]
    pub include_unscheduled: Option<bool>,
    #[serde(default)]
    pub limit: Option<u32>,
}

pub fn list(app: &App, f: &ListFilter) -> Result<Vec<Post>> {
    let mut problems = vec![];
    let from = f
        .from
        .as_deref()
        .map(|s| crate::core::time::parse_with_offset(s, "from"))
        .transpose()
        .map_err(|p| problems.push(p))
        .ok()
        .flatten();
    let to =
        f.to.as_deref()
            .map(|s| crate::core::time::parse_with_offset(s, "to"))
            .transpose()
            .map_err(|p| problems.push(p))
            .ok()
            .flatten();
    if !problems.is_empty() {
        return Err(Error::invalid(problems));
    }
    let group_accounts: Option<Vec<String>> = match &f.group {
        Some(g) => Some(
            groups::find(app, g).map_err(|e| e.at("group"))?.accounts.into_iter().map(|a| a.id).collect(),
        ),
        None => None,
    };
    let limit = f.limit.unwrap_or(500).min(2000) as i64;
    let ids: Vec<String> = app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT p.id FROM posts p
             WHERE (?1 IS NULL OR COALESCE(p.scheduled_at, (SELECT MAX(published_at) FROM targets WHERE post_id = p.id)) >= ?1)
               AND (?2 IS NULL OR COALESCE(p.scheduled_at, (SELECT MAX(published_at) FROM targets WHERE post_id = p.id)) <= ?2)
               AND (?3 = 1 OR p.scheduled_at IS NOT NULL OR EXISTS (SELECT 1 FROM targets WHERE post_id = p.id AND published_at IS NOT NULL))
               AND (?4 IS NULL OR EXISTS (SELECT 1 FROM targets t WHERE t.post_id = p.id AND t.account_id = ?4))
               AND (?5 IS NULL OR EXISTS (SELECT 1 FROM targets t WHERE t.post_id = p.id AND t.state = ?5))
             ORDER BY COALESCE(p.scheduled_at, p.created_at) DESC LIMIT ?6",
        )?;
        let rows = st
            .query_map(
                params![from, to, f.include_unscheduled.unwrap_or(true) as i64, f.account, f.state.map(State::as_str), limit],
                |r| r.get(0),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })?;
    let mut posts = vec![];
    for id in ids {
        let p = get(app, &id)?;
        if let Some(ga) = &group_accounts
            && !p.targets.iter().any(|t| ga.contains(&t.account_id))
        {
            continue;
        }
        posts.push(p);
    }
    Ok(posts)
}

// ---------------------------------------------------------------------------------------------
// Writing

/// How a post is saved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// Kept as a draft, with an optional planned time; may be invalid.
    Draft(Option<i64>),
    /// Scheduled for a time; must be valid.
    Schedule(i64),
    /// Published at once; must be valid.
    Now,
}

/// The result of saving: the post and, for drafts, the problems still to fix.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Saved {
    pub post: Post,
    pub problems: Vec<Problem>,
    pub targets: Vec<TargetReport>,
}

/// Turn the input's accounts, groups and target entries into one list of candidates.
pub fn resolve_candidates(app: &App, input: &PostInput) -> Result<Vec<Candidate>> {
    let mut problems = vec![];
    let mut order: Vec<String> = vec![];
    let mut seen_explicit = HashSet::new();
    for (i, a) in input.accounts.iter().enumerate() {
        if !seen_explicit.insert(a.clone()) {
            problems.push(
                Problem::new("duplicate_account", format!("The account '{a}' is listed twice"))
                    .at(format!("accounts[{i}]"))
                    .hint("A post has one target per account; list each account once."),
            );
            continue;
        }
        if accounts::get(app, a).is_err() {
            problems.push(
                Problem::new("unknown_account", format!("No connected account has the id '{a}'"))
                    .at(format!("accounts[{i}]"))
                    .hint("List accounts with `sendcast list-accounts`."),
            );
            continue;
        }
        order.push(a.clone());
    }
    for (i, g) in input.groups.iter().enumerate() {
        match groups::expand(app, g, &format!("groups[{i}]")) {
            Ok(ids) => {
                for id in ids {
                    if !order.contains(&id) {
                        order.push(id);
                    }
                }
            }
            Err(e) => problems.extend(e.errors.into_iter().map(|mut p| {
                p.path.get_or_insert(format!("groups[{i}]"));
                p
            })),
        }
    }
    let mut seen_targets = HashSet::new();
    for (i, t) in input.targets.iter().enumerate() {
        if !seen_targets.insert(t.account.clone()) {
            problems.push(
                Problem::new(
                    "duplicate_account",
                    format!("The account '{}' has two target entries", t.account),
                )
                .at(format!("targets[{i}].account")),
            );
            continue;
        }
        if accounts::get(app, &t.account).is_err() {
            problems.push(
                Problem::new("unknown_account", format!("No connected account has the id '{}'", t.account))
                    .at(format!("targets[{i}].account"))
                    .hint("List accounts with `sendcast list-accounts`."),
            );
            continue;
        }
        if !order.contains(&t.account) {
            order.push(t.account.clone());
        }
    }
    if order.is_empty() && problems.is_empty() {
        problems.push(
            Problem::new("no_targets", "The post has no accounts to publish to")
                .at("accounts")
                .hint("Give `accounts` or `groups`; list them with `sendcast list-accounts` and `sendcast list-groups`."),
        );
    }
    if !problems.is_empty() {
        return Err(Error::invalid(problems));
    }
    Ok(order
        .into_iter()
        .map(|account_id| {
            let t = input.targets.iter().find(|t| t.account == account_id);
            Candidate {
                account_id,
                target_id: None,
                own: t.and_then(|t| t.parts.clone()),
                options: t.and_then(|t| t.options.clone()).unwrap_or(json!({})),
            }
        })
        .collect())
}

/// Each account's comment text, by account id.
pub fn comments_of(input: &PostInput) -> BTreeMap<String, String> {
    input
        .targets
        .iter()
        .filter_map(|t| t.comment.as_ref().map(|c| (t.account.clone(), c.text.clone())))
        .collect()
}

pub fn shared_of(input: &PostInput) -> PartInput {
    PartInput { text: input.text.clone(), media: input.media.clone() }
}

/// Validate without saving anything.
pub async fn validate(app: &App, input: &PostInput, at: Option<i64>) -> Result<Vec<TargetReport>> {
    let candidates = resolve_candidates(app, input)?;
    Ok(validate_with_comments(app, &shared_of(input), &candidates, &candidates, &comments_of(input), at)
        .await)
}

struct Existing {
    id: String,
    account_id: String,
    state: State,
    content: Option<String>,
    options: String,
    comment: Option<String>,
    comment_state: Option<String>,
    attempts: i64,
    progress: String,
}

fn existing_targets(app: &App, post_id: &str) -> Result<Vec<Existing>> {
    app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT t.id, t.account_id, t.state, t.content, t.options, c.text, c.state, t.attempts, t.progress FROM targets t
                       LEFT JOIN comments c ON c.target_id = t.id WHERE t.post_id = ?1",
        )?;
        let rows = st
            .query_map([post_id], |r| {
                Ok(Existing {
                    id: r.get(0)?,
                    account_id: r.get(1)?,
                    state: State::parse(&r.get::<_, String>(2)?),
                    content: r.get(3)?,
                    options: r.get(4)?,
                    comment: r.get(5)?,
                    comment_state: r.get(6)?,
                    attempts: r.get(7)?,
                    progress: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

fn locked_error(app: &App, t: &Existing) -> Error {
    let name = accounts::name_of(app, &t.account_id).ok().flatten().map(|n| n.0).unwrap_or_default();
    Error::conflict(
        Problem::new(
            "target_not_editable",
            format!("The target {} ({name}) is {} and cannot be changed", t.id, t.state.as_str()),
        )
        .at(format!("targets[{}]", t.account_id))
        .hint("Wait until it finishes; published targets cannot be edited."),
    )
}

/// A checked save, ready to be written. Checking may wait for platforms, so what it was based on is
/// kept and compared again by [`commit`].
pub struct Prepared {
    post_id: String,
    shared_json: String,
    publish_at: Option<i64>,
    state: State,
    due_at: Option<i64>,
    existing: Vec<Existing>,
    candidates: Vec<Candidate>,
    editable: Vec<Candidate>,
    comments: BTreeMap<String, String>,
    media_ids: HashSet<String>,
    /// Targets waiting for a retry whose content changed: they start over with the new content.
    restart: HashSet<String>,
    problems: Vec<Problem>,
    reports: Vec<TargetReport>,
    /// The revision the change was made from; when given, any other change since is a conflict.
    if_revision: Option<String>,
}

impl Prepared {
    pub fn reports(&self) -> &[TargetReport] {
        &self.reports
    }
    /// Refuse to write when the post is no longer at this revision.
    pub fn only_at(mut self, revision: &str) -> Prepared {
        self.if_revision = Some(revision.to_string());
        self
    }
}

/// Create or update a post. Drafts may be invalid; scheduling and publishing require every
/// target to be valid and report all problems at once.
pub async fn save(app: &App, post_id: Option<&str>, input: &PostInput, mode: Mode) -> Result<Saved> {
    let prepared = prepare(app, post_id, input, mode).await?;
    commit(app, std::slice::from_ref(&prepared))?;
    Ok(Saved { post: get(app, &prepared.post_id)?, problems: prepared.problems, targets: prepared.reports })
}

/// Check a save completely without writing anything.
pub async fn prepare(app: &App, post_id: Option<&str>, input: &PostInput, mode: Mode) -> Result<Prepared> {
    let mut candidates = resolve_candidates(app, input)?;
    let shared = shared_of(input);
    let comments = comments_of(input);
    let now = app.now();
    let publish_at = match mode {
        Mode::Draft(at) => at,
        Mode::Schedule(at) => Some(at),
        Mode::Now => Some(now),
    };

    let existing = match post_id {
        Some(id) => {
            get(app, id)?;
            existing_targets(app, id)?
        }
        None => vec![],
    };
    // Reuse target ids of existing targets, so connectors can find their own work.
    for c in &mut candidates {
        if let Some(e) = existing.iter().find(|e| e.account_id == c.account_id) {
            c.target_id = Some(e.id.clone());
        }
    }

    // Edits must not touch targets that are publishing or done.
    let old_shared: Option<String> = match post_id {
        Some(id) => app.store.read(|c| {
            Ok(c.query_row("SELECT content FROM posts WHERE id = ?1", [id], |r| r.get(0)).optional()?)
        })?,
        None => None,
    };
    let shared_json = serde_json::to_string(&shared)?;
    let shared_changed = old_shared.as_deref().is_some_and(|o| o != shared_json);
    for e in existing.iter().filter(|e| !e.state.editable()) {
        let Some(c) = candidates.iter().find(|c| c.account_id == e.account_id) else { continue };
        let own_json = c.own.as_ref().map(|p| json!({ "parts": p }).to_string());
        let changed = own_json != e.content
            || serde_json::from_str::<Value>(&e.options).unwrap_or(json!({})) != c.options
            || (e.content.is_none()
                && shared_changed
                && matches!(e.state, State::Publishing | State::Processing));
        if changed || matches!(mode, Mode::Now) && matches!(e.state, State::Publishing | State::Processing) {
            return Err(locked_error(app, e));
        }
        // A comment follows its own state: it can change until it is being posted.
        let posted = matches!(e.comment_state.as_deref(), Some("posted" | "posting"));
        if posted && comments.get(&c.account_id) != e.comment.as_ref() {
            let name = accounts::name_of(app, &e.account_id).ok().flatten().map(|n| n.0).unwrap_or_default();
            return Err(Error::conflict(
                Problem::new(
                    "comment_not_editable",
                    format!(
                        "The comment of {name} is {} and cannot be changed",
                        e.comment_state.as_deref().unwrap_or("")
                    ),
                )
                .at(format!("targets[{}].comment", e.account_id))
                .hint("A posted comment stays as it is on the platform; edit or delete it there."),
            ));
        }
    }
    // Comments of targets that cannot change any more, still to be posted: checked on their own.
    let locked_comments: Vec<Candidate> = candidates
        .iter()
        .filter(|c| {
            existing.iter().find(|e| e.account_id == c.account_id).is_some_and(|e| {
                !e.state.editable() && !matches!(e.comment_state.as_deref(), Some("posted" | "posting"))
            }) && comments.contains_key(&c.account_id)
        })
        .cloned()
        .collect();

    let editable: Vec<Candidate> = candidates
        .iter()
        .filter(|c| existing.iter().find(|e| e.account_id == c.account_id).is_none_or(|e| e.state.editable()))
        .cloned()
        .collect();
    // Links in comments may name any target of the post, editable or not.
    let mut reports =
        validate_with_comments(app, &shared, &editable, &candidates, &comments, publish_at).await;
    for mut r in
        validate_with_comments(app, &shared, &locked_comments, &candidates, &comments, publish_at).await
    {
        let prefix = format!("targets[{}].comment", r.account_id);
        let mine = |p: &Problem| p.path.as_deref().is_some_and(|x| x.starts_with(&prefix));
        r.problems.retain(mine);
        r.warnings.retain(mine);
        r.counts.clear();
        reports.push(r);
    }
    let problems: Vec<Problem> = reports.iter().flat_map(|r| r.problems.clone()).collect();
    if !matches!(mode, Mode::Draft(_)) && !problems.is_empty() {
        return Err(Error::invalid(problems));
    }
    if let Mode::Schedule(at) = mode
        && at < now - 60
    {
        return Err(Error::invalid(vec![
            Problem::new("time_in_past", format!("{} has already passed", to_rfc3339(at)))
                .at("at")
                .hint("Choose a later time, or use `publish-now`."),
        ]));
    }

    let restart = restarts(app, &existing, &editable, &reports, shared_changed)?;
    let (state, due_at) = match mode {
        Mode::Draft(_) => (State::Draft, None),
        Mode::Schedule(at) => (State::Scheduled, Some(at)),
        Mode::Now => (State::Scheduled, Some(now)),
    };
    let post_id = post_id.map(String::from).unwrap_or_else(|| crate::new_id("post"));
    let media_ids: HashSet<String> = shared
        .media
        .iter()
        .map(|m| m.id.clone())
        .chain(
            editable
                .iter()
                .flat_map(|c| c.own.iter().flatten().flat_map(|p| p.media.iter().map(|m| m.id.clone()))),
        )
        .collect();

    Ok(Prepared {
        post_id,
        shared_json,
        publish_at,
        state,
        due_at,
        existing,
        candidates,
        editable,
        comments,
        media_ids,
        restart,
        problems,
        reports,
        if_revision: None,
    })
}

/// The targets that already tried to publish, wait for a retry and now get other content. Their
/// saved progress belongs to the old content (an upload session, a finished upload), so publishing
/// would go on with that. They start over, unless something may already be on the platform.
fn restarts(
    app: &App,
    existing: &[Existing],
    editable: &[Candidate],
    reports: &[TargetReport],
    shared_changed: bool,
) -> Result<HashSet<String>> {
    let mut out = HashSet::new();
    for e in existing.iter().filter(|e| e.state == State::Scheduled) {
        let progress = serde_json::from_str::<Value>(&e.progress).unwrap_or(json!({}));
        if progress.as_object().is_none_or(|o| o.is_empty()) {
            continue;
        }
        let Some(c) = editable.iter().find(|c| c.account_id == e.account_id) else { continue };
        let report = reports.iter().find(|r| r.account_id == e.account_id);
        let options = report.map(|r| &r.options).unwrap_or(&c.options);
        let own = c.own.as_ref().map(|p| json!({ "parts": p }).to_string());
        let same = own == e.content
            && !(own.is_none() && shared_changed)
            && serde_json::from_str::<Value>(&e.options).unwrap_or(json!({})) == *options;
        if same {
            continue;
        }
        let connector = report.and_then(|r| app.registry.get(&r.connector));
        if !connector.is_some_and(|c| c.nothing_sent(&progress)) {
            return Err(Error::conflict(
                Problem::new(
                    "already_sending",
                    format!("The target {} has sent something to the platform and waits for a retry, so its content cannot change", e.id),
                )
                .at(format!("targets[{}]", e.account_id))
                .hint("Wait for the retry, or cancel it with `sendcast cancel-target`, check the platform, and make a new post. Its time can still change."),
            ));
        }
        out.insert(e.id.clone());
    }
    Ok(out)
}

/// Write checked saves in one transaction: all of them, or none when any post moved on meanwhile.
pub fn commit(app: &App, all: &[Prepared]) -> Result<()> {
    let now = app.now();
    app.store.write(|tx| {
        for p in all {
            check_unmoved(tx, p)?;
            write_one(tx, p, now)?;
        }
        Ok(())
    })?;
    app.poke();
    Ok(())
}

/// The scheduler may have started a target while the save was being checked. Writing then would put
/// it back to `scheduled` and publish it twice, so nothing is written.
fn check_unmoved(tx: &rusqlite::Transaction, p: &Prepared) -> Result<()> {
    for e in &p.existing {
        let now: Option<(String, Option<String>, i64)> = tx
            .query_row(
                "SELECT t.state, c.state, t.attempts FROM targets t LEFT JOIN comments c ON c.target_id = t.id WHERE t.id = ?1",
                [&e.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        // `attempts` tells a target that tried and went back to waiting from one that never started.
        let started = |s: &Option<String>| matches!(s.as_deref(), Some("posted" | "posting"));
        let same = now.as_ref().is_some_and(|(s, c, n)| {
            State::parse(s) == e.state && started(c) == started(&e.comment_state) && *n == e.attempts
        });
        if !same {
            return Err(Error::conflict(
                Problem::new(
                    "post_moved_on",
                    format!(
                        "The post {} changed while it was being checked: target {} was {} and is now {}. Nothing was saved",
                        p.post_id,
                        e.id,
                        e.state.as_str(),
                        now.map(|n| n.0).unwrap_or_else(|| "gone".into())
                    ),
                )
                .at(format!("targets[{}]", e.account_id))
                .hint("Look at it with `sendcast get-post` before trying again; it may be publishing."),
            ));
        }
    }
    if let Some(want) = &p.if_revision
        && revision(tx, &p.post_id)?.as_deref() != Some(want)
    {
        return Err(stale(&p.post_id));
    }
    Ok(())
}

/// The error for a change based on an older version of a post.
pub fn stale(post_id: &str) -> Error {
    Error::conflict(
        Problem::new(
            "stale_revision",
            format!("The post {post_id} was changed by someone else since you read it. Nothing was saved"),
        )
        .at("if_revision")
        .hint("Read it again with `sendcast list-queue` or `sendcast get-post`, then repeat the change if it still applies."),
    )
}

/// A short fingerprint of everything a person or agent can change in a post, and of its targets'
/// states. It is the same exactly when nothing changed. `None` for an unknown post.
pub fn revision(c: &rusqlite::Connection, post_id: &str) -> Result<Option<String>> {
    let post: Option<(String, Option<i64>)> = c
        .query_row("SELECT content, scheduled_at FROM posts WHERE id = ?1", [post_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    let Some(post) = post else { return Ok(None) };
    type Row = (String, String, Option<String>, String, Option<String>);
    let mut st = c.prepare_cached(
        "SELECT t.id, t.state, t.content, t.options, c.text FROM targets t
         LEFT JOIN comments c ON c.target_id = t.id WHERE t.post_id = ?1 ORDER BY t.id",
    )?;
    let targets: Vec<Row> = st
        .query_map([post_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut hash = crate::core::auth::sha256_hex(&serde_json::to_string(&(post, targets))?);
    hash.truncate(12);
    Ok(Some(hash))
}

fn write_one(tx: &rusqlite::Transaction, p: &Prepared, now: i64) -> Result<()> {
    let Prepared { post_id, existing, candidates, editable, comments, reports, state, due_at, .. } = p;
    tx.execute(
        "INSERT INTO posts (id, content, scheduled_at, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)
         ON CONFLICT(id) DO UPDATE SET content = excluded.content, scheduled_at = excluded.scheduled_at,
             updated_at = excluded.updated_at",
        params![post_id, p.shared_json, p.publish_at, now],
    )?;
    // Editable targets no longer listed are removed (they never published anything).
    for e in existing.iter().filter(|e| e.state.editable()) {
        if !candidates.iter().any(|c| c.account_id == e.account_id) {
            tx.execute("DELETE FROM targets WHERE id = ?1", [&e.id])?;
        }
    }
    for c in editable {
        let report = reports.iter().find(|r| r.account_id == c.account_id);
        let options = report.map(|r| r.options.clone()).unwrap_or_else(|| c.options.clone());
        let connector = report.map(|r| r.connector.clone()).unwrap_or_default();
        let content = c.own.as_ref().map(|p| json!({ "parts": p }).to_string());
        let tid = c.target_id.clone().unwrap_or_else(|| crate::new_id("tgt"));
        match &c.target_id {
            Some(tid) => {
                tx.execute(
                    "UPDATE targets SET state = ?2, content = ?3, options = ?4, due_at = ?5, reason = NULL,
                         attempts = CASE WHEN state IN ('failed', 'needs_attention') THEN 0 ELSE attempts END,
                         progress = CASE WHEN ?7 OR state IN ('failed', 'needs_attention') THEN '{}' ELSE progress END,
                         updated_at = ?6 WHERE id = ?1",
                    params![tid, state.as_str(), content, options.to_string(), due_at, now, p.restart.contains(tid)],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO targets (id, post_id, account_id, connector, state, content, options, due_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        tid,
                        post_id,
                        c.account_id,
                        connector,
                        state.as_str(),
                        content,
                        options.to_string(),
                        due_at,
                        now
                    ],
                )?;
            }
        }
        crate::core::comments::store(tx, &tid, comments.get(&c.account_id).map(String::as_str), now)?;
    }
    // A comment added, changed or removed on a target that is already published or publishing.
    for e in existing.iter().filter(|e| !e.state.editable()) {
        let Some(c) = candidates.iter().find(|c| c.account_id == e.account_id) else { continue };
        let text = comments.get(&c.account_id);
        if text != e.comment.as_ref() {
            crate::core::comments::store(tx, &e.id, text.map(String::as_str), now)?;
        }
    }
    tx.execute("DELETE FROM post_media WHERE post_id = ?1", [post_id])?;
    for m in &p.media_ids {
        tx.execute(
            "INSERT OR IGNORE INTO post_media (post_id, media_id) SELECT ?1, id FROM media WHERE id = ?2",
            [post_id, m],
        )?;
    }
    Ok(())
}

/// Change the time of a post. Targets not yet started use the new time.
pub fn reschedule(app: &App, post_id: &str, at: i64) -> Result<Post> {
    let post = get(app, post_id)?;
    let now = app.now();
    if at < now - 60 {
        return Err(Error::invalid(vec![
            Problem::new("time_in_past", format!("{} has already passed", to_rfc3339(at))).at("at"),
        ]));
    }
    if post.targets.iter().all(|t| !t.state.editable()) {
        return Err(Error::conflict(
            Problem::new("nothing_to_reschedule", "Every target of this post has started or finished")
                .at("post_id"),
        ));
    }
    let was = post.scheduled_at.as_deref().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
    let dates = was.map(|t| (local_date(app, t.timestamp()), local_date(app, at)));
    app.store.write(|tx| {
        tx.execute(
            "UPDATE posts SET scheduled_at = ?2, updated_at = ?3 WHERE id = ?1",
            params![post_id, at, now],
        )?;
        tx.execute(
            "UPDATE targets SET due_at = ?2, updated_at = ?3 WHERE post_id = ?1 AND state = 'scheduled'",
            params![post_id, at, now],
        )?;
        // An article dated by its publishing day keeps following it.
        if let Some((old, new)) = &dates {
            tx.execute(
                "UPDATE targets SET options = json_set(options, '$.date', ?3) WHERE post_id = ?1
                 AND connector = 'git_site' AND state IN ('draft', 'scheduled') AND json_extract(options, '$.date') = ?2",
                params![post_id, old, new],
            )?;
        }
        Ok(())
    })?;
    app.poke();
    get(app, post_id)
}

/// The day of `ts` in the instance's time zone, as a site article's `date` option has it.
pub fn local_date(app: &App, ts: i64) -> String {
    let local = ts + app.utc_offset_at(ts) as i64;
    chrono::DateTime::from_timestamp(local, 0).unwrap_or_default().format("%Y-%m-%d").to_string()
}

/// Cancel every target of a post that has not started. Started or finished targets are untouched.
pub fn cancel(app: &App, post_id: &str) -> Result<Post> {
    get(app, post_id)?;
    let now = app.now();
    app.store.write(|tx| {
        tx.execute(
            "UPDATE targets SET state = 'cancelled', due_at = NULL, updated_at = ?2
             WHERE post_id = ?1 AND state IN ('draft', 'scheduled', 'failed', 'needs_attention')",
            params![post_id, now],
        )?;
        Ok(())
    })?;
    app.poke();
    get(app, post_id)
}

fn target_row(app: &App, target_id: &str) -> Result<(String, State)> {
    let row: Option<(String, String)> = app.store.read(|c| {
        Ok(c.query_row("SELECT post_id, state FROM targets WHERE id = ?1", [target_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?)
    })?;
    let (post, state) = row.ok_or_else(|| {
        Error::not_found("unknown_target", format!("No target has the id '{target_id}'"))
            .with_hint("Get a post with `sendcast get-post` to see its target ids.")
    })?;
    Ok((post, State::parse(&state)))
}

pub fn cancel_target(app: &App, target_id: &str) -> Result<Post> {
    let (post_id, state) = target_row(app, target_id)?;
    if !state.editable() {
        return Err(Error::conflict(
            Problem::new(
                "target_not_editable",
                format!("The target {target_id} is {} and cannot be cancelled", state.as_str()),
            )
            .at("target_id"),
        ));
    }
    let now = app.now();
    app.store.write(|tx| {
        tx.execute(
            "UPDATE targets SET state = 'cancelled', due_at = NULL, updated_at = ?2 WHERE id = ?1",
            params![target_id, now],
        )?;
        Ok(())
    })?;
    // Comments that link to it are cancelled by the scheduler.
    app.poke();
    get(app, &post_id)
}

/// Publish a failed, partial or needs-attention target again, with a fresh set of attempts.
/// A partial thread continues from its first unpublished part; anything else starts over.
pub fn retry_target(app: &App, target_id: &str) -> Result<Post> {
    let (post_id, state) = target_row(app, target_id)?;
    if !matches!(state, State::Failed | State::NeedsAttention | State::Partial) {
        return Err(Error::conflict(
            Problem::new("not_retryable", format!("The target {target_id} is {}; only failed, partial or needs-attention targets can be retried", state.as_str()))
                .at("target_id"),
        ));
    }
    let now = app.now();
    app.store.write(|tx| {
        tx.execute(
            "UPDATE targets SET state = 'scheduled', due_at = ?2, attempts = 0, reason = NULL, claimed_by = NULL,
                 processing_deadline = NULL,
                 progress = CASE WHEN state = 'partial' THEN progress ELSE '{}' END, updated_at = ?2
             WHERE id = ?1",
            params![target_id, now],
        )?;
        Ok(())
    })?;
    app.poke();
    get(app, &post_id)
}

/// Take a failed, partial or needs-attention target off the attention list, for example once it
/// was fixed on the platform by hand. Its state and history stay as they are; if its state changes
/// later (a retry, or a new failure) it can show again.
pub fn dismiss_target(app: &App, target_id: &str) -> Result<Post> {
    let (post_id, state) = target_row(app, target_id)?;
    if !matches!(state, State::Failed | State::NeedsAttention | State::Partial) {
        return Err(Error::conflict(
            Problem::new(
                "not_dismissable",
                format!(
                    "The target {target_id} is {}; only failed, partial or needs-attention targets can be dismissed",
                    state.as_str()
                ),
            )
            .at("target_id"),
        ));
    }
    let now = app.now();
    app.store.write(|tx| {
        tx.execute("UPDATE targets SET dismissed_at = ?2 WHERE id = ?1", params![target_id, now])?;
        Ok(())
    })?;
    get(app, &post_id)
}

/// Problems with posts and accounts, for the first screen.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Attention {
    pub targets: Vec<AttentionTarget>,
    pub accounts: Vec<accounts::Account>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AttentionTarget {
    pub post_id: String,
    pub target_id: String,
    pub account_name: String,
    pub connector: String,
    pub state: State,
    pub reason: Option<String>,
    pub text: String,
}

pub fn attention(app: &App) -> Result<Attention> {
    type Row = (String, String, String, String, String, Option<String>, String, Option<String>);
    let rows: Vec<Row> = app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT t.post_id, t.id, t.account_id, t.connector, t.state, t.reason, p.content, t.content FROM targets t
             JOIN posts p ON p.id = t.post_id
             WHERE t.state IN ('failed', 'needs_attention', 'partial') AND t.dismissed_at IS NULL
             ORDER BY t.updated_at DESC LIMIT 200",
        )?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })?;
    let mut targets = vec![];
    for (post_id, target_id, account_id, connector, state, reason, shared, own) in rows {
        let text = own
            .and_then(|o| serde_json::from_str::<Value>(&o).ok())
            .and_then(|v| v["parts"][0]["text"].as_str().map(String::from))
            .or_else(|| serde_json::from_str::<PartInput>(&shared).ok().map(|p| p.text))
            .unwrap_or_default();
        targets.push(AttentionTarget {
            post_id,
            target_id,
            account_name: accounts::name_of(app, &account_id)?.map(|n| n.0).unwrap_or(account_id),
            connector,
            state: State::parse(&state),
            reason,
            text: text.chars().take(140).collect(),
        });
    }
    let accounts = accounts::list(app)?.into_iter().filter(|a| a.state != accounts::Health::Ok).collect();
    Ok(Attention { targets, accounts })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{connect_fake, test_app};

    fn input(text: &str, accounts: &[&String]) -> PostInput {
        PostInput {
            text: text.into(),
            accounts: accounts.iter().map(|a| a.to_string()).collect(),
            ..Default::default()
        }
    }

    fn text_of(post: &Post, t: &Target) -> String {
        t.parts.as_ref().map(|p| p[0].text.clone()).unwrap_or_else(|| post.text.clone())
    }

    #[tokio::test]
    async fn three_accounts_three_targets_with_shared_text() {
        let (app, _d) = test_app().await;
        let (a, b, c) =
            (connect_fake(&app, "a").await, connect_fake(&app, "b").await, connect_fake(&app, "c").await);
        let at = app.now() + 3600;
        let s = save(&app, None, &input("Hello", &[&a, &b, &c]), Mode::Schedule(at)).await.unwrap();
        assert_eq!(s.post.targets.len(), 3);
        assert!(s.post.targets.iter().all(|t| t.state == State::Scheduled && text_of(&s.post, t) == "Hello"));
    }

    #[tokio::test]
    async fn same_account_twice_is_rejected() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        let e = save(&app, None, &input("Hi", &[&a, &a]), Mode::Draft(None)).await.unwrap_err();
        assert_eq!(e.errors[0].code, "duplicate_account");
        assert!(e.errors[0].message.contains(&a));
    }

    #[tokio::test]
    async fn override_and_removing_it() {
        let (app, _d) = test_app().await;
        let (a, b) = (connect_fake(&app, "a").await, connect_fake(&app, "b").await);
        let mut inp = input("A", &[&a, &b]);
        inp.targets.push(TargetInput {
            account: b.clone(),
            parts: Some(vec![PartInput { text: "B".into(), media: vec![] }]),
            options: None,
            comment: None,
        });
        let s = save(&app, None, &inp, Mode::Schedule(app.now() + 60)).await.unwrap();
        let ta = s.post.targets.iter().find(|t| t.account_id == a).unwrap();
        let tb = s.post.targets.iter().find(|t| t.account_id == b).unwrap();
        assert_eq!((text_of(&s.post, ta), text_of(&s.post, tb)), ("A".into(), "B".into()));

        inp.targets.clear();
        let s2 = save(&app, Some(&s.post.id), &inp, Mode::Schedule(app.now() + 60)).await.unwrap();
        let tb2 = s2.post.targets.iter().find(|t| t.account_id == b).unwrap();
        assert_eq!(tb2.id, tb.id, "the target keeps its id");
        assert_eq!(text_of(&s2.post, tb2), "A");
    }

    #[tokio::test]
    async fn mixed_outcome_summary() {
        let s = summarise(&[State::Published, State::Failed]);
        assert_eq!(s.status, "mixed");
        assert!(!s.fully_published);
        assert_eq!(s.states.get("published"), Some(&1));
        assert_eq!(s.states.get("failed"), Some(&1));
        assert!(summarise(&[State::Published, State::Published]).fully_published);
    }

    #[tokio::test]
    async fn invalid_draft_is_saved_but_cannot_be_scheduled() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        let long = "x".repeat(300);
        let s = save(&app, None, &input(&long, &[&a]), Mode::Draft(None)).await.unwrap();
        assert_eq!(s.post.targets[0].state, State::Draft);
        assert_eq!(s.problems[0].code, "text_too_long");
        let e = save(&app, Some(&s.post.id), &input(&long, &[&a]), Mode::Schedule(app.now() + 60))
            .await
            .unwrap_err();
        assert_eq!(e.errors[0].code, "text_too_long");
        assert!(e.errors[0].path.as_ref().unwrap().starts_with(&format!("targets[{a}]")));
        assert_eq!(get(&app, &s.post.id).unwrap().targets[0].state, State::Draft);
    }

    #[tokio::test]
    async fn reschedule_moves_unstarted_targets() {
        let (app, _d) = test_app().await;
        let (a, b) = (connect_fake(&app, "a").await, connect_fake(&app, "b").await);
        let s = save(&app, None, &input("Hi", &[&a, &b]), Mode::Schedule(app.now() + 60)).await.unwrap();
        let started = &s.post.targets[0].id;
        app.store
            .write(|tx| Ok(tx.execute("UPDATE targets SET state = 'publishing' WHERE id = ?1", [started])?))
            .unwrap();
        let later = app.now() + 7200;
        let p = reschedule(&app, &s.post.id, later).unwrap();
        let other = p.targets.iter().find(|t| &t.id != started).unwrap();
        assert_eq!(other.due_at.as_deref(), Some(to_rfc3339(later).as_str()));
        let st = p.targets.iter().find(|t| &t.id == started).unwrap();
        assert_ne!(st.due_at.as_deref(), Some(to_rfc3339(later).as_str()));
    }

    #[tokio::test]
    async fn edit_while_publishing_names_the_target_and_state() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        let s = save(&app, None, &input("Hi", &[&a]), Mode::Schedule(app.now() + 60)).await.unwrap();
        let tid = s.post.targets[0].id.clone();
        app.store
            .write(|tx| Ok(tx.execute("UPDATE targets SET state = 'publishing' WHERE id = ?1", [&tid])?))
            .unwrap();
        let e = save(&app, Some(&s.post.id), &input("Changed", &[&a]), Mode::Schedule(app.now() + 60))
            .await
            .unwrap_err();
        assert_eq!(e.kind, crate::error::ErrorKind::Conflict);
        assert!(
            e.errors[0].message.contains(&tid) && e.errors[0].message.contains("publishing"),
            "{}",
            e.errors[0].message
        );
    }

    #[tokio::test]
    async fn cancel_stops_unstarted_targets() {
        let (app, _d) = test_app().await;
        let (a, b) = (connect_fake(&app, "a").await, connect_fake(&app, "b").await);
        let s = save(&app, None, &input("Hi", &[&a, &b]), Mode::Schedule(app.now() + 60)).await.unwrap();
        let done = &s.post.targets[0].id;
        app.store
            .write(|tx| Ok(tx.execute("UPDATE targets SET state = 'published' WHERE id = ?1", [done])?))
            .unwrap();
        let p = cancel(&app, &s.post.id).unwrap();
        for t in &p.targets {
            let want = if &t.id == done { State::Published } else { State::Cancelled };
            assert_eq!(t.state, want);
        }
    }

    #[tokio::test]
    async fn time_without_offset_is_rejected() {
        let e = crate::core::time::parse_with_offset("2027-01-10T08:00:00", "at").unwrap_err();
        assert_eq!(e.code, "time_without_offset");
    }
}
