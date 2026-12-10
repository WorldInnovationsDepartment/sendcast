//! Instagram analytics, shared by both logins (design §6): the account's media through
//! `/{ig-user}/media`, each post's insights with the metrics its type supports, and the account's
//! daily reach, new followers and follower count. Stories are not listed by `/media` and are not
//! tracked.

use serde_json::{Value, json};

use super::{Core, NAME};
use crate::analytics::{AccountDay, Numbers};
use crate::connectors::{
    AnalyticsCx, ConnectorError, Discovery, FoundPost, Page, PostNumbers, TrackedRef, meta,
};

const FEED_METRICS: &[&str] = &["views", "reach", "likes", "comments", "shares", "saved"];
const REEL_METRICS: &[&str] = &[
    "views",
    "reach",
    "likes",
    "comments",
    "shares",
    "saved",
    "ig_reels_avg_watch_time",
    "ig_reels_video_view_total_time",
];
/// Instagram's numbers settle over the first two days: earlier snapshots are marked partial.
pub const PARTIAL_SECS: i64 = 48 * 3600;
const PAGE: &str = "50";

/// Instagram's time format: `2027-01-14T10:00:00+0000`.
fn ts(v: &Value) -> Option<i64> {
    let s = v.as_str()?;
    chrono::DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%z")
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(s))
        .ok()
        .map(|d| d.timestamp())
}

fn kind_of(m: &Value) -> &'static str {
    match (m["media_product_type"].as_str(), m["media_type"].as_str()) {
        (Some("REELS"), _) => "reel",
        (_, Some("CAROUSEL_ALBUM")) => "album",
        _ => "post",
    }
}

async fn get(
    core: &Core,
    cx: &AnalyticsCx,
    path: &str,
    q: &[(&str, String)],
) -> Result<Value, ConnectorError> {
    meta::send(NAME, cx.http.get(core.url(path)).header("authorization", cx.bearer()?).query(q)).await
}

/// Meta's "(#10) … not available" refusal of one metric.
fn withheld(e: &ConnectorError) -> bool {
    e.message.contains("(code 10)") || e.message.contains("(code 10,")
}

pub async fn discover(
    core: &Core,
    cx: &AnalyticsCx,
    at: &Discovery,
) -> Result<Page<FoundPost>, ConnectorError> {
    let mut q = vec![
        ("fields", "id,media_type,media_product_type,permalink,timestamp,caption".to_string()),
        ("limit", PAGE.to_string()),
    ];
    if let Some(c) = &at.cursor {
        q.push(("after", c.clone()));
    }
    let v = get(core, cx, &format!("{}/media", cx.account.external_id), &q).await?;
    let items: Vec<FoundPost> = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some(FoundPost {
                external_id: m["id"].as_str()?.to_string(),
                url: m["permalink"].as_str().map(String::from),
                kind: Some(kind_of(m).into()),
                text: m["caption"].as_str().map(String::from),
                published_at: ts(&m["timestamp"])?,
            })
        })
        .collect();
    let done = items.iter().any(|p| p.published_at < at.since);
    let next = if done || !v["paging"]["next"].is_string() {
        None
    } else {
        v["paging"]["cursors"]["after"].as_str().map(String::from)
    };
    Ok(Page { items, next })
}

/// A metric's value from `{name, values: [{value}]}` or `{name, total_value: {value}}`.
fn metric_value(m: &Value) -> Option<Value> {
    m["total_value"]["value"]
        .as_number()
        .map(|n| json!(n))
        .or_else(|| m["values"][0]["value"].as_number().map(|n| json!(n)))
}

async fn ask(core: &Core, cx: &AnalyticsCx, media: &str, list: &[&str]) -> Result<Value, ConnectorError> {
    get(core, cx, &format!("{media}/insights"), &[("metric", list.join(","))]).await
}

