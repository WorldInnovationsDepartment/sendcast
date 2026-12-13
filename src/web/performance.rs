//! The Performance screens (design §8): `/performance` lists tracked posts with their latest
//! numbers and each account's totals for the period; `/performance/{id}` shows one post's
//! snapshots and a line of its views over time. The account settings page carries the analytics
//! controls (`AnalyticsView`).

use std::sync::Arc;

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::Deserialize;

use super::{Chrome, guard, message, render_page};
use crate::analytics::report::{self, Filter, Sort};
use crate::analytics::{Numbers, Source};
use crate::app::App;
use crate::core::groups;
use crate::core::time::to_local_display;

/// A number for a cell: absent numbers show as a dash, never as 0.
pub(super) fn cell(n: Option<i64>) -> String {
    match n {
        None => "—".into(),
        Some(v) => {
            let s = v.abs().to_string();
            let mut out = String::new();
            for (i, ch) in s.chars().enumerate() {
                if i > 0 && (s.len() - i) % 3 == 0 {
                    out.push(',');
                }
                out.push(ch);
            }
            if v < 0 { format!("-{out}") } else { out }
        }
    }
}

fn when(app: &App, rfc: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(rfc)
        .map(|d| to_local_display(d.timestamp(), app.time_zone()))
        .unwrap_or_default()
}

pub(super) struct NumberCells {
    pub views: String,
    pub reach: String,
    pub reactions: String,
    pub comments: String,
    pub shares: String,
    pub saves: String,
}

impl NumberCells {
    fn of(n: &Numbers) -> NumberCells {
        NumberCells {
            views: cell(n.views),
            reach: cell(n.reach),
            reactions: cell(n.reactions),
            comments: cell(n.comments),
            shares: cell(n.shares),
            saves: cell(n.saves),
        }
    }
}

struct PostLine {
    id: String,
    account: String,
    published: String,
    excerpt: String,
    from_sendcast: bool,
    partial: bool,
    n: NumberCells,
}

struct AccountLine {
    name: String,
    platform: String,
    followers: String,
    change: String,
    posts: i64,
    views: String,
    reactions: String,
    comments: String,
    needs: Option<String>,
}

#[derive(Template)]
#[template(path = "performance.html")]
struct PerformancePage {
    signed_in: bool,
    chrome: Chrome,
    account: String,
    group: String,
    days: u32,
    sort: String,
    accounts: Vec<(String, String)>,
    groups: Vec<String>,
    periods: Vec<(u32, &'static str)>,
    sorts: Vec<(&'static str, &'static str)>,
    totals: Vec<AccountLine>,
    posts: Vec<PostLine>,
    error: Option<String>,
}

#[derive(Deserialize, Default)]
pub(super) struct PerformanceQuery {
    account: Option<String>,
    group: Option<String>,
    days: Option<u32>,
    sort: Option<String>,
}

fn some(s: &Option<String>) -> Option<String> {
    s.clone().filter(|v| !v.is_empty())
}

pub(super) async fn page(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<PerformanceQuery>,
) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    let days = q.days.filter(|d| *d > 0).unwrap_or(30);
    let sort = q.sort.as_deref().and_then(Sort::parse).unwrap_or_default();
    let f =
        Filter { account: some(&q.account), group: some(&q.group), days: Some(days), from: None, to: None };
    let mut error = None;
    let posts = report::list_posts(&app, &f, sort, 200).unwrap_or_else(|e| {
        error = Some(e.to_string());
        vec![]
    });
    let totals = report::accounts_report(&app, &f, false).unwrap_or_default();
    let tz_app = app.clone();
    render_page(
        &app,
        PerformancePage {
            signed_in: true,
            chrome: Chrome::new(&app, "performance"),
            account: q.account.unwrap_or_default(),
            group: q.group.unwrap_or_default(),
            days,
            sort: sort.as_str().into(),
            accounts: super::filter_accounts(&app),
            groups: groups::list(&app).unwrap_or_default().into_iter().map(|g| g.name).collect(),
            periods: vec![(7, "Last 7 days"), (30, "Last 30 days"), (90, "Last 90 days"), (365, "Last year")],
            sorts: vec![
                ("published_at", "Newest"),
                ("views", "Views"),
                ("reach", "Reach"),
                ("reactions", "Reactions"),
                ("comments", "Comments"),
                ("shares", "Shares"),
                ("saves", "Saves"),
            ],
            totals: totals
                .into_iter()
                .filter(|a| !a.status.supported.is_none())
                .map(|a| AccountLine {
                    platform: super::platform_name(&app, &a.connector),
                    name: a.name,
                    followers: cell(a.followers),
                    change: match a.followers_change {
                        Some(c) if c > 0 => format!("+{}", cell(Some(c))),
                        other => cell(other),
                    },
                    posts: a.totals.posts,
                    views: cell(a.totals.views),
                    reactions: cell(a.totals.reactions),
                    comments: cell(a.totals.comments),
                    needs: a.status.needs,
                })
                .collect(),
            posts: posts
                .into_iter()
                .map(|p| PostLine {
                    n: NumberCells::of(&p.latest),
                    published: when(&tz_app, &p.published_at),
                    excerpt: title_of(p.excerpt.as_deref(), p.url.as_deref(), &p.external_id),
                    id: p.id,
                    account: p.account_name,
                    from_sendcast: p.from_sendcast,
                    partial: p.latest_partial,
                })
                .collect(),
            error,
        },
    )
}

