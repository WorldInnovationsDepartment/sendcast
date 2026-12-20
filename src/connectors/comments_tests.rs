//! Comments of X, LinkedIn (member and Page) and YouTube against stand-ins of their APIs.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::testing::{Reply, Standin};

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn account(external_id: &str, handle: Option<&str>, settings: Value) -> AccountView {
    AccountView {
        id: "acc_1".into(),
        external_id: external_id.into(),
        name: "Danylo".into(),
        handle: handle.map(String::from),
        settings,
    }
}

fn cx(account: AccountView, post_id: &str, post_progress: Value, text: &str) -> CommentCx {
    CommentCx {
        http: http_client(),
        account,
        secret: json!({"access_token": "tok"}),
        app: None,
        post_id: post_id.into(),
        post_url: None,
        post_progress,
        options: json!({}),
        text: text.into(),
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

fn content(options: Value) -> TargetContent {
    TargetContent {
        target_id: "tgt_1".into(),
        parts: vec![Part { text: "post".into(), media: vec![] }],
        options,
        publish_at: None,
        utc_offset_secs: 0,
    }
}

fn codes(p: &[Problem]) -> Vec<&str> {
    p.iter().map(|p| p.code.as_str()).collect()
}

// ---------------------------------------------------------------------------------------------
// X

#[tokio::test]
async fn x_replies_to_the_last_part_of_the_thread() {
    let s = Standin::start().await;
    s.on("POST", "/2/tweets", |_| Reply::json(201, json!({"data": {"id": "1999", "text": "..."}})));
    let x = x::X::new(&s.base, &s.base);
    let progress = json!({"parts": [{"id": "1901", "url": "u1"}, {"id": "1902", "url": "u2"}]});
    let mut c = cx(
        account("1500", Some("danylo"), json!({})),
        "1901",
        progress,
        "Full story: https://site.example/a",
    );
    let out = x.comment(&mut c).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published { id: "1999".into(), url: Some("https://x.com/danylo/status/1999".into()) }
    );
    let call = &s.calls("POST", "/2/tweets")[0];
    assert_eq!(call.json()["reply"]["in_reply_to_tweet_id"], "1902");
    assert_eq!(call.json()["text"], "Full story: https://site.example/a");
    assert_eq!(call.headers["authorization"], "Bearer tok");
    assert_eq!(c.progress["sending"], true);
}

#[tokio::test]
async fn x_reply_without_thread_progress_goes_under_the_post() {
    let s = Standin::start().await;
    s.on("POST", "/2/tweets", |_| Reply::json(201, json!({"data": {"id": "2"}})));
    let mut c = cx(account("1500", None, json!({})), "1901", json!({}), "hi");
    x::X::new(&s.base, &s.base).comment(&mut c).await.unwrap();
    assert_eq!(s.calls("POST", "/2/tweets")[0].json()["reply"]["in_reply_to_tweet_id"], "1901");
}

#[tokio::test]
async fn x_rate_limit_is_temporary_with_the_wait() {
    let s = Standin::start().await;
    s.on("POST", "/2/tweets", |_| {
        Reply::json(429, json!({"title": "Too Many Requests"})).header("retry-after", "90")
    });
    let mut c = cx(account("1500", None, json!({})), "1901", json!({}), "hi");
    let e = x::X::new(&s.base, &s.base).comment(&mut c).await.unwrap_err();
    assert_eq!((e.class, e.retry_after, e.maybe_sent), (ErrorClass::Temporary, Some(90), false));
}

#[test]
fn x_counts_a_reply_like_a_post_and_warns_about_the_link_price() {
    let x = x::X::default();
    let acc = account("1", None, json!({"long_posts": true}));
    assert_eq!(x.count_comment("hi", &acc).limit, x::count::LONG_MAX);
    assert_eq!(x.count_comment("hi", &account("1", None, json!({}))).limit, x::count::MAX);
    let (problems, warnings) = x.check_comment(&acc, &content(json!({})), "see https://site.example/a");
    assert!(problems.is_empty());
    assert_eq!(codes(&warnings), ["x_link_price"]);
    assert_eq!(warnings[0].path.as_deref(), Some("comment.text"));
    assert_eq!(x.comments().unwrap().counting, Counting::XWeighted);
}

// ---------------------------------------------------------------------------------------------
// LinkedIn

const SHARE: &str = "urn:li:share:7000";
const ENCODED: &str = "urn%3Ali%3Ashare%3A7000";

fn linkedin_comments(s: &Standin) {
    s.on("POST", "/rest/socialActions/{}/comments", |r| {
        let object = r.json()["object"].as_str().unwrap_or_default().to_string();
        Reply::json(
            201,
            json!({
                "id": "6643",
                "commentUrn": format!("urn:li:comment:({object},6643)"),
                "object": object,
                "actor": r.json()["actor"],
                "message": r.json()["message"],
            }),
        )
        .header("x-restli-id", "6643")
    });
}

#[tokio::test]
async fn linkedin_comments_as_the_member() {
    let s = Standin::start().await;
    linkedin_comments(&s);
    let li = linkedin::LinkedIn::new(&s.base, &s.base);
    let mut c = cx(account("abc", None, json!({})), SHARE, json!({}), "Read more: https://site.example/a");
    let out = li.comment(&mut c).await.unwrap();
    let call = &s.calls("POST", "/rest/socialActions/{}/comments")[0];
    assert_eq!(call.path, format!("/rest/socialActions/{ENCODED}/comments"));
    assert_eq!(
        call.json(),
        json!({"actor": "urn:li:person:abc", "object": SHARE, "message": {"text": "Read more: https://site.example/a"}})
    );
    assert_eq!(call.headers["authorization"], "Bearer tok");
    assert!(call.headers.contains_key("linkedin-version"));
    let Outcome::Published { id, url } = out else { panic!("{out:?}") };
    assert_eq!(id, "urn:li:comment:(urn:li:share:7000,6643)");
    assert_eq!(
        url.unwrap(),
        "https://www.linkedin.com/feed/update/urn:li:share:7000/?commentUrn=urn%3Ali%3Acomment%3A%28urn%3Ali%3Ashare%3A7000%2C6643%29"
    );
}

#[tokio::test]
async fn linkedin_page_comments_as_the_organization() {
    let s = Standin::start().await;
    linkedin_comments(&s);
    let page = linkedin_page::LinkedInPage::new(&s.base, &s.base);
    let mut c = cx(account("12345", Some("acme"), json!({})), SHARE, json!({}), "Hi");
    page.comment(&mut c).await.unwrap();
    assert_eq!(
        s.calls("POST", "/rest/socialActions/{}/comments")[0].json()["actor"],
        "urn:li:organization:12345"
    );
}

#[tokio::test]
async fn linkedin_refusal_names_the_product_to_add() {
    let s = Standin::start().await;
    s.on("POST", "/rest/socialActions/{}/comments", |_| {
        Reply::json(
            403,
            json!({"status": 403, "message": "Not enough permissions to access: partnerApiSocialActions"}),
        )
    });
    let mut c = cx(account("abc", None, json!({})), SHARE, json!({}), "Hi");
    let e = linkedin::LinkedIn::new(&s.base, &s.base).comment(&mut c).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.hint.unwrap().contains("Community Management API"));
}

