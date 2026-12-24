//! A look ahead at the queue: what would stop a scheduled post from going out, and what looks like
//! a mistake. Finding it days before leaves time to fix it; "Needs attention" only shows it after.

use std::collections::BTreeMap;

use chrono::{NaiveDate, TimeZone};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::core::accounts::{self, Health};
use crate::core::edits::input_of;
use crate::core::posts::{self, ListFilter, Post, State};
use crate::core::queue::{at_of, live_targets, local_time, media_ids, option_str, short, title_of};
use crate::core::time::{to_local_display, to_rfc3339};
use crate::core::validation::{PartInput, TargetReport};
use crate::error::{Error, Problem, Result};
use crate::media::MediaKind;

pub const MAX_DAYS: u32 = 60;
const DAY: i64 = 86_400;
/// How far back a published post still counts as the same content.
const REPEAT_DAYS: i64 = 90;

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckQueue {
    /// How many days ahead to look, up to 60.
    #[serde(default = "default_days")]
    pub days: u32,
    /// Only posts for this account id.
    #[serde(default)]
    pub account: Option<String>,
    /// Only posts for this group (name or id).
    #[serde(default)]
    pub group: Option<String>,
    /// Two posts of one account closer than this are reported.
    #[serde(default = "default_gap")]
    pub min_gap_minutes: u32,
    /// Also validate every post as scheduling does, which may ask platforms about boards and playlists.
    #[serde(default = "yes")]
    pub validate: bool,
}

fn default_days() -> u32 {
    7
}
fn default_gap() -> u32 {
    30
}
fn yes() -> bool {
    true
}

