//! YouTube analytics (design §6): videos found through the channel's uploads playlist, their
//! counts through `videos.list` (50 ids for one quota unit), and watch time, shares and the rest
//! through YouTube Analytics `reports.query`, which does not use the Data API quota. One
//! collection of 500 videos costs 10 units for the counts, plus one per 50 videos discovered.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::{NAME, YouTube, explain};
use crate::analytics::{AccountDay, Numbers};
use crate::connectors::{
    AnalyticsCx, ConnectorError, Discovery, ErrorClass, FoundPost, Page, PostNumbers, TrackedRef, google,
};

/// Most ids in one `videos.list` call and in one report filter.
pub const BATCH: usize = 50;
const VIDEO_METRICS: &str =
    "shares,estimatedMinutesWatched,averageViewDuration,averageViewPercentage,engagedViews";

/// A channel's uploads playlist: its id with `UU` in place of `UC`.
fn uploads(channel: &str) -> String {
    match channel.strip_prefix("UC") {
        Some(rest) => format!("UU{rest}"),
        None => channel.to_string(),
    }
}

fn ts(v: &Value) -> Option<i64> {
    v.as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map(|d| d.timestamp())
}

fn day(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0).unwrap_or_default().format("%Y-%m-%d").to_string()
}

/// A report refusal that means the login lacks the analytics permission.
fn permission(e: ConnectorError) -> ConnectorError {
    let m = e.message.to_lowercase();
    if e.class == ErrorClass::Invalid
        && (m.contains("insufficient") || m.contains("forbidden") || m.contains("permission"))
    {
        return ConnectorError::analytics_permission(format!(
            "{NAME} refused the analytics report: {}",
            e.message
        ));
    }
    e
}

pub async fn discover(
    y: &YouTube,
    cx: &AnalyticsCx,
    at: &Discovery,
) -> Result<Page<FoundPost>, ConnectorError> {
    let mut q = vec![
        ("part", "snippet,contentDetails".to_string()),
        ("playlistId", uploads(&cx.account.external_id)),
        ("maxResults", BATCH.to_string()),
    ];
    if let Some(c) = &at.cursor {
        q.push(("pageToken", c.clone()));
    }
    let v = google::send(
        NAME,
        cx.http.get(y.data("playlistItems")).header("authorization", cx.bearer()?).query(&q),
    )
    .await
    .map_err(explain)?;
    let items: Vec<FoundPost> = v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            let id = i["contentDetails"]["videoId"].as_str()?.to_string();
            let published =
                ts(&i["contentDetails"]["videoPublishedAt"]).or_else(|| ts(&i["snippet"]["publishedAt"]))?;
            Some(FoundPost {
                url: Some(format!("https://www.youtube.com/watch?v={id}")),
                external_id: id,
                kind: Some("video".into()),
                text: i["snippet"]["title"].as_str().map(String::from),
                published_at: published,
            })
        })
        .collect();
    // The playlist lists the newest first: past the start of the window there is nothing to find.
    let done = items.iter().any(|p| p.published_at < at.since);
    let next = if done { None } else { v["nextPageToken"].as_str().map(String::from) };
    Ok(Page { items, next })
}

fn count(v: &Value) -> Option<i64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_i64())
}

/// Each video's row of a report, by video id, keyed by column name.
fn report_rows(v: &Value) -> HashMap<String, HashMap<String, Value>> {
    let names: Vec<String> = v["columnHeaders"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|h| h["name"].as_str().map(String::from))
        .collect();
    let mut out = HashMap::new();
    for row in v["rows"].as_array().into_iter().flatten() {
        let Some(cells) = row.as_array() else { continue };
        let map: HashMap<String, Value> = names.iter().cloned().zip(cells.iter().cloned()).collect();
        if let Some(id) = map.get("video").and_then(Value::as_str) {
            out.insert(id.to_string(), map);
        }
    }
    out
}

async fn report(y: &YouTube, cx: &AnalyticsCx, q: &[(&str, String)]) -> Result<Value, ConnectorError> {
    google::send(
        NAME,
        cx.http.get(format!("{}/v2/reports", y.analytics_api)).header("authorization", cx.bearer()?).query(q),
    )
    .await
    .map_err(permission)
}