#[test]
fn linkedin_comments_need_the_comment_permission() {
    let li = linkedin::LinkedIn::default();
    let without = account("abc", None, json!({"granted": "openid profile w_member_social"}));
    let (p, _) = li.check_comment(&without, &content(json!({})), "hi");
    assert_eq!(codes(&p), ["linkedin_comment_permission"]);
    assert!(p[0].hint.as_ref().unwrap().contains(linkedin::COMMENTS_VAR));
    let with =
        account("abc", None, json!({"granted": "openid profile w_member_social w_member_social_feed"}));
    assert!(li.check_comment(&with, &content(json!({})), "hi").0.is_empty());
    let page = linkedin_page::LinkedInPage::default();
    let org = account("1", None, json!({"granted": "rw_organization_admin w_organization_social"}));
    assert_eq!(
        codes(&page.check_comment(&org, &content(json!({})), "hi").0),
        ["linkedin_comment_permission"]
    );
    assert_eq!(li.comments().unwrap().max, 1250);
}

#[test]
fn linkedin_logins_ask_for_the_comment_permission_only_when_enabled() {
    let off = linkedin::LinkedIn::new("https://www", "https://api").with_comments(false);
    let on = linkedin::LinkedIn::new("https://www", "https://api").with_comments(true);
    let keys = AppKeys { client_id: "c".into(), client_secret: "s".into() };
    let url = |l: &linkedin::LinkedIn| l.authorize_url(&keys, "https://me/cb", "st", "ch").unwrap();
    assert!(!url(&off).contains("w_member_social_feed"));
    assert!(url(&on).contains("w_member_social_feed"));
    let page = linkedin_page::LinkedInPage::new("https://www", "https://api").with_comments(true);
    assert!(
        page.authorize_url(&keys, "https://me/cb", "st", "ch")
            .unwrap()
            .contains("w_organization_social_feed")
    );
}