/// Ask for `metrics`; a metric Instagram withholds (error 10) is left out and the rest asked
/// again. Returns name → value. A refusal of every metric means the permission is missing.
async fn insights(
    core: &Core,
    cx: &AnalyticsCx,
    media: &str,
    metrics: &[&str],
) -> Result<Vec<(String, Value)>, ConnectorError> {
    let read = |v: &Value| -> Vec<(String, Value)> {
        v["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| Some((m["name"].as_str()?.to_string(), metric_value(m)?)))
            .collect()
    };
    match ask(core, cx, media, metrics).await {
        Ok(v) => return Ok(read(&v)),
        Err(e) if !withheld(&e) => return Err(e),
        Err(e) => {
            // The refusal usually names the metric: drop it and ask once more.
            let named: Vec<&str> = metrics.iter().copied().filter(|m| e.message.contains(m)).collect();
            if named.len() == 1 {
                let rest: Vec<&str> = metrics.iter().copied().filter(|m| *m != named[0]).collect();
                match ask(core, cx, media, &rest).await {
                    Ok(v) => return Ok(read(&v)),
                    Err(e) if !withheld(&e) => return Err(e),
                    Err(_) => {}
                }
            }
        }
    }
    // One metric at a time, keeping those Instagram gives.
    let mut out = vec![];
    let mut last = None;
    for m in metrics {
        match ask(core, cx, media, &[m]).await {
            Ok(v) => out.extend(read(&v)),
            Err(e) if withheld(&e) => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    if out.is_empty()
        && let Some(e) = last
    {
        return Err(ConnectorError::analytics_permission(format!(
            "{NAME} withheld every insight: {}",
            e.message
        )));
    }
    Ok(out)
}

fn numbers_of(values: Vec<(String, Value)>) -> Numbers {
    let mut n = Numbers::default();
    for (name, v) in values {
        let i = v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64));
        match name.as_str() {
            "views" => n.views = i,
            "reach" => n.reach = i,
            "likes" => n.reactions = i,
            "comments" => n.comments = i,
            "shares" => n.shares = i,
            "saved" => n.saves = i,
            "ig_reels_avg_watch_time" => {
                n.extra.insert("avg_watch_time_ms".into(), v);
            }
            "ig_reels_video_view_total_time" => {
                n.extra.insert("total_watch_time_ms".into(), v);
            }
            other => {
                n.extra.insert(other.into(), v);
            }
        }
    }
    n
}

pub async fn numbers(
    core: &Core,
    cx: &AnalyticsCx,
    posts: &[TrackedRef],
) -> Result<Vec<PostNumbers>, ConnectorError> {
    let mut out = vec![];
    for p in posts {
        let metrics = if p.kind.as_deref() == Some("reel") { REEL_METRICS } else { FEED_METRICS };
        let values = match insights(core, cx, &p.external_id, metrics).await {
            Ok(v) => v,
            // A deleted post: leave it out, and the check moves on.
            Err(e) if e.message.contains("(code 100") => continue,
            Err(e) => return Err(e),
        };
        out.push(PostNumbers {
            external_id: p.external_id.clone(),
            numbers: numbers_of(values),
            partial: cx.now - p.published_at < PARTIAL_SECS,
        });
    }
    Ok(out)
}

fn day_ts(day: &str) -> i64 {
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .map(|d| d.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp())
        .unwrap_or(0)
}

pub async fn account_days(
    core: &Core,
    cx: &AnalyticsCx,
    from_day: &str,
    to_day: &str,
) -> Result<Vec<AccountDay>, ConnectorError> {
    let ig = cx.account.external_id.clone();
    let mut days: std::collections::BTreeMap<String, AccountDay> = Default::default();
    for metric in ["reach", "follower_count"] {
        let q = [
            ("metric", metric.to_string()),
            ("period", "day".to_string()),
            ("since", day_ts(from_day).to_string()),
            ("until", (day_ts(to_day) + 86_400).to_string()),
        ];
        let v = match get(core, cx, &format!("{ig}/insights"), &q).await {
            Ok(v) => v,
            // follower_count is withheld for accounts under 100 followers.
            Err(e) if withheld(&e) && metric == "follower_count" => continue,
            Err(e) if withheld(&e) => return Err(ConnectorError::analytics_permission(e.message)),
            Err(e) => return Err(e),
        };
        for m in v["data"].as_array().into_iter().flatten() {
            for point in m["values"].as_array().into_iter().flatten() {
                // end_time is the end of the day measured: the next midnight (Pacific time).
                let Some(end) = ts(&point["end_time"]) else { continue };
                let day = chrono::DateTime::from_timestamp(end - 86_400 + 12 * 3600, 0)
                    .unwrap_or_default()
                    .format("%Y-%m-%d")
                    .to_string();
                let Some(value) = point["value"].as_i64() else { continue };
                let d = days.entry(day.clone()).or_insert_with(|| AccountDay { day, ..Default::default() });
                match metric {
                    "reach" => d.reach = Some(value),
                    _ => d.followers_gained = Some(value),
                }
            }
        }
    }
    let me = get(core, cx, &ig, &[("fields", "followers_count".to_string())]).await?;
    if let Some(f) = me["followers_count"].as_i64() {
        days.entry(to_day.to_string())
            .or_insert_with(|| AccountDay { day: to_day.into(), ..Default::default() })
            .followers = Some(f);
    }
    Ok(days.into_values().filter(|d| d.day.as_str() >= from_day && d.day.as_str() <= to_day).collect())
}
