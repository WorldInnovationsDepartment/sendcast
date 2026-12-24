//! The queue in short rows. `list-posts` returns whole posts, which is more than an agent can read
//! once a queue holds a hundred of them; this returns what is needed to find a post and change it.

use chrono::TimeZone;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::app::App;
use crate::core::posts::{self, ListFilter, Post, State};
use crate::error::Result;

pub const MAX_LIMIT: usize = 200;

#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QueueFilter {
    /// Earliest time, with a UTC offset. Without it, late posts that still wait are listed too.
    #[serde(default)]
    pub from: Option<String>,
    /// Latest time, with a UTC offset.
    #[serde(default)]
    pub to: Option<String>,
    /// Only posts for this account id.
    #[serde(default)]
    pub account: Option<String>,
    /// Only posts for this group (name or id).
    #[serde(default)]
    pub group: Option<String>,
    /// Only posts with a target in this state. Default: posts that still have something to publish.
    #[serde(default)]
    pub state: Option<State>,
    /// Only posts whose title, text or file names contain this, ignoring case.
    #[serde(default)]
    pub search: Option<String>,
    /// Also list drafts without a time, after the others.
    #[serde(default)]
    pub undated: bool,
    /// Most rows to return, up to 200.
    #[serde(default = "default_limit")]
    pub limit: usize,
    /// Rows to skip: the `next_offset` of the previous answer.
    #[serde(default)]
    pub offset: usize,
}

fn default_limit() -> usize {
    50
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Queue {
    /// How many posts match, on every page together.
    pub total: usize,
    /// Give this as `offset` for the next page; absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<usize>,
    pub posts: Vec<Row>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct Row {
    pub post_id: String,
    /// In the instance's time zone. Absent for a draft without a time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// When it is tried again, for a post that is late because an attempt failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_try: Option<String>,
    pub status: String,
    /// The title option when there is one, else the first line of the text.
    pub title: String,
    pub accounts: Vec<RowAccount>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<RowMedia>,
    /// Give it as `if_revision` to `edit-posts` to refuse the edit if the post changed meanwhile.
    pub revision: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct RowAccount {
    pub id: String,
    pub name: String,
    pub connector: String,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct RowMedia {
    pub id: String,
    pub name: String,
}

pub fn short(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n { format!("{t}…") } else { t }
}

/// The targets that a post still has: a cancelled one is no longer part of it.
pub fn live_targets(p: &Post) -> impl Iterator<Item = &posts::Target> {
    p.targets.iter().filter(|t| t.state != State::Cancelled)
}

/// What a person would call the post.
pub fn title_of(p: &Post) -> String {
    let option = live_targets(p).find_map(|t| t.options["title"].as_str().filter(|s| !s.trim().is_empty()));
    let own = || live_targets(p).filter_map(|t| t.parts.as_ref()?.first()).map(|x| x.text.as_str());
    let text = option
        .or_else(|| Some(p.text.as_str()).filter(|s| !s.trim().is_empty()))
        .or_else(|| own().find(|s| !s.trim().is_empty()))
        .unwrap_or("(no text)");
    short(text.trim().lines().next().unwrap_or_default(), 100)
}

/// Every media id the post publishes, once each, in order.
pub fn media_ids(p: &Post) -> Vec<String> {
    // Shared content counts only while some account uses it.
    let shared = live_targets(p).any(|t| t.parts.is_none()) || live_targets(p).next().is_none();
    let mut ids: Vec<String> = vec![];
    let own = live_targets(p).flat_map(|t| t.parts.iter().flatten()).flat_map(|x| &x.media);
    for m in p.media.iter().filter(|_| shared).chain(own) {
        if !ids.contains(&m.id) {
            ids.push(m.id.clone());
        }
    }
    ids
}

pub fn at_of(p: &Post) -> Option<i64> {
    p.scheduled_at
        .as_deref()
        .or_else(|| p.targets.iter().filter_map(|t| t.published_at.as_deref()).max())
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.timestamp())
}

/// A time with the offset of the instance's time zone, so it reads as a wall clock.
pub fn local_time(app: &App, ts: i64) -> String {
    app.time_zone()
        .timestamp_opt(ts, 0)
        .single()
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, false))
        .unwrap_or_default()
}

/// When a scheduled target is next tried, if that is not the post's own time.
fn next_try(p: &Post) -> Option<i64> {
    let due = |t: &posts::Target| chrono::DateTime::parse_from_rfc3339(t.due_at.as_deref()?).ok();
    p.targets
        .iter()
        .filter(|t| t.state == State::Scheduled)
        .filter_map(due)
        .map(|t| t.timestamp())
        .min()
        .filter(|t| at_of(p) != Some(*t))
}

/// The states of a post that still has something to publish.
const OPEN: [State; 4] = [State::Draft, State::Scheduled, State::Publishing, State::Processing];

pub fn list(app: &App, f: &QueueFilter) -> Result<Queue> {
    let finished = matches!(
        f.state,
        Some(State::Published | State::Partial | State::Failed | State::NeedsAttention | State::Cancelled)
    );
    let filter = |state: State, undated: bool| ListFilter {
        from: f.from.clone().filter(|_| !undated),
        to: f.to.clone().filter(|_| !undated),
        account: f.account.clone(),
        group: f.group.clone(),
        state: Some(state),
        include_unscheduled: Some(undated),
        limit: Some(2000),
    };
    let states = f.state.map(|s| vec![s]).unwrap_or_else(|| OPEN.to_vec());
    let mut all: Vec<Post> = vec![];
    for state in states {
        for p in posts::list(app, &filter(state, false))? {
            // A post can have targets in several of the states.
            if !all.iter().any(|x| x.id == p.id) {
                all.push(p);
            }
        }
    }
    if !finished {
        all.sort_by_key(at_of); // soonest first; finished posts stay newest first
    }
    if f.undated && f.state.is_none_or(|s| s == State::Draft) {
        all.extend(posts::list(app, &filter(State::Draft, true))?.into_iter().filter(|p| at_of(p).is_none()));
    }

    let names = |p: &Post| -> Vec<RowMedia> {
        media_ids(p)
            .into_iter()
            .map(|id| RowMedia {
                name: app.media.get(&app.store, &id).map(|m| m.name).unwrap_or_default(),
                id,
            })
            .collect()
    };
    if let Some(q) = f.search.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
        let q = q.to_lowercase();
        let has = |s: &str| s.to_lowercase().contains(&q);
        all.retain(|p| {
            has(&p.text)
                || live_targets(p).any(|t| {
                    t.options["title"].as_str().is_some_and(has)
                        || t.parts.iter().flatten().any(|x| has(&x.text))
                })
                || names(p).iter().any(|m| has(&m.name) || m.id.to_lowercase() == q)
        });
    }

    let total = all.len();
    let limit = f.limit.clamp(1, MAX_LIMIT);
    let end = f.offset.saturating_add(limit);
    let mut rows = vec![];
    for p in all.iter().skip(f.offset).take(limit) {
        rows.push(Row {
            post_id: p.id.clone(),
            at: at_of(p).map(|t| local_time(app, t)),
            next_try: next_try(p).map(|t| local_time(app, t)),
            status: p.summary.status.clone(),
            title: title_of(p),
            accounts: live_targets(p)
                .map(|t| RowAccount {
                    id: t.account_id.clone(),
                    name: t.account_name.clone(),
                    connector: t.connector.clone(),
                })
                .collect(),
            media: names(p),
            revision: app.store.read(|c| posts::revision(c, &p.id))?.unwrap_or_default(),
        });
    }
    Ok(Queue { total, next_offset: (end < total).then_some(end), posts: rows })
}