impl Default for CheckQueue {
    fn default() -> Self {
        CheckQueue {
            days: default_days(),
            account: None,
            group: None,
            min_gap_minutes: default_gap(),
            validate: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// The post will not go out as it is.
    Problem,
    /// It will go out, but may not be what you meant.
    Warning,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct Finding {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// The posts it is about, soonest first; at most 10 are named.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub posts: Vec<PostRef>,
    /// How many more posts it is about.
    #[serde(skip_serializing_if = "is_zero")]
    pub more_posts: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, schemars::JsonSchema)]
pub struct PostRef {
    pub post_id: String,
    pub at: String,
    pub title: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct AccountPlan {
    pub account_id: String,
    pub name: String,
    pub connector: String,
    /// Posts scheduled in the period.
    pub posts: usize,
    /// Days of the period with no post for this account, in the instance's time zone.
    pub empty_days: Vec<String>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Checkup {
    /// True when nothing would stop a post. There may still be warnings.
    pub ok: bool,
    pub from: String,
    pub to: String,
    /// Scheduled posts looked at.
    pub posts: usize,
    /// Problems first, then warnings.
    pub findings: Vec<Finding>,
    /// The accounts that have posts in the period, with their empty days.
    pub accounts: Vec<AccountPlan>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Posts named per finding, so the answer stays short enough for an agent to read.
const NAMED_POSTS: usize = 10;

/// Findings, joined when the same thing is true of several posts.
#[derive(Default)]
struct Findings(Vec<Finding>);

impl Findings {
    fn add(&mut self, severity: Severity, p: Problem, account: Option<&str>, post: Option<PostRef>) {
        let same = self
            .0
            .iter_mut()
            .find(|f| f.code == p.code && f.message == p.message && f.account_id.as_deref() == account);
        match (same, post) {
            (Some(f), Some(post)) if !f.posts.contains(&post) => f.posts.push(post),
            (Some(_), _) => {}
            (None, post) => self.0.push(Finding {
                severity,
                code: p.code,
                message: p.message,
                hint: p.hint,
                account_id: account.map(String::from),
                posts: post.into_iter().collect(),
                more_posts: 0,
            }),
        }
    }
}

fn scheduled(app: &App, days: u32, account: Option<&str>, group: Option<&str>) -> Result<Vec<Post>> {
    let now = app.now();
    let mut list = posts::list(
        app,
        &ListFilter {
            // No lower bound: a late post that waits for a retry still has to go out.
            from: None,
            to: Some(to_rfc3339(now + days as i64 * DAY)),
            account: account.map(String::from),
            group: group.map(String::from),
            state: Some(State::Scheduled),
            include_unscheduled: Some(false),
            limit: Some(2000),
        },
    )?;
    list.reverse();
    Ok(list)
}

fn post_ref(app: &App, p: &Post) -> PostRef {
    PostRef { post_id: p.id.clone(), at: local_time(app, at_of(p).unwrap_or_default()), title: title_of(p) }
}

/// The checks that need only the database, so a page can show them without waiting for a platform.
/// Without `min_gap_minutes`, likely mistakes are not looked for.
fn local(app: &App, queue: &[Post], min_gap_minutes: Option<u32>, out: &mut Findings) -> Result<()> {
    let accounts: BTreeMap<String, accounts::Account> =
        accounts::list(app)?.into_iter().map(|a| (a.id.clone(), a)).collect();
    // Each account's scheduled posts, soonest first.
    let mut by_account: BTreeMap<&str, Vec<&Post>> = BTreeMap::new();
    for p in queue {
        for t in p.targets.iter().filter(|t| t.state == State::Scheduled) {
            by_account.entry(&t.account_id).or_default().push(p);
        }
        for id in media_ids(p) {
            if let Ok(m) = app.media.get(&app.store, &id)
                && m.deleted
            {
                out.add(
                    Severity::Problem,
                    Problem::new("media_deleted", format!("The file {} was cleaned up", m.name))
                        .hint("Stage it again and put it in with `sendcast edit-posts`."),
                    None,
                    Some(post_ref(app, p)),
                );
            }
        }
    }

    let videos = video_names(app)?;
    for (id, list) in &by_account {
        let Some(a) = accounts.get(*id) else { continue };
        let platform = crate::web::platform_name(app, &a.connector);
        let who = format!("{} on {platform}", a.name);
        let ends = a
            .expires_at
            .as_deref()
            .filter(|_| !a.renews_itself)
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|t| t.timestamp());
        for p in list {
            let at = at_of(p).unwrap_or_default();
            if a.state == Health::ReconnectRequired {
                out.add(
                    Severity::Problem,
                    Problem::new(
                        "reconnect_required",
                        format!("{who} is signed out, so its posts will fail"),
                    )
                    .hint("Reconnect it on the accounts screen."),
                    Some(id),
                    Some(post_ref(app, p)),
                );
            } else if let Some(end) = ends.filter(|e| *e <= at) {
                out.add(
                    Severity::Problem,
                    Problem::new(
                        "login_ends_first",
                        format!(
                            "The login of {who} ends {}, before these posts go out",
                            to_local_display(end, app.time_zone())
                        ),
                    )
                    .hint("Reconnect it on the accounts screen before then."),
                    Some(id),
                    Some(post_ref(app, p)),
                );
            }
            if a.connector == "youtube" && lacks_thumbnail(app, p, id) {
                out.add(
                    Severity::Warning,
                    Problem::new(
                        "no_thumbnail",
                        format!("{who}: these videos have no thumbnail of their own"),
                    )
                    .hint("Attach an image next to the video; YouTube picks a frame otherwise."),
                    Some(id),
                    Some(post_ref(app, p)),
                );
            }
        }
        let Some(min_gap_minutes) = min_gap_minutes else { continue };
        for pair in list.windows(2) {
            let (x, y) = (at_of(pair[0]).unwrap_or_default(), at_of(pair[1]).unwrap_or_default());
            if y - x < min_gap_minutes as i64 * 60 {
                let p = Problem::new(
                    "posts_close_together",
                    format!("{who} has posts less than {min_gap_minutes} min apart"),
                )
                .hint("Move one with `sendcast edit-posts` or `sendcast reschedule-post`.");
                out.add(Severity::Warning, p.clone(), Some(id), Some(post_ref(app, pair[0])));
                out.add(Severity::Warning, p, Some(id), Some(post_ref(app, pair[1])));
            }
        }
        repeats(app, &videos, id, &who, list, out)?;
    }

    let (used, limit) = (app.media.used(&app.store)?, app.config.storage_limit);
    if limit > 0 && used >= limit / 10 * 9 {
        out.add(
            Severity::Warning,
            Problem::new(
                "storage_almost_full",
                format!(
                    "Media storage is {}% full; new files are refused when it is full",
                    used * 100 / limit
                ),
            )
            .hint("Raise SENDCAST_STORAGE_LIMIT_MB, or free space on the disk."),
            None,
            None,
        );
    }
    Ok(())
}

fn target_media(p: &Post, account: &str) -> Vec<String> {
    let Some(t) = live_targets(p).find(|t| t.account_id == account) else { return vec![] };
    match &t.parts {
        Some(parts) => parts.iter().flat_map(|x| &x.media).map(|m| m.id.clone()).collect(),
        None => p.media.iter().map(|m| m.id.clone()).collect(),
    }
}

fn kinds(app: &App, ids: &[String]) -> Vec<(String, MediaKind, String)> {
    ids.iter().filter_map(|id| app.media.get(&app.store, id).ok()).map(|m| (m.id, m.kind, m.name)).collect()
}

fn lacks_thumbnail(app: &App, p: &Post, account: &str) -> bool {
    let media = kinds(app, &target_media(p, account));
    media.iter().any(|m| m.1 == MediaKind::Video) && !media.iter().any(|m| m.1 == MediaKind::Image)
}

/// What of a post would look like a repeat: its videos, else its title or text.
struct Content {
    post: PostRef,
    keys: Vec<(&'static str, String, String)>,
}

/// Names of every stored video, by id.
fn video_names(app: &App) -> Result<BTreeMap<String, String>> {
    app.store.read(|c| {
        let mut st = c.prepare("SELECT id, name FROM media WHERE kind = 'video'")?;
        Ok(st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
    })
}

fn content(
    videos: &BTreeMap<String, String>,
    post: PostRef,
    parts: &[PartInput],
    options: &serde_json::Value,
) -> Content {
    let mut keys = vec![];
    for m in parts.iter().flat_map(|p| &p.media) {
        if let Some(name) = videos.get(&m.id) {
            keys.push(("same_video", m.id.clone(), format!("the video {name}")));
        }
    }
    let text = parts.first().map(|p| p.text.trim()).unwrap_or_default();
    // Videos often share a description, so their title is compared instead.
    match option_str(options, "title") {
        Some(t) => keys.push(("same_text", t.to_lowercase(), format!("the title \"{}\"", short(t, 60)))),
        None if keys.is_empty() && !text.is_empty() => {
            let line = short(text.lines().next().unwrap_or_default(), 60);
            keys.push(("same_text", text.to_lowercase(), format!("the text \"{line}\"")))
        }
        None => {}
    }
    Content { post, keys }
}

/// What the account published lately. One narrow query: this runs on the first screen, and a long
/// history must not slow it down.
fn published(app: &App, videos: &BTreeMap<String, String>, account: &str) -> Result<Vec<Content>> {
    type Row = (String, i64, String, Option<String>, String);
    let rows: Vec<Row> = app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT p.id, t.published_at, p.content, t.content, t.options FROM targets t JOIN posts p ON p.id = t.post_id
             WHERE t.account_id = ?1 AND t.state = 'published' AND t.published_at >= ?2 ORDER BY t.published_at",
        )?;
        Ok(st
            .query_map(rusqlite::params![account, app.now() - REPEAT_DAYS * DAY], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?)
    })?;
    Ok(rows
        .into_iter()
        .map(|(post_id, at, shared, own, options)| {
            let own = own.and_then(|o| serde_json::from_str::<serde_json::Value>(&o).ok());
            let parts: Vec<PartInput> = match own {
                Some(v) => serde_json::from_value(v["parts"].clone()).unwrap_or_default(),
                None => vec![serde_json::from_str(&shared).unwrap_or_default()],
            };
            let options = serde_json::from_str(&options).unwrap_or_default();
            let text = parts.first().map(|p| p.text.trim()).unwrap_or_default();
            let title = option_str(&options, "title").unwrap_or(text).lines().next().unwrap_or_default();
            let post = PostRef { post_id, at: local_time(app, at), title: short(title, 100) };
            content(videos, post, &parts, &options)
        })
        .collect())
}

/// The same video, title or text twice on one account: usually a swap that hit the wrong post.
fn repeats(
    app: &App,
    videos: &BTreeMap<String, String>,
    account: &str,
    who: &str,
    list: &[&Post],
    out: &mut Findings,
) -> Result<()> {
    let queued = list.iter().filter_map(|p| {
        let t = live_targets(p).find(|t| t.account_id == account)?;
        let shared = || vec![PartInput { text: p.text.clone(), media: p.media.clone() }];
        let parts = t.parts.clone().unwrap_or_else(shared);
        Some((false, content(videos, post_ref(app, p), &parts, &t.options)))
    });
    let mut seen: BTreeMap<(&str, String), (bool, PostRef)> = BTreeMap::new();
    for (done, c) in published(app, videos, account)?.into_iter().map(|c| (true, c)).chain(queued) {
        for (code, key, what) in c.keys {
            match seen.get(&(code, key.clone())) {
                Some((first_done, first)) if !done && first.post_id != c.post.post_id => {
                    let when = if *first_done { "was already published" } else { "is scheduled twice" };
                    let problem = Problem::new(code, format!("{who}: {what} {when}")).hint(
                        "Change one of them with `sendcast edit-posts`, or cancel it, unless you meant to repeat it.",
                    );
                    out.add(Severity::Warning, problem.clone(), Some(account), Some(first.clone()));
                    out.add(Severity::Warning, problem, Some(account), Some(c.post.clone()));
                }
                Some(_) => {}
                None => {
                    seen.insert((code, key), (done, c.post.clone()));
                }
            }
        }
    }
    Ok(())
}

/// Only what will stop a post from going out, for alerts: cheap enough to run after every publish.
pub fn failing(app: &App, days: u32) -> Result<Vec<Finding>> {
    let mut out = Findings::default();
    local(app, &scheduled(app, days, None, None)?, None, &mut out)?;
    out.0.retain(|f| f.severity == Severity::Problem);
    Ok(out.0)
}

/// What the first screen shows: no platform is asked anything.
pub fn quick(app: &App, days: u32) -> Result<Vec<Finding>> {
    let mut out = Findings::default();
    local(app, &scheduled(app, days, None, None)?, Some(default_gap()), &mut out)?;
    out.0.sort_by_key(|f| f.severity);
    Ok(out.0)
}

pub async fn check(app: &App, i: &CheckQueue) -> Result<Checkup> {
    if i.days == 0 || i.days > MAX_DAYS {
        return Err(Error::invalid(vec![
            Problem::new("bad_input", format!("Look 1 to {MAX_DAYS} days ahead")).at("days"),
        ]));
    }
    if let Some(a) = &i.account {
        accounts::get(app, a).map_err(|e| e.at("account"))?;
    }
    let queue = scheduled(app, i.days, i.account.as_deref(), i.group.as_deref())?;
    let mut out = Findings::default();
    local(app, &queue, Some(i.min_gap_minutes), &mut out)?;

    if i.validate {
        let checks: Vec<futures_util::future::BoxFuture<_>> = queue
            .iter()
            .map(|p| {
                Box::pin(async move { (p, posts::validate(app, &input_of(app, p), at_of(p)).await) }) as _
            })
            .collect();
        let results: Vec<(&Post, Result<Vec<TargetReport>>)> =
            futures_util::stream::iter(checks).buffered(4).collect().await;
        for (p, r) in results {
            let open = |id: &str| p.targets.iter().any(|t| t.account_id == id && t.state == State::Scheduled);
            match r {
                Ok(reports) => {
                    for r in reports.iter().filter(|r| open(&r.account_id)) {
                        let place = |severity, x: &Problem, out: &mut Findings| {
                            // Reported above, once per file.
                            if x.code != "media_deleted" {
                                out.add(severity, x.clone(), Some(&r.account_id), Some(post_ref(app, p)));
                            }
                        };
                        r.problems.iter().for_each(|x| place(Severity::Problem, x, &mut out));
                        r.warnings.iter().for_each(|x| place(Severity::Warning, x, &mut out));
                    }
                }
                Err(e) => {
                    for x in e.errors {
                        out.add(Severity::Problem, x, None, Some(post_ref(app, p)));
                    }
                }
            }
        }
    }
    out.0.sort_by_key(|f| f.severity);
    for f in &mut out.0 {
        f.more_posts = f.posts.len().saturating_sub(NAMED_POSTS);
        f.posts.truncate(NAMED_POSTS);
    }

    let now = app.now();
    let to = now + i.days as i64 * DAY;
    Ok(Checkup {
        ok: !out.0.iter().any(|f| f.severity == Severity::Problem),
        from: local_time(app, now),
        to: local_time(app, to),
        posts: queue.len(),
        findings: out.0,
        accounts: plans(app, &queue, i, now, to)?,
    })
}

fn plans(app: &App, queue: &[Post], i: &CheckQueue, now: i64, to: i64) -> Result<Vec<AccountPlan>> {
    let tz = app.time_zone();
    let day = |ts: i64| -> Option<NaiveDate> { Some(tz.timestamp_opt(ts, 0).single()?.date_naive()) };
    let (Some(first), Some(last)) = (day(now), day(to)) else { return Ok(vec![]) };
    let members = match &i.group {
        Some(g) => {
            Some(crate::core::groups::find(app, g)?.accounts.into_iter().map(|a| a.id).collect::<Vec<_>>())
        }
        None => None,
    };
    let mut days: BTreeMap<String, (AccountPlan, Vec<NaiveDate>)> = BTreeMap::new();
    for p in queue {
        for t in p.targets.iter().filter(|t| t.state == State::Scheduled) {
            if i.account.as_ref().is_some_and(|a| *a != t.account_id)
                || members.as_ref().is_some_and(|m| !m.contains(&t.account_id))
            {
                continue;
            }
            let e = days.entry(t.account_id.clone()).or_insert_with(|| {
                let plan = AccountPlan {
                    account_id: t.account_id.clone(),
                    name: t.account_name.clone(),
                    connector: t.connector.clone(),
                    posts: 0,
                    empty_days: vec![],
                };
                (plan, vec![])
            });
            e.0.posts += 1;
            e.1.extend(at_of(p).and_then(day));
        }
    }
    Ok(days
        .into_values()
        .map(|(mut plan, taken)| {
            // The last day is only partly in the period, so it is not called empty.
            plan.empty_days = first
                .iter_days()
                .take_while(|d| *d < last)
                .filter(|d| !taken.contains(d))
                .map(|d| d.format("%Y-%m-%d").to_string())
                .collect();
            plan
        })
        .collect())
}

#[cfg(test)]
#[path = "checkup_tests.rs"]
mod tests;