// ---------------------------------------------------------------------------------------------
// YouTube

fn youtube(s: &Standin, processing: &'static str) {
    s.on("GET", "/youtube/v3/videos", move |_| {
        Reply::ok(json!({"items": [{"id": "vid1", "processingDetails": {"processingStatus": processing}}]}))
    });
    s.on("POST", "/youtube/v3/commentThreads", |r| {
        Reply::ok(json!({"id": "Ugx1", "snippet": r.json()["snippet"]}))
    });
}

#[tokio::test]
async fn youtube_comments_once_the_video_is_processed() {
    let s = Standin::start().await;
    youtube(&s, "succeeded");
    let yt = youtube::YouTube::new(&s.base, google::PIECE_UNIT);
    let mut c =
        cx(account("UC1", None, json!({})), "vid1", json!({}), "Chapters and links: https://site.example/a");
    let out = yt.comment(&mut c).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "Ugx1".into(),
            url: Some("https://www.youtube.com/watch?v=vid1&lc=Ugx1".into())
        }
    );
    let call = &s.calls("POST", "/youtube/v3/commentThreads")[0];
    assert_eq!(call.query["part"], "snippet");
    assert_eq!(
        call.json(),
        json!({"snippet": {"videoId": "vid1", "topLevelComment": {"snippet": {"textOriginal": "Chapters and links: https://site.example/a"}}}})
    );
}

#[tokio::test]
async fn youtube_waits_while_the_video_is_processing() {
    let s = Standin::start().await;
    youtube(&s, "processing");
    let yt = youtube::YouTube::new(&s.base, google::PIECE_UNIT);
    let mut c = cx(account("UC1", None, json!({})), "vid1", json!({}), "hi");
    assert_eq!(yt.comment(&mut c).await.unwrap(), Outcome::Processing { poll_after_secs: 60 });
    assert!(s.calls("POST", "/youtube/v3/commentThreads").is_empty());
}

#[tokio::test]
async fn youtube_comments_turned_off_fail_with_the_setting_to_change() {
    let s = Standin::start().await;
    youtube(&s, "succeeded");
    s.on("POST", "/youtube/v3/commentThreads", |_| {
        Reply::json(
            403,
            json!({"error": {"code": 403, "message": "The video has disabled comments.", "errors": [{"reason": "commentsDisabled"}]}}),
        )
    });
    let mut c = cx(account("UC1", None, json!({})), "vid1", json!({}), "hi");
    let e = youtube::YouTube::new(&s.base, google::PIECE_UNIT).comment(&mut c).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.hint.unwrap().contains("YouTube Studio"));
}

#[test]
fn youtube_refuses_comments_on_videos_made_for_kids_or_private() {
    let yt = youtube::YouTube::default();
    let acc = account("UC1", None, json!({}));
    let check = |o: Value| yt.check_comment(&acc, &content(o), "hi").0;
    assert!(check(json!({"title": "t"})).is_empty());
    assert!(check(json!({"title": "t", "privacy": "unlisted"})).is_empty());
    assert_eq!(codes(&check(json!({"made_for_kids": true}))), ["youtube_comment_made_for_kids"]);
    assert_eq!(codes(&check(json!({"privacy": "private"}))), ["youtube_comment_private"]);
    assert_eq!(yt.comments().unwrap().max, 10_000);
}

#[test]
fn connectors_that_take_comments_say_so_and_the_others_do_not() {
    let r = Registry::builtin();
    let mut with: Vec<String> =
        r.all().iter().filter(|c| c.comments().is_some()).map(|c| c.descriptor().id).collect();
    with.sort();
    assert_eq!(with, ["linkedin", "linkedin_page", "x", "youtube"]);
}