/// Every option of the post, for comparisons.
pub fn option_str<'a>(options: &'a Value, name: &str) -> Option<&'a str> {
    options[name].as_str().map(str::trim).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{connect_fake, schedule_simple, test_app};

    #[tokio::test]
    async fn rows_are_soonest_first_paged_and_small() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        for i in 0..120 {
            schedule_simple(
                &app,
                &[&a],
                &format!("Post {i:03} {}", "x".repeat(150)),
                app.now() + 60 * (i + 1),
            )
            .await;
        }
        let q = list(&app, &QueueFilter { limit: 50, ..Default::default() }).unwrap();
        assert_eq!((q.total, q.posts.len(), q.next_offset), (120, 50, Some(50)));
        assert!(q.posts[0].title.starts_with("Post 000"));
        let bytes = serde_json::to_string(&q).unwrap().len();
        assert!(bytes < 20_000, "50 rows take {bytes} bytes");
        let last = list(&app, &QueueFilter { limit: 50, offset: 100, ..Default::default() }).unwrap();
        assert_eq!((last.posts.len(), last.next_offset), (20, None));
        assert!(last.posts[19].title.starts_with("Post 119"));
    }

    #[tokio::test]
    async fn search_state_and_undated_drafts() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        let one = schedule_simple(&app, &[&a], "Tier LIST of lifts", app.now() + 60).await;
        let two = schedule_simple(&app, &[&a], "Something else", app.now() + 120).await;
        let input =
            posts::PostInput { text: "An idea".into(), accounts: vec![a.clone()], ..Default::default() };
        posts::save(&app, None, &input, posts::Mode::Draft(None)).await.unwrap();

        let found =
            list(&app, &QueueFilter { search: Some("tier list".into()), limit: 50, ..Default::default() })
                .unwrap();
        assert_eq!(found.posts.iter().map(|r| r.post_id.as_str()).collect::<Vec<_>>(), [one.as_str()]);
        assert_eq!(found.posts[0].at.as_deref().map(|s| s.len()), Some(25), "a wall time with its offset");

        assert_eq!(list(&app, &QueueFilter { limit: 50, ..Default::default() }).unwrap().total, 2);
        let with = list(&app, &QueueFilter { undated: true, limit: 50, ..Default::default() }).unwrap();
        assert_eq!((with.total, with.posts[2].title.as_str()), (3, "An idea"));

        posts::cancel(&app, &two).unwrap();
        assert_eq!(list(&app, &QueueFilter { limit: 50, ..Default::default() }).unwrap().total, 1);
        let gone = QueueFilter { state: Some(State::Cancelled), limit: 50, ..Default::default() };
        assert_eq!(list(&app, &gone).unwrap().posts[0].post_id, two);
    }

    #[tokio::test]
    async fn a_late_post_that_waits_or_publishes_is_still_listed() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        let id = schedule_simple(&app, &[&a], "Late", app.now()).await;
        crate::testing::manual_clock(&app).advance(120);
        for (state, due) in [("scheduled", Some(app.now() + 30)), ("publishing", None), ("processing", None)]
        {
            app.store
                .write(|tx| {
                    Ok(tx.execute(
                        "UPDATE targets SET state = ?1, due_at = ?2",
                        rusqlite::params![state, due],
                    )?)
                })
                .unwrap();
            let q = list(&app, &QueueFilter { limit: 50, ..Default::default() }).unwrap();
            assert_eq!(
                q.posts.iter().map(|r| r.post_id.as_str()).collect::<Vec<_>>(),
                [id.as_str()],
                "{state}"
            );
            assert_eq!(q.posts[0].next_try.is_some(), due.is_some());
        }
    }
}