/// What to call a post in a list: its text, or for a post known only by its address (an import),
/// the words of the address's slug, or a short post number. Never the whole address.
fn title_of(excerpt: Option<&str>, url: Option<&str>, external_id: &str) -> String {
    if let Some(e) = excerpt.map(str::trim).filter(|e| !e.is_empty()) {
        return e.to_string();
    }
    let last = url
        .and_then(|u| u.split(['?', '#']).next())
        .and_then(|u| u.trim_end_matches('/').rsplit('/').next())
        .unwrap_or(external_id);
    // A LinkedIn slug: author_words-of-the-post-share-7536…-p_v8 (or -activity-…, -ugcPost-…).
    let words = last.split_once('_').map_or(last, |(_, rest)| rest);
    let words = ["-share-", "-activity-", "-ugcPost-"]
        .iter()
        .find_map(|m| words.find(m).map(|i| &words[..i]))
        .unwrap_or(words);
    let looks_like_words =
        words.contains('-') && words.chars().any(|c| c.is_alphabetic()) && !words.contains(':');
    if looks_like_words {
        let t = words.replace('-', " ");
        let mut c = t.chars();
        let t: String = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
        return format!("{}…", short(&t, 80).trim_end_matches('…'));
    }
    // An id: urn:li:activity:7536…, or a bare number.
    let id = last.rsplit(':').next().unwrap_or(last);
    let tail: String = id.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
    if id.chars().count() > 6 { format!("Post …{tail}") } else { format!("Post {id}") }
}

fn short(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n { format!("{t}…") } else { t }
}

struct SnapshotLine {
    taken: String,
    source: &'static str,
    partial: bool,
    n: NumberCells,
}

#[derive(Template)]
#[template(path = "performance_post.html")]
struct PostPage {
    signed_in: bool,
    chrome: Chrome,
    excerpt: String,
    account: String,
    published: String,
    url: Option<String>,
    post_id: Option<String>,
    next_check: Option<String>,
    snapshots: Vec<SnapshotLine>,
    chart: Option<Chart>,
}

/// A server-drawn line of views over time.
pub(super) struct Chart {
    pub points: String,
    pub dots: Vec<(String, String, String)>,
    pub max: String,
    pub first: String,
    pub last: String,
    pub label: String,
}

pub(super) const CHART_W: f64 = 600.0;
pub(super) const CHART_H: f64 = 160.0;

/// `(unix time, views)` points, oldest first, drawn into a `CHART_W` × `CHART_H` box.
pub(super) fn chart(points: &[(i64, i64)], label_of: impl Fn(i64) -> String) -> Option<Chart> {
    if points.is_empty() {
        return None;
    }
    let (t0, t1) = (points[0].0, points[points.len() - 1].0);
    let max = points.iter().map(|p| p.1).max().unwrap_or(0).max(1);
    let pad = 8.0;
    let x = |t: i64| {
        if t1 == t0 {
            CHART_W / 2.0
        } else {
            pad + (t - t0) as f64 / (t1 - t0) as f64 * (CHART_W - 2.0 * pad)
        }
    };
    let y = |v: i64| CHART_H - pad - v as f64 / max as f64 * (CHART_H - 2.0 * pad);
    let coords: Vec<(f64, f64)> = points.iter().map(|(t, v)| (x(*t), y(*v))).collect();
    Some(Chart {
        points: coords.iter().map(|(a, b)| format!("{a:.1},{b:.1}")).collect::<Vec<_>>().join(" "),
        dots: coords
            .iter()
            .zip(points)
            .map(|((a, b), (t, v))| {
                (format!("{a:.1}"), format!("{b:.1}"), format!("{} views, {}", cell(Some(*v)), label_of(*t)))
            })
            .collect(),
        max: cell(Some(max)),
        first: label_of(t0),
        last: label_of(t1),
        label: format!(
            "Views over time: {} on {}, {} on {}",
            cell(Some(points[0].1)),
            label_of(t0),
            cell(Some(points[points.len() - 1].1)),
            label_of(t1)
        ),
    })
}

