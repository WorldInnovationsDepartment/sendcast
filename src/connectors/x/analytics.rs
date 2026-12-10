//! X analytics (design §4): the account's own posts through its timeline, their numbers through
//! the batched lookup, and the follower count. X charges for every read, so collection is opt-in
//! and each post is read at most once at discovery and six times after.

use serde_json::{Value, json};

use super::{NAME, X, post_url, send};
use crate::analytics::{AccountDay, Numbers};
use crate::connectors::{
    AnalyticsCx, ConnectorError, CostEstimate, Discovery, ErrorClass, FoundPost, Page, PostNumbers,
    TrackedRef,
};

/// X's published pay-per-use rates, in US dollars per resource returned, and when they were read
/// (https://docs.x.com/x-api/getting-started/pricing). A post read again the same UTC day is not
/// charged again; reads of an app owner's own timeline cost less, which the estimate leaves out.
pub const POST_READ_USD: f64 = 0.005;
pub const USER_READ_USD: f64 = 0.010;
pub const RATES_CHECKED: &str = "2026-12-10";
/// Reads of one post over its life: discovery plus six checks.
pub const READS_PER_POST: i64 = 7;
/// Private and organic numbers are given only for posts younger than this.
pub const PRIVATE_SECS: i64 = 30 * 86_400;
/// Most ids in one lookup.
pub const BATCH: usize = 100;

/// The monthly cost of collecting an account that publishes `posts_per_month` posts.
pub fn cost(posts_per_month: i64) -> CostEstimate {
    let post_reads = posts_per_month * READS_PER_POST;
    let user_reads = 30;
    let usd = post_reads as f64 * POST_READ_USD + user_reads as f64 * USER_READ_USD;
    CostEstimate {
        posts_per_month,
        reads_per_month: post_reads + user_reads,
        usd_per_month: (usd * 100.0).round() / 100.0,
        rate: format!(
            "estimate at X's published rate on {RATES_CHECKED}: ${POST_READ_USD} per post read, ${USER_READ_USD} per user read"
        ),
    }
}

fn ts(v: &Value) -> Option<i64> {
    v.as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map(|d| d.timestamp())
}

/// Replies and reposts are not the account's own posts.
fn own_post(t: &Value) -> bool {
    t["in_reply_to_user_id"].is_null()
        && !t["referenced_tweets"]
            .as_array()
            .is_some_and(|r| r.iter().any(|x| x["type"] == "replied_to" || x["type"] == "retweeted"))
}

