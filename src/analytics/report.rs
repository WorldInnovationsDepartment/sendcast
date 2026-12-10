//! Reading analytics back: the post list, one post with its snapshots, account totals for a
//! period and each account's analytics status. The operations and the web screens use these.

use rusqlite::{OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::collect::{self, COLLECT_NOW_SECS, SHOW_ERROR_AFTER};
use super::{AccountDay, ImportRecord, Numbers};
use crate::app::App;
use crate::connectors::{Analytics, CostEstimate};
use crate::core::accounts;
use crate::core::time::to_rfc3339;
use crate::error::{Error, Problem, Result};

/// The message shown for an account whose login lacks the analytics permission.
pub const RECONNECT: &str = "reconnect to collect analytics";

/// Which posts to read.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    /// One account id.
    #[serde(default)]
    pub account: Option<String>,
    /// A group name or id: its accounts.
    #[serde(default)]
    pub group: Option<String>,
    /// The last this many days. Ignored when `from` is given.
    #[serde(default)]
    pub days: Option<u32>,
    /// Start of the period: a date (`2027-01-01`) or a time with offset.
    #[serde(default)]
    pub from: Option<String>,
    /// End of the period, inclusive: a date or a time with offset. Default: now.
    #[serde(default)]
    pub to: Option<String>,
}

/// What the post list is sorted by, highest first (`published_at`: newest first).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    PublishedAt,
    Views,
    Reach,
    Reactions,
    Comments,
    Shares,
    Saves,
}

impl Sort {
    fn column(self) -> &'static str {
        match self {
            Sort::PublishedAt => "t.published_at",
            Sort::Views => "s.views",
            Sort::Reach => "s.reach",
            Sort::Reactions => "s.reactions",
            Sort::Comments => "s.comments",
            Sort::Shares => "s.shares",
            Sort::Saves => "s.saves",
        }
    }
    pub fn all() -> [Sort; 7] {
        [
            Sort::PublishedAt,
            Sort::Views,
            Sort::Reach,
            Sort::Reactions,
            Sort::Comments,
            Sort::Shares,
            Sort::Saves,
        ]
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Sort::PublishedAt => "published_at",
            Sort::Views => "views",
            Sort::Reach => "reach",
            Sort::Reactions => "reactions",
            Sort::Comments => "comments",
            Sort::Shares => "shares",
            Sort::Saves => "saves",
        }
    }
    pub fn parse(s: &str) -> Option<Sort> {
        Sort::all().into_iter().find(|v| v.as_str() == s)
    }
}

/// The period `[from, to]` a filter names, in Unix seconds.
pub fn period(app: &App, f: &Filter) -> Result<(i64, i64)> {
    let now = app.now();
    let parse = |s: &str, field: &str, end: bool| -> Result<i64> {
        if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
            let t = d.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp();
            return Ok(if end { t + 86_399 } else { t });
        }
        crate::core::time::parse_with_offset(s, field).map_err(|p| Error::invalid(vec![p]))
    };
    let to = match &f.to {
        Some(s) => parse(s, "to", true)?,
        None => now,
    };
    let from = match (&f.from, f.days) {
        (Some(s), _) => parse(s, "from", false)?,
        (None, Some(d)) => to - d as i64 * 86_400,
        (None, None) => 0,
    };
    Ok((from, to))
}

/// The accounts a filter names; `None` for every account.
fn accounts_of(app: &App, f: &Filter) -> Result<Option<Vec<String>>> {
    let mut set: Option<Vec<String>> = None;
    if let Some(a) = &f.account {
        accounts::get(app, a)?;
        set = Some(vec![a.clone()]);
    }
    if let Some(g) = &f.group {
        let members: Vec<String> =
            crate::core::groups::find(app, g)?.accounts.into_iter().map(|m| m.id).collect();
        set = Some(match set {
            Some(s) => s.into_iter().filter(|a| members.contains(a)).collect(),
            None => members,
        });
    }
    Ok(set)
}

/// A post with its latest numbers.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct PostRow {
    pub id: String,
    pub account_id: String,
    pub account_name: String,
    pub connector: String,
    pub external_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excerpt: Option<String>,
    pub published_at: String,
    /// Whether Sendcast published it.
    pub from_sendcast: bool,
    /// The Sendcast post and target, when Sendcast published it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_id: Option<String>,
    /// The latest snapshot's numbers; empty before the first one.
    pub latest: Numbers,
    /// When the latest snapshot was taken, and whether the platform may still be counting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_at: Option<String>,
    pub latest_partial: bool,
    pub snapshots: i64,
    /// When its numbers are next collected; absent when collection has ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_check_at: Option<String>,
}

