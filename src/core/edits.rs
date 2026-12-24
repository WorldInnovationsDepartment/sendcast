//! Changing part of posts that are not out yet: the time, one file, one account's title. Saving a
//! post replaces all of it, so a caller had to send everything back to change one thing. An edit
//! names only what changes, many posts can be edited together, and they are saved all or none.

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::app::App;
use crate::core::comments::CommentInput;
use crate::core::posts::{self, Mode, Post, PostInput, Prepared, State, TargetInput};
use crate::core::queue::{at_of, live_targets, local_time, short, title_of};
use crate::core::time::parse_with_offset;
use crate::core::validation::{MediaRef, PartInput};
use crate::error::{Error, Problem, Result};

/// Most posts in one call.
pub const MAX_EDITS: usize = 200;
/// Posts checked at the same time; a check may ask the platform for a playlist or a board.
const CHECKS_AT_ONCE: usize = 4;

#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditPosts {
    /// One entry per post. Everything an entry leaves out stays as it is.
    pub edits: Vec<Edit>,
    /// Check and show what would change, without saving.
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub post_id: String,
    /// The `revision` you read (`list-queue`). The edit is refused if the post changed since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_revision: Option<String>,
    /// New time, with a UTC offset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Move the time by this many minutes; negative for earlier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift_minutes: Option<i64>,
    /// New shared text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Replace files wherever the post uses them, shared or for one account.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub swap_media: Vec<Swap>,
    /// New list of shared files, in place of the current one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<Vec<MediaRef>>,
    /// Changes for single accounts of the post.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<TargetEdit>,
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Swap {
    /// The media id the post has now.
    pub from: String,
    /// The media id to use instead (from `stage-media`).
    pub to: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TargetEdit {
    /// Account id; the post must already go to it.
    pub account: String,
    /// New text for this account only. Its files stay. For a thread, give `parts`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// New content for this account only, in place of its text and files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<PartInput>>,
    /// Options to change, such as `{"title": "New title"}`. The others stay; null removes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Map<String, Value>>,
    /// New comment under the post; empty to remove it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Edited {
    /// False for a dry run.
    pub saved: bool,
    pub posts: Vec<EditedPost>,
    /// Notes that did not stop the edit, each once with the posts it is about.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<SharedWarning>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct EditedPost {
    pub post_id: String,
    pub title: String,
    /// What changed; empty when the post already was that way.
    pub changes: Vec<Change>,
    /// The post's revision now.
    pub revision: String,
}

#[derive(Debug, Serialize, PartialEq, schemars::JsonSchema)]
pub struct Change {
    /// `at`, `text`, `media`, or a field of one account such as `targets[acc_1].options.title`.
    pub field: String,
    /// Long text is cut to 160 characters.
    pub before: Value,
    pub after: Value,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct SharedWarning {
    pub code: String,
    pub message: String,
    pub posts: Vec<String>,
}

/// The input that would save the post exactly as it is.
pub fn input_of(app: &App, p: &Post) -> PostInput {
    let targets: Vec<TargetInput> = live_targets(p)
        .filter(|t| crate::core::accounts::get(app, &t.account_id).is_ok())
        .map(|t| TargetInput {
            account: t.account_id.clone(),
            parts: t.parts.clone(),
            options: Some(t.options.clone()),
            comment: t.comment.as_ref().map(|c| CommentInput { text: c.text.clone() }),
        })
        .collect();
    PostInput {
        text: p.text.clone(),
        media: p.media.clone(),
        accounts: targets.iter().map(|t| t.account.clone()).collect(),
        groups: vec![],
        targets,
    }
}

/// Whether the post is a draft or scheduled, from its targets that have not finished.
fn kind(p: &Post) -> std::result::Result<State, Problem> {
    let open: Vec<State> = live_targets(p).map(|t| t.state).filter(|s| *s != State::Published).collect();
    if let Some(s) = open.iter().find(|s| !matches!(s, State::Draft | State::Scheduled)) {
        return Err(Problem::new("post_not_editable", format!("The post {} has a target that is {}", p.id, s.as_str()))
            .hint("Wait for a publishing target to finish. For a failed one, change it with `sendcast schedule-post --post-id` and a new time."));
    }
    match open.first() {
        None => {
            Err(Problem::new("post_not_editable", format!("The post {} has nothing left to publish", p.id))
                .hint("Published and cancelled posts cannot be edited."))
        }
        Some(s) if open.iter().all(|x| x == s) => Ok(*s),
        Some(_) => Err(Problem::new(
            "post_not_editable",
            format!("The post {} is part draft, part scheduled", p.id),
        )
        .hint("Save it whole with `sendcast schedule-post --post-id` or `sendcast save-draft --post-id`.")),
    }
}

struct Planned {
    /// Notes for the person, such as an account the change does not reach.
    notes: Vec<Problem>,
    input: PostInput,
    at: Option<i64>,
    mode: Mode,
}

/// Apply an edit to a post's input. Problem paths are relative to the edit.
fn plan(app: &App, p: &Post, e: &Edit) -> std::result::Result<Planned, Vec<Problem>> {
    let mut problems = vec![];
    let state = kind(p).map_err(|x| vec![x.at("post_id")])?;
    let mut input = input_of(app, p);
    let mut notes = vec![];
    // Accounts still to publish: a published one no longer takes anything from the shared content.
    let open = |t: &TargetInput| {
        live_targets(p)
            .any(|x| x.account_id == t.account && matches!(x.state, State::Draft | State::Scheduled))
    };
    let own_content = |input: &PostInput| -> (usize, usize) {
        let open: Vec<&TargetInput> = input.targets.iter().filter(|t| open(t)).collect();
        (open.iter().filter(|t| t.parts.is_some()).count(), open.len())
    };
    let was = p.scheduled_at.as_ref().and_then(|_| at_of(p));

    let mut at = p.scheduled_at.as_ref().and_then(|_| at_of(p));
    match (&e.at, e.shift_minutes) {
        (Some(_), Some(_)) => problems
            .push(Problem::new("bad_input", "Give `at` or `shift_minutes`, not both").at("shift_minutes")),
        (Some(s), None) => match parse_with_offset(s, "at") {
            Ok(t) => at = Some(t),
            Err(x) => problems.push(x),
        },
        (None, Some(m)) => match at.and_then(|t| m.checked_mul(60).and_then(|s| t.checked_add(s))) {
            Some(t) => at = Some(t),
            None => problems.push(
                Problem::new("no_time_to_shift", "This draft has no time to move")
                    .at("shift_minutes")
                    .hint("Give `at`."),
            ),
        },
        (None, None) => {}
    }

    if let Some(t) = &e.text {
        let (own, all) = own_content(&input);
        if own > 0 && own < all {
            notes.push(Problem::new(
                "own_text_kept",
                "Some accounts have their own text; the new shared text does not reach them",
            ));
        }
        if own == all {
            problems.push(
                Problem::new(
                    "text_unused",
                    "Every account still to publish has its own text, so the shared text is not published",
                )
                .at("text")
                .hint("Change `targets[].text` for the account instead."),
            );
        }
        input.text = t.clone();
    }
    if let Some(m) = &e.media {
        let (own, all) = own_content(&input);
        if own > 0 && own < all {
            notes.push(Problem::new(
                "own_media_kept",
                "Some accounts have their own files; the new shared files do not reach them",
            ));
        }
        if own == all {
            problems.push(
                Problem::new(
                    "media_unused",
                    "Every account still to publish has its own files, so the shared files are not published",
                )
                .at("media")
                .hint("Use `swap_media`, or `targets[].parts` for the account."),
            );
        }
        input.media = m.clone();
    }

    for (i, x) in e.targets.iter().enumerate() {
        let path = format!("targets[{i}]");
        let Some(t) = input.targets.iter_mut().find(|t| t.account == x.account) else {
            problems.push(
                Problem::new(
                    "account_not_in_post",
                    format!("The post does not go to the account '{}'", x.account),
                )
                .at(format!("{path}.account"))
                .hint("An edit changes the accounts a post has. See them with `sendcast get-post`."),
            );
            continue;
        };
        if x.text.is_some() && x.parts.is_some() {
            problems.push(
                Problem::new("bad_input", "Give `text` or `parts`, not both").at(format!("{path}.text")),
            );
        } else if let Some(parts) = &x.parts {
            t.parts = Some(parts.clone());
        } else if let Some(text) = &x.text {
            let shared = || vec![PartInput { text: String::new(), media: input.media.clone() }];
            let mut parts = t.parts.clone().unwrap_or_else(shared);
            if parts.is_empty() {
                parts = shared();
            }
            if parts.len() > 1 {
                problems.push(
                    Problem::new(
                        "is_a_thread",
                        format!("This account's post is a thread of {} parts", parts.len()),
                    )
                    .at(format!("{path}.text"))
                    .hint("Give all its `parts`."),
                );
            } else {
                parts[0].text = text.clone();
                t.parts = Some(parts);
            }
        }
        if let Some(changes) = &x.options {
            let mut options = t.options.as_ref().and_then(Value::as_object).cloned().unwrap_or_default();
            for (k, v) in changes {
                if v.is_null() {
                    options.remove(k);
                } else {
                    options.insert(k.clone(), v.clone());
                }
            }
            t.options = Some(Value::Object(options));
        }
        if let Some(c) = &x.comment {
            t.comment = (!c.trim().is_empty()).then(|| CommentInput { text: c.clone() });
        }
    }

    // A site article dated by its publishing day keeps following it, unless the edit sets a date.
    if let (Some(old), Some(new)) = (was, at)
        && old != new
    {
        for t in &mut input.targets {
            let site = live_targets(p).any(|x| x.account_id == t.account && x.connector == "git_site");
            let set = e.targets.iter().any(|x| {
                x.account == t.account && x.options.as_ref().is_some_and(|o| o.contains_key("date"))
            });
            if let Some(date) = t.options.as_mut().and_then(|o| o.get_mut("date"))
                && site
                && !set
                && *date == json!(posts::local_date(app, old))
            {
                *date = json!(posts::local_date(app, new));
            }
        }
    }

    // Swaps come last, so they also reach files given in this edit. They are read from the files
    // the post had before any swap: a→b together with b→a exchanges two files.
    if !e.swap_media.is_empty() {
        let mut hit = vec![false; e.swap_media.len()];
        let own =
            input.targets.iter_mut().flat_map(|t| t.parts.iter_mut().flatten()).flat_map(|p| &mut p.media);
        for m in input.media.iter_mut().chain(own) {
            if let Some(i) = e.swap_media.iter().position(|s| s.from == m.id) {
                hit[i] = true;
                // The new file brings its own alternative text.
                *m = MediaRef { id: e.swap_media[i].to.clone(), alt: None };
            }
        }
        for (i, _) in hit.iter().enumerate().filter(|(_, h)| !**h) {
            problems.push(
                Problem::new(
                    "media_not_in_post",
                    format!("The post does not use the file '{}'", e.swap_media[i].from),
                )
                .at(format!("swap_media[{i}].from"))
                .hint("See the post's files with `sendcast list-queue`."),
            );
        }
    }

    if !problems.is_empty() {
        return Err(problems);
    }
    let mode = match (state, at) {
        (State::Scheduled, Some(t)) => Mode::Schedule(t),
        _ => Mode::Draft(at),
    };
    Ok(Planned { notes, input, at, mode })
}

fn shown_text(s: &str) -> Value {
    json!(short(s, 160))
}

fn shown_media(app: &App, media: &[MediaRef]) -> Value {
    let name = |m: &MediaRef| match app.media.get(&app.store, &m.id) {
        Ok(r) => match m.alt.as_ref().or(r.alt.as_ref()) {
            Some(alt) => format!("{} ({}), alt: {}", m.id, r.name, short(alt, 80)),
            None => format!("{} ({})", m.id, r.name),
        },
        Err(_) => m.id.clone(),
    };
    json!(media.iter().map(name).collect::<Vec<_>>())
}

fn diff(app: &App, before: &PostInput, was: Option<i64>, after: &Planned) -> Vec<Change> {
    let mut out = vec![];
    let mut add = |field: String, before: Value, after: Value| out.push(Change { field, before, after });
    let time = |t: Option<i64>| t.map(|t| json!(local_time(app, t))).unwrap_or(Value::Null);
    if was != after.at {
        add("at".into(), time(was), time(after.at));
    }
    if before.text != after.input.text {
        add("text".into(), shown_text(&before.text), shown_text(&after.input.text));
    }
    if before.media != after.input.media {
        add("media".into(), shown_media(app, &before.media), shown_media(app, &after.input.media));
    }
    for (b, a) in before.targets.iter().zip(&after.input.targets) {
        let at = |f: &str| format!("targets[{}].{f}", a.account);
        if b.parts != a.parts {
            // An account that used the shared content starts from it.
            let shared = vec![posts::shared_of(before)];
            let (b, a) = (b.parts.as_ref().unwrap_or(&shared), a.parts.as_ref().unwrap_or(&shared));
            for i in 0..b.len().max(a.len()) {
                let field = |f: &str| {
                    at(&if a.len().max(b.len()) == 1 { f.into() } else { format!("parts[{i}].{f}") })
                };
                let text = |p: &[PartInput]| p.get(i).map(|x| shown_text(&x.text)).unwrap_or(Value::Null);
                let media =
                    |p: &[PartInput]| p.get(i).map(|x| shown_media(app, &x.media)).unwrap_or(json!([]));
                if b.get(i).map(|x| &x.text) != a.get(i).map(|x| &x.text) {
                    add(field("text"), text(b), text(a));
                }
                if b.get(i).map(|x| &x.media) != a.get(i).map(|x| &x.media) {
                    add(field("media"), media(b), media(a));
                }
            }
        }
        let empty = Map::new();
        let map = |t: &TargetInput| t.options.as_ref().and_then(Value::as_object).unwrap_or(&empty).clone();
        let (bo, ao) = (map(b), map(a));
        let mut keys: Vec<&String> = bo.keys().chain(ao.keys()).collect();
        keys.sort();
        keys.dedup();
        for k in keys {
            let (x, y) = (bo.get(k).cloned().unwrap_or_default(), ao.get(k).cloned().unwrap_or_default());
            if x != y {
                add(at(&format!("options.{k}")), x, y);
            }
        }
        let comment =
            |t: &TargetInput| t.comment.as_ref().map(|c| shown_text(&c.text)).unwrap_or(Value::Null);
        if b.comment != a.comment {
            add(at("comment"), comment(b), comment(a));
        }
    }
    out
}

struct Checked {
    prepared: Option<Prepared>,
    notes: Vec<Problem>,
    post: EditedPost,
}

async fn check(app: &App, i: usize, e: &Edit) -> std::result::Result<Checked, Error> {
    let place = |mut err: Error| {
        for p in &mut err.errors {
            p.path = Some(match p.path.take() {
                Some(x) => format!("edits[{i}].{x}"),
                None => format!("edits[{i}]"),
            });
            p.message = format!("{} (post {})", p.message, e.post_id);
        }
        err
    };
    // The revision is read before the post: a change in between is then caught when saving.
    let revision = app
        .store
        .read(|c| posts::revision(c, &e.post_id))
        .map_err(place)?
        .ok_or_else(|| place(posts::unknown_post(&e.post_id).at("post_id")))?;
    if e.if_revision.as_ref().is_some_and(|r| *r != revision) {
        return Err(place(posts::stale(&e.post_id)));
    }
    let post = posts::get(app, &e.post_id).map_err(place)?;
    let before = input_of(app, &post);
    let was = post.scheduled_at.as_ref().and_then(|_| at_of(&post));
    let planned = plan(app, &post, e).map_err(|p| place(Error::invalid(p)))?;
    let changes = diff(app, &before, was, &planned);
    let title = title_of(&post);
    // Nothing to change: leave the post alone, even if it would not pass a check today.
    let prepared = if changes.is_empty() {
        None
    } else {
        let p = posts::prepare(app, Some(&e.post_id), &planned.input, planned.mode).await.map_err(place)?;
        Some(p.only_at(&revision))
    };
    Ok(Checked {
        prepared,
        notes: planned.notes,
        post: EditedPost { post_id: post.id, title, changes, revision },
    })
}

pub async fn edit(app: &App, cmd: &EditPosts) -> Result<Edited> {
    if cmd.edits.is_empty() || cmd.edits.len() > MAX_EDITS {
        return Err(Error::invalid(vec![
            Problem::new("bad_input", format!("Give 1 to {MAX_EDITS} edits; this has {}", cmd.edits.len()))
                .at("edits"),
        ]));
    }
    let mut seen = std::collections::HashSet::new();
    let twice: Vec<Problem> = cmd
        .edits
        .iter()
        .enumerate()
        .filter(|(_, e)| !seen.insert(&e.post_id))
        .map(|(i, e)| {
            Problem::new("duplicate_post", format!("The post '{}' is edited twice", e.post_id))
                .at(format!("edits[{i}].post_id"))
                .hint("Put all changes of one post in one entry.")
        })
        .collect();
    if !twice.is_empty() {
        return Err(Error::invalid(twice));
    }

    let checks: Vec<futures_util::future::BoxFuture<_>> =
        cmd.edits.iter().enumerate().map(|(i, e)| Box::pin(check(app, i, e)) as _).collect();
    let results: Vec<std::result::Result<Checked, Error>> =
        futures_util::stream::iter(checks).buffered(CHECKS_AT_ONCE).collect().await;

    // Every problem of every post together; one is enough to save nothing.
    let mut failed: Option<Error> = None;
    let (mut done, mut prepared) = (vec![], vec![]);
    let mut warnings: Vec<SharedWarning> = vec![];
    for r in results {
        match r {
            Err(e) => match &mut failed {
                Some(f) => f.errors.extend(e.errors),
                None => failed = Some(e),
            },
            Ok(c) => {
                for w in c.prepared.iter().flat_map(|p| p.reports()).flat_map(|r| &r.warnings).chain(&c.notes)
                {
                    match warnings.iter_mut().find(|x| x.code == w.code && x.message == w.message) {
                        Some(x) if x.posts.contains(&c.post.post_id) => {}
                        Some(x) => x.posts.push(c.post.post_id.clone()),
                        None => warnings.push(SharedWarning {
                            code: w.code.clone(),
                            message: w.message.clone(),
                            posts: vec![c.post.post_id.clone()],
                        }),
                    }
                }
                prepared.extend(c.prepared);
                done.push(c.post);
            }
        }
    }
    if let Some(e) = failed {
        return Err(e);
    }
    if !cmd.dry_run && !prepared.is_empty() {
        posts::commit(app, &prepared)?;
        for p in &mut done {
            p.revision = app.store.read(|c| posts::revision(c, &p.post_id))?.unwrap_or_default();
        }
    }
    Ok(Edited { saved: !cmd.dry_run, posts: done, warnings })
}

#[cfg(test)]
#[path = "edits_tests.rs"]
mod tests;