pub async fn numbers(
    y: &YouTube,
    cx: &AnalyticsCx,
    posts: &[TrackedRef],
) -> Result<Vec<PostNumbers>, ConnectorError> {
    let mut out = vec![];
    for chunk in posts.chunks(BATCH) {
        let ids: Vec<&str> = chunk.iter().map(|p| p.external_id.as_str()).collect();
        let v = google::send(
            NAME,
            cx.http.get(y.data("videos")).header("authorization", cx.bearer()?).query(&[
                ("part", "statistics"),
                ("id", &ids.join(",")),
                ("maxResults", "50"),
            ]),
        )
        .await
        .map_err(explain)?;
        let earliest = chunk.iter().map(|p| p.published_at).min().unwrap_or(cx.now);
        let rows = report_rows(
            &report(
                y,
                cx,
                &[
                    ("ids", "channel==MINE".into()),
                    ("startDate", day(earliest)),
                    ("endDate", day(cx.now)),
                    ("dimensions", "video".into()),
                    ("metrics", VIDEO_METRICS.into()),
                    ("filters", format!("video=={}", ids.join(","))),
                ],
            )
            .await?,
        );
        for item in v["items"].as_array().into_iter().flatten() {
            let Some(id) = item["id"].as_str() else { continue };
            let st = &item["statistics"];
            let mut n = Numbers {
                views: count(&st["viewCount"]),
                reach: None,
                reactions: count(&st["likeCount"]),
                comments: count(&st["commentCount"]),
                shares: None,
                saves: None,
                extra: Default::default(),
            };
            if let Some(r) = rows.get(id) {
                n.shares = r.get("shares").and_then(Value::as_i64);
                for (from, to) in [
                    ("estimatedMinutesWatched", "watch_time_min"),
                    ("averageViewDuration", "avg_view_duration_s"),
                    ("averageViewPercentage", "avg_view_percentage"),
                    ("engagedViews", "engaged_views"),
                ] {
                    if let Some(x) = r.get(from).filter(|x| x.is_number()) {
                        n.extra.insert(to.into(), x.clone());
                    }
                }
            }
            // A video missing from the report (its data is a day or two behind) keeps those numbers
            // absent rather than 0.
            out.push(PostNumbers { external_id: id.into(), numbers: n, partial: false });
        }
    }
    Ok(out)
}

pub async fn channel_days(
    y: &YouTube,
    cx: &AnalyticsCx,
    from_day: &str,
    to_day: &str,
) -> Result<Vec<AccountDay>, ConnectorError> {
    let v = report(
        y,
        cx,
        &[
            ("ids", "channel==MINE".into()),
            ("startDate", from_day.into()),
            ("endDate", to_day.into()),
            ("dimensions", "day".into()),
            ("metrics", "views,subscribersGained,subscribersLost".into()),
            ("sort", "day".into()),
        ],
    )
    .await?;
    let names: Vec<&str> =
        v["columnHeaders"].as_array().into_iter().flatten().filter_map(|h| h["name"].as_str()).collect();
    let col =
        |row: &[Value], name: &str| names.iter().position(|n| *n == name).and_then(|i| row.get(i)).cloned();
    let mut days: Vec<AccountDay> = v["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let r = r.as_array()?;
            Some(AccountDay {
                day: col(r, "day")?.as_str()?.to_string(),
                views: col(r, "views").and_then(|x| x.as_i64()),
                followers_gained: col(r, "subscribersGained").and_then(|x| x.as_i64()),
                followers_lost: col(r, "subscribersLost").and_then(|x| x.as_i64()),
                ..Default::default()
            })
        })
        .collect();
    let ch = google::send(
        NAME,
        cx.http
            .get(y.data("channels"))
            .header("authorization", cx.bearer()?)
            .query(&[("part", "statistics"), ("id", cx.account.external_id.as_str())]),
    )
    .await
    .map_err(explain)?;
    let stats = &ch["items"][0]["statistics"];
    if stats["hiddenSubscriberCount"] != json!(true)
        && let Some(subs) = count(&stats["subscriberCount"])
    {
        match days.iter_mut().find(|d| d.day == to_day) {
            Some(d) => d.followers = Some(subs),
            None => days.push(AccountDay { day: to_day.into(), followers: Some(subs), ..Default::default() }),
        }
    }
    Ok(days)
}