const POST_SELECT: &str =
    "SELECT t.id, t.account_id, COALESCE(a.name, t.account_id), t.connector, t.external_id, t.url,
        t.kind, t.excerpt, t.published_at, t.target_id, tg.post_id,
        s.views, s.reach, s.reactions, s.comments, s.shares, s.saves, s.extra, s.taken_at, s.partial,
        (SELECT COUNT(*) FROM post_snapshots WHERE tracked_post_id = t.id), t.next_check_at
    FROM tracked_posts t
    LEFT JOIN accounts a ON a.id = t.account_id
    LEFT JOIN targets tg ON tg.id = t.target_id
    LEFT JOIN post_snapshots s ON s.rowid = (SELECT rowid FROM post_snapshots WHERE tracked_post_id = t.id
                                             ORDER BY taken_at DESC, rowid DESC LIMIT 1)";

fn post_row(r: &rusqlite::Row) -> rusqlite::Result<PostRow> {
    let extra: Option<String> = r.get(17)?;
    let taken: Option<i64> = r.get(18)?;
    Ok(PostRow {
        id: r.get(0)?,
        account_id: r.get(1)?,
        account_name: r.get(2)?,
        connector: r.get(3)?,
        external_id: r.get(4)?,
        url: r.get(5)?,
        kind: r.get(6)?,
        excerpt: r.get(7)?,
        published_at: to_rfc3339(r.get(8)?),
        from_sendcast: r.get::<_, Option<String>>(9)?.is_some(),
        target_id: r.get(9)?,
        post_id: r.get(10)?,
        latest: Numbers {
            views: r.get(11)?,
            reach: r.get(12)?,
            reactions: r.get(13)?,
            comments: r.get(14)?,
            shares: r.get(15)?,
            saves: r.get(16)?,
            extra: extra.and_then(|e| serde_json::from_str(&e).ok()).unwrap_or_default(),
        },
        latest_at: taken.map(to_rfc3339),
        latest_partial: r.get::<_, Option<i64>>(19)? == Some(1),
        snapshots: r.get(20)?,
        next_check_at: r.get::<_, Option<i64>>(21)?.map(to_rfc3339),
    })
}

/// Tracked posts published in the period, sorted, at most `limit`.
pub fn list_posts(app: &App, f: &Filter, sort: Sort, limit: usize) -> Result<Vec<PostRow>> {
    let (from, to) = period(app, f)?;
    let accounts = accounts_of(app, f)?;
    if accounts.as_ref().is_some_and(Vec::is_empty) {
        return Ok(vec![]);
    }
    let mut sql = format!("{POST_SELECT} WHERE t.published_at >= ? AND t.published_at <= ?");
    let mut args: Vec<Value> = vec![from.into(), to.into()];
    if let Some(a) = &accounts {
        sql.push_str(&format!(" AND t.account_id IN ({})", vec!["?"; a.len()].join(",")));
        args.extend(a.iter().map(|s| Value::from(s.clone())));
    }
    let col = sort.column();
    sql.push_str(&format!(" ORDER BY {col} IS NULL, {col} DESC, t.published_at DESC LIMIT ?"));
    args.push((limit as i64).into());
    app.store.read(|c| {
        let mut st = c.prepare(&sql)?;
        let params = params_from_iter(args.iter().map(sql_value));
        Ok(st.query_map(params, post_row)?.collect::<rusqlite::Result<Vec<_>>>()?)
    })
}

fn sql_value(v: &Value) -> rusqlite::types::Value {
    match v {
        Value::Number(n) => rusqlite::types::Value::Integer(n.as_i64().unwrap_or_default()),
        Value::String(s) => rusqlite::types::Value::Text(s.clone()),
        _ => rusqlite::types::Value::Null,
    }
}

pub fn unknown_tracked(id: &str) -> Error {
    Error::not_found("unknown_tracked_post", format!("There is no tracked post '{id}'"))
        .with_hint("List tracked posts with `sendcast analytics-posts`.")
}

/// One snapshot as shown.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct Snapshot {
    pub taken_at: String,
    pub source: super::Source,
    pub partial: bool,
    #[serde(flatten)]
    pub numbers: Numbers,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct PostDetail {
    #[serde(flatten)]
    pub post: PostRow,
    /// Every snapshot, oldest first.
    pub history: Vec<Snapshot>,
}