pub async fn discover(x: &X, cx: &AnalyticsCx, at: &Discovery) -> Result<Page<FoundPost>, ConnectorError> {
    let since = chrono::DateTime::from_timestamp(at.since, 0)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let mut q: Vec<(&str, String)> = vec![
        ("exclude", "replies,retweets".into()),
        ("max_results", "100".into()),
        ("tweet.fields", "created_at,in_reply_to_user_id,referenced_tweets".into()),
        ("start_time", since),
    ];
    if let Some(id) = &at.newest_known {
        q.push(("since_id", id.clone()));
    }
    if let Some(c) = &at.cursor {
        q.push(("pagination_token", c.clone()));
    }
    let v = send(
        cx.http
            .get(x.url(&format!("users/{}/tweets", cx.account.external_id)))
            .query(&q)
            .header("authorization", cx.bearer()?),
    )
    .await?;
    let items = v["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|t| own_post(t))
                .filter_map(|t| {
                    let id = t["id"].as_str()?.to_string();
                    Some(FoundPost {
                        url: Some(post_url(cx.account.handle.as_deref(), &id)),
                        external_id: id,
                        kind: Some("post".into()),
                        text: t["text"].as_str().map(String::from),
                        published_at: ts(&t["created_at"])?,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Page { items, next: v["meta"]["next_token"].as_str().map(String::from) })
}

fn numbers_of(t: &Value) -> Numbers {
    let p = &t["public_metrics"];
    let n = |v: &Value| v.as_i64();
    let mut out = Numbers {
        views: n(&p["impression_count"]),
        reach: None,
        reactions: n(&p["like_count"]),
        comments: n(&p["reply_count"]),
        shares: match (n(&p["retweet_count"]), n(&p["quote_count"])) {
            (None, None) => None,
            (r, q) => Some(r.unwrap_or(0) + q.unwrap_or(0)),
        },
        saves: n(&p["bookmark_count"]),
        extra: Default::default(),
    };
    if let Some(q) = n(&p["quote_count"]) {
        out.extra.insert("quotes".into(), json!(q));
    }
    let private = &t["non_public_metrics"];
    for (from, to) in [
        ("user_profile_clicks", "profile_clicks"),
        ("url_link_clicks", "link_clicks"),
        ("engagements", "engagements"),
    ] {
        if let Some(v) = n(&private[from]) {
            out.extra.insert(to.into(), json!(v));
        }
    }
    if let Some(v) = n(&t["organic_metrics"]["impression_count"]) {
        out.extra.insert("organic_impressions".into(), json!(v));
    }
    out
}

async fn lookup(x: &X, cx: &AnalyticsCx, ids: &[&str], private: bool) -> Result<Value, ConnectorError> {
    let fields = if private { "public_metrics,non_public_metrics,organic_metrics" } else { "public_metrics" };
    send(
        cx.http
            .get(x.url("tweets"))
            .query(&[("ids", ids.join(",")), ("tweet.fields", fields.to_string())])
            .header("authorization", cx.bearer()?),
    )
    .await
}

/// Whether X refused the private fields rather than the request (a field X will not give this
/// app or this post, such as metrics past 30 days).
fn private_refused(e: &ConnectorError) -> bool {
    e.class == ErrorClass::Invalid
        && ["non_public_metrics", "organic_metrics", "field-authorization", "not authorized"]
            .iter()
            .any(|k| e.message.contains(k))
}

pub async fn numbers(
    x: &X,
    cx: &AnalyticsCx,
    posts: &[TrackedRef],
) -> Result<Vec<PostNumbers>, ConnectorError> {
    let (recent, old): (Vec<&TrackedRef>, Vec<&TrackedRef>) =
        posts.iter().partition(|p| cx.now - p.published_at < PRIVATE_SECS);
    let mut out = vec![];
    for (group, private) in [(recent, true), (old, false)] {
        for chunk in group.chunks(BATCH) {
            let ids: Vec<&str> = chunk.iter().map(|p| p.external_id.as_str()).collect();
            let v = match lookup(x, cx, &ids, private).await {
                Err(e) if private && private_refused(&e) => lookup(x, cx, &ids, false).await?,
                other => other?,
            };
            for t in v["data"].as_array().into_iter().flatten() {
                if let Some(id) = t["id"].as_str() {
                    out.push(PostNumbers { external_id: id.into(), numbers: numbers_of(t), partial: false });
                }
            }
        }
    }
    Ok(out)
}

pub async fn followers(x: &X, cx: &AnalyticsCx, day: &str) -> Result<Vec<AccountDay>, ConnectorError> {
    let v = send(
        cx.http
            .get(x.url("users/me"))
            .query(&[("user.fields", "public_metrics")])
            .header("authorization", cx.bearer()?),
    )
    .await?;
    let followers = v["data"]["public_metrics"]["followers_count"]
        .as_i64()
        .ok_or_else(|| ConnectorError::unknown(format!("{NAME}'s answer had no follower count")))?;
    Ok(vec![AccountDay { day: day.into(), followers: Some(followers), ..Default::default() }])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_estimate_for_30_posts_a_month() {
        let c = cost(30);
        assert_eq!(c.reads_per_month, 30 * 7 + 30);
        assert_eq!(c.usd_per_month, 1.35);
        assert!(c.rate.contains("2026-12-10"), "{}", c.rate);
        assert_eq!(cost(0).usd_per_month, 0.3);
    }
}