pub(super) async fn post(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Err(r) = guard(&app, &headers) {
        return r;
    }
    let Ok(d) = report::get_post(&app, &id) else {
        return message(
            &app,
            StatusCode::NOT_FOUND,
            true,
            "Unknown post",
            "No tracked post has this id.",
            None,
            Some(("/performance", "Performance")),
        );
    };
    let ts = |s: &str| chrono::DateTime::parse_from_rfc3339(s).map(|d| d.timestamp()).unwrap_or(0);
    let points: Vec<(i64, i64)> =
        d.history.iter().filter_map(|s| s.numbers.views.map(|v| (ts(&s.taken_at), v))).collect();
    let tz = app.time_zone();
    let p = d.post;
    render_page(
        &app,
        PostPage {
            signed_in: true,
            chrome: Chrome::new(&app, "performance"),
            excerpt: title_of(p.excerpt.as_deref(), p.url.as_deref(), &p.external_id),
            account: p.account_name,
            published: when(&app, &p.published_at),
            url: p.url,
            post_id: p.post_id,
            next_check: p.next_check_at.as_deref().map(|t| when(&app, t)),
            chart: chart(&points, |t| to_local_display(t, tz)),
            snapshots: d
                .history
                .iter()
                .map(|s| SnapshotLine {
                    taken: when(&app, &s.taken_at),
                    source: match s.source {
                        Source::Collected => "collected",
                        Source::Imported => "imported",
                    },
                    partial: s.partial,
                    n: NumberCells::of(&s.numbers),
                })
                .collect(),
        },
    )
}

/// The analytics part of an account's settings page.
pub(super) struct AnalyticsView {
    pub label: String,
    pub automatic: bool,
    pub import: Option<String>,
    pub import_extension: String,
    pub enabled: bool,
    pub needs: Option<String>,
    pub reconnect: String,
    pub last_collected: Option<String>,
    pub last_error: Option<String>,
    pub last_error_at: Option<String>,
    pub cost: Option<String>,
    pub cost_rate: Option<String>,
    pub last_import: Option<String>,
}

pub(super) fn analytics_view(app: &App, account_id: &str, connector: &str) -> Option<AnalyticsView> {
    let st = report::status(app, account_id).ok()?;
    if st.supported.is_none() {
        return None;
    }
    let w = |t: &Option<String>| t.as_deref().map(|t| when(app, t));
    Some(AnalyticsView {
        label: st.supported.label(),
        automatic: st.supported.auto.is_some(),
        import: st.supported.import.as_ref().map(|i| i.how.clone()),
        import_extension: st
            .supported
            .import
            .as_ref()
            .map(|i| format!(".{}", i.extension))
            .unwrap_or_default(),
        enabled: st.enabled,
        needs: st.needs.clone(),
        reconnect: format!("/accounts/connect/{connector}?account={account_id}"),
        last_collected: w(&st.last_collected_at),
        last_error: st.last_error.clone(),
        last_error_at: w(&st.last_error_at),
        cost: st.cost.as_ref().map(|c| {
            format!(
                "About ${:.2} a month: {} reads for about {} posts a month",
                c.usd_per_month, c.reads_per_month, c.posts_per_month
            )
        }),
        cost_rate: st.cost.as_ref().map(|c| c.rate.clone()),
        last_import: st.last_import.as_ref().map(|i| {
            format!(
                "Last import: {} on {} ({} matched, {} added, {} skipped)",
                i.filename,
                when(app, &i.imported_at),
                i.matched,
                i.added,
                i.skipped
            )
        }),
    })
}

#[cfg(test)]
mod title_tests {
    use super::title_of;

    #[test]
    fn a_post_known_only_by_its_address_gets_a_short_title() {
        let li = "https://www.linkedin.com/posts/danylo-vorvul_how-do-you-stop-reinventing-the-wheel-have-share-7536791872284037120-p_v8";
        assert_eq!(title_of(None, Some(li), "x"), "How do you stop reinventing the wheel have…");
        let urn = "https://www.linkedin.com/feed/update/urn:li:activity:7536468804779814912";
        assert_eq!(title_of(None, Some(urn), "x"), "Post …814912");
        assert_eq!(title_of(Some(" Hello "), Some(li), "x"), "Hello");
        assert_eq!(title_of(None, None, "1234"), "Post 1234");
        assert_eq!(
            title_of(None, Some("https://x.com/voda/status/1867000000000000000/"), "x"),
            "Post …000000"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_numbers_show_a_dash_and_large_ones_have_separators() {
        assert_eq!(cell(None), "—");
        assert_eq!(cell(Some(0)), "0");
        assert_eq!(cell(Some(1234567)), "1,234,567");
        assert_eq!(cell(Some(-1200)), "-1,200");
    }

    #[test]
    fn the_chart_spans_the_box_oldest_left() {
        let c = chart(&[(0, 0), (100, 50), (200, 100)], |t| t.to_string()).unwrap();
        assert_eq!(c.points, "8.0,152.0 300.0,80.0 592.0,8.0");
        assert_eq!(c.max, "100");
        assert!(c.label.contains("0 on 0") && c.label.contains("100 on 200"), "{}", c.label);
        assert!(chart(&[], |t| t.to_string()).is_none());
    }
}