/// One tracked post with all its snapshots, oldest first.
pub fn get_post(app: &App, id: &str) -> Result<PostDetail> {
    let post = app
        .store
        .read(|c| Ok(c.query_row(&format!("{POST_SELECT} WHERE t.id = ?1"), [id], post_row).optional()?))?
        .ok_or_else(|| unknown_tracked(id))?;
    let history = app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT taken_at, source, partial, views, reach, reactions, comments, shares, saves, extra
             FROM post_snapshots WHERE tracked_post_id = ?1 ORDER BY taken_at, source",
        )?;
        Ok(st
            .query_map([id], |r| {
                let extra: String = r.get(9)?;
                Ok(Snapshot {
                    taken_at: to_rfc3339(r.get(0)?),
                    source: super::Source::parse(&r.get::<_, String>(1)?),
                    partial: r.get::<_, i64>(2)? == 1,
                    numbers: Numbers {
                        views: r.get(3)?,
                        reach: r.get(4)?,
                        reactions: r.get(5)?,
                        comments: r.get(6)?,
                        shares: r.get(7)?,
                        saves: r.get(8)?,
                        extra: serde_json::from_str(&extra).unwrap_or_default(),
                    },
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    Ok(PostDetail { post, history })
}

// ---------------------------------------------------------------------------------------------
// Accounts

/// Sums of the common numbers over an account's posts published in the period (latest snapshots).
#[derive(Debug, Clone, Default, PartialEq, Serialize, schemars::JsonSchema)]
pub struct Totals {
    pub posts: i64,
    pub views: Option<i64>,
    pub reach: Option<i64>,
    pub reactions: Option<i64>,
    pub comments: Option<i64>,
    pub shares: Option<i64>,
    pub saves: Option<i64>,
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct AccountReport {
    pub account_id: String,
    pub name: String,
    pub connector: String,
    /// The follower count at the end of the period, from the latest day that has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub followers: Option<i64>,
    /// The change in followers over the period.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub followers_change: Option<i64>,
    pub totals: Totals,
    pub status: Status,
    /// The days of the period, when asked for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub days: Vec<AccountDay>,
}

/// Per-account totals for the period, for every account with analytics (or the filter's).
pub fn accounts_report(app: &App, f: &Filter, with_days: bool) -> Result<Vec<AccountReport>> {
    let (from, to) = period(app, f)?;
    let only = accounts_of(app, f)?;
    let mut out = vec![];
    for a in accounts::list(app)? {
        if only.as_ref().is_some_and(|o| !o.contains(&a.id)) {
            continue;
        }
        let Some(c) = app.registry.get(&a.connector) else { continue };
        if c.analytics().is_none() {
            continue;
        }
        let totals = app.store.read(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*), SUM(s.views), SUM(s.reach), SUM(s.reactions), SUM(s.comments), SUM(s.shares), SUM(s.saves)
                 FROM tracked_posts t
                 LEFT JOIN post_snapshots s ON s.rowid = (SELECT rowid FROM post_snapshots WHERE tracked_post_id = t.id
                                                          ORDER BY taken_at DESC, rowid DESC LIMIT 1)
                 WHERE t.account_id = ?1 AND t.published_at >= ?2 AND t.published_at <= ?3",
                params![a.id, from, to],
                |r| {
                    Ok(Totals {
                        posts: r.get(0)?,
                        views: r.get(1)?,
                        reach: r.get(2)?,
                        reactions: r.get(3)?,
                        comments: r.get(4)?,
                        shares: r.get(5)?,
                        saves: r.get(6)?,
                    })
                },
            )?)
        })?;
        let (from_day, to_day) = (collect::day_of(from), collect::day_of(to));
        let days = read_days(app, &a.id, &from_day, &to_day)?;
        let with_followers: Vec<&AccountDay> = days.iter().filter(|d| d.followers.is_some()).collect();
        let followers = with_followers.last().and_then(|d| d.followers);
        let followers_change = match (with_followers.first(), with_followers.last()) {
            (Some(first), Some(last)) if with_followers.len() > 1 => {
                Some(last.followers.unwrap_or(0) - first.followers.unwrap_or(0))
            }
            _ => {
                let gained: Option<i64> = days.iter().filter_map(|d| d.followers_gained).reduce(|a, b| a + b);
                let lost: Option<i64> = days.iter().filter_map(|d| d.followers_lost).reduce(|a, b| a + b);
                match (gained, lost) {
                    (None, None) => None,
                    (g, l) => Some(g.unwrap_or(0) - l.unwrap_or(0)),
                }
            }
        };
        out.push(AccountReport {
            status: status(app, &a.id)?,
            account_id: a.id,
            name: a.name,
            connector: a.connector,
            followers,
            followers_change,
            totals,
            days: if with_days { days } else { vec![] },
        });
    }
    Ok(out)
}

pub fn read_days(app: &App, account_id: &str, from_day: &str, to_day: &str) -> Result<Vec<AccountDay>> {
    app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT day, followers, followers_gained, followers_lost, views, reach, engagements FROM account_days
             WHERE account_id = ?1 AND day >= ?2 AND day <= ?3 ORDER BY day",
        )?;
        Ok(st
            .query_map(params![account_id, from_day, to_day], |r| {
                Ok(AccountDay {
                    day: r.get(0)?,
                    followers: r.get(1)?,
                    followers_gained: r.get(2)?,
                    followers_lost: r.get(3)?,
                    views: r.get(4)?,
                    reach: r.get(5)?,
                    engagements: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    })
}

// ---------------------------------------------------------------------------------------------
// Status

/// An account's analytics as the account page and `analytics-set` show them.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct Status {
    pub account_id: String,
    /// What the connector offers.
    pub supported: Analytics,
    /// Whether automatic collection is on (always false without automatic collection).
    pub enabled: bool,
    /// "reconnect to collect analytics" when the login lacks the permission.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_collected_at: Option<String>,
    /// The last error, shown after three failures in a row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error_at: Option<String>,
    /// The earliest time "collect now" is allowed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_collect_allowed_at: Option<String>,
    /// For a platform that charges per read: the monthly estimate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<CostEstimate>,
    /// The latest export imported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_import: Option<ImportRecord>,
}

pub fn status(app: &App, account_id: &str) -> Result<Status> {
    let a = accounts::get(app, account_id)?;
    let c = app.registry.get(&a.connector).ok_or_else(|| Error::internal("connector missing"))?;
    let supported = c.analytics();
    let mut s = Status {
        account_id: account_id.into(),
        supported: supported.clone(),
        enabled: false,
        needs: None,
        last_collected_at: None,
        last_error: None,
        last_error_at: None,
        next_collect_allowed_at: None,
        cost: None,
        last_import: app.store.read(|c| super::last_import(c, account_id))?,
    };
    if supported.auto.is_some() {
        let st = collect::ensure_state(app, account_id, c.as_ref())?;
        let permitted = accounts::secret(app, account_id).is_ok_and(|sec| c.analytics_permitted(&sec));
        s.enabled = st.enabled;
        if !permitted || st.permission_denied {
            s.needs = Some(RECONNECT.into());
        }
        s.last_collected_at = st.last_collected_at.map(to_rfc3339);
        if st.failures >= SHOW_ERROR_AFTER {
            s.last_error = st.last_error;
            s.last_error_at = st.last_error_at.map(to_rfc3339);
        }
        s.next_collect_allowed_at = st.last_collected_at.map(|t| to_rfc3339(t + COLLECT_NOW_SECS));
        s.cost = c.analytics_cost(posts_per_month(app, account_id)?);
    }
    Ok(s)
}

/// Posts per month from the last 30 days of tracked posts, or 30 when there are none yet.
pub fn posts_per_month(app: &App, account_id: &str) -> Result<i64> {
    let since = app.now() - 30 * 86_400;
    let n: i64 = app.store.read(|c| {
        Ok(c.query_row(
            "SELECT COUNT(*) FROM tracked_posts WHERE account_id = ?1 AND published_at >= ?2",
            params![account_id, since],
            |r| r.get(0),
        )?)
    })?;
    Ok(if n == 0 { 30 } else { n })
}

/// Turn an account's collection on or off.
pub fn set(app: &App, account_id: &str, enabled: bool) -> Result<Status> {
    let a = accounts::get(app, account_id)?;
    let c = app.registry.get(&a.connector).ok_or_else(|| Error::internal("connector missing"))?;
    if c.analytics().auto.is_none() {
        let hint = if c.analytics().import.is_some() {
            "This connector's numbers come from the platform's export: use analytics-import."
        } else {
            "This connector collects no analytics."
        };
        return Err(Error::invalid(vec![
            Problem::new(
                "no_automatic_analytics",
                format!("{} has no automatic analytics to turn on or off", c.descriptor().name),
            )
            .hint(hint),
        ]));
    }
    collect::set_enabled(app, account_id, c.as_ref(), enabled)?;
    status(app, account_id)
}
