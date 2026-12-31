//! Comments end to end with the fake connector against its local stand-in: saving, validation,
//! waiting for linked posts, posting, retries and recovery.

use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::config::Config;
use crate::connectors::{Registry, fake::Fake};
use crate::core::posts::{self, Mode, PostInput, State, TargetInput};
use crate::core::time::ManualClock;
use crate::scheduler::Scheduler;
use crate::testing::{Pages, Reply, Standin, T0, connect_fake, fake_platform, manual_clock, test_app_with};

async fn setup() -> (Arc<App>, tempfile::TempDir, Standin, Arc<Scheduler>) {
    let platform = fake_platform().await;
    let (app, dir) = test_app_with(&platform.base).await;
    accounts::save_app_keys(&app, "fake", "client", "secret").unwrap();
    let sched = Scheduler::new(app.clone());
    (app, dir, platform, sched)
}

fn with_comment(accounts: &[&String], text: &str, on: &str, comment: &str) -> PostInput {
    PostInput {
        text: text.into(),
        accounts: accounts.iter().map(|a| a.to_string()).collect(),
        targets: vec![TargetInput {
            account: on.to_string(),
            parts: None,
            options: None,
            comment: Some(CommentInput { text: comment.into() }),
        }],
        ..Default::default()
    }
}

fn target_of(app: &App, post: &str, account: &str) -> posts::Target {
    posts::get(app, post).unwrap().targets.into_iter().find(|t| t.account_id == account).unwrap()
}

fn comment_of(app: &App, post: &str, account: &str) -> CommentView {
    target_of(app, post, account).comment.expect("the target has a comment")
}

/// Move one target's time `secs` later (it publishes after the others).
fn delay(app: &App, post: &str, account: &str, secs: i64) {
    app.store
        .write(|tx| {
            tx.execute(
                "UPDATE targets SET due_at = due_at + ?3 WHERE post_id = ?1 AND account_id = ?2",
                params![post, account, secs],
            )?;
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn a_comment_is_posted_under_its_post_after_it_is_published() {
    let (app, _d, platform, sched) = setup().await;
    let a = connect_fake(&app, "a").await;
    let post = posts::save(&app, None, &with_comment(&[&a], "Hello", &a, "First!"), Mode::Now)
        .await
        .unwrap()
        .post
        .id;
    assert_eq!(comment_of(&app, &post, &a).state, CommentState::Waiting);
    sched.step().await;
    assert_eq!(target_of(&app, &post, &a).state, State::Published);
    sched.step().await; // promoted and posted
    let c = comment_of(&app, &post, &a);
    assert_eq!(c.state, CommentState::Posted, "{:?}", c.reason);
    assert_eq!(c.url.as_deref(), Some("https://fake.example/p1#c1"));
    assert_eq!(c.result_id.as_deref(), Some("c1"));
    assert!(c.posted_at.is_some());
    let calls = platform.calls("POST", "/posts/p1/comments");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].json()["text"], "First!");
    assert_eq!(calls[0].headers["authorization"], "Bearer at-a");
    sched.step().await;
    assert_eq!(platform.calls("POST", "/posts/{}/comments").len(), 1, "posted once");
}

#[tokio::test]
async fn a_comment_waits_for_the_linked_post_and_uses_its_address() {
    let (app, _d, platform, sched) = setup().await;
    let (a, b) = (connect_fake(&app, "a").await, connect_fake(&app, "b").await);
    let input = with_comment(&[&a, &b], "Hello", &a, &format!("Full story: {{link:{b}}}"));
    let post = posts::save(&app, None, &input, Mode::Now).await.unwrap().post.id;
    delay(&app, &post, &b, 600);
    sched.step().await;
    sched.step().await;
    assert_eq!(target_of(&app, &post, &a).state, State::Published);
    let c = comment_of(&app, &post, &a);
    assert_eq!(c.state, CommentState::Waiting);
    assert_eq!(c.reason.as_deref(), Some("Waiting for Fake b (scheduled)"));
    assert!(platform.calls("POST", "/posts/{}/comments").is_empty());

    manual_clock(&app).advance(600);
    sched.step().await; // b publishes
    let b_url = target_of(&app, &post, &b).url.unwrap();
    sched.step().await;
    let c = comment_of(&app, &post, &a);
    assert_eq!(c.state, CommentState::Posted, "{:?}", c.reason);
    let calls = platform.calls("POST", "/posts/{}/comments");
    assert_eq!(calls[0].json()["text"], format!("Full story: {b_url}"));
    assert_eq!(calls[0].path, format!("/posts/{}/comments", target_of(&app, &post, &a).result_id.unwrap()));
}

#[tokio::test]
async fn a_failed_linked_post_keeps_the_comment_waiting_and_a_cancelled_one_cancels_it() {
    let (app, _d, _platform, sched) = setup().await;
    let (a, b) = (connect_fake(&app, "a").await, connect_fake(&app, "b").await);
    let input = with_comment(&[&a, &b], "Hello", &a, &format!("See {{link:{b}}}"));
    let post = posts::save(&app, None, &input, Mode::Now).await.unwrap().post.id;
    delay(&app, &post, &b, 600);
    sched.step().await;
    let tb = target_of(&app, &post, &b);
    app.store
        .write(|tx| {
            Ok(tx.execute("UPDATE targets SET state = 'failed', due_at = NULL WHERE id = ?1", [&tb.id])?)
        })
        .unwrap();
    sched.step().await;
    let c = comment_of(&app, &post, &a);
    assert_eq!(c.state, CommentState::Waiting);
    assert!(c.reason.as_ref().unwrap().contains("failed; retry it"), "{:?}", c.reason);

    posts::cancel_target(&app, &tb.id).unwrap();
    sched.step().await;
    let c = comment_of(&app, &post, &a);
    assert_eq!(c.state, CommentState::Cancelled);
    assert_eq!(c.reason.as_deref(), Some("Fake b was cancelled, so its link is unknown"));
}

#[tokio::test]
async fn a_refused_comment_fails_without_touching_its_target_and_can_be_retried() {
    let (app, _d, platform, sched) = setup().await;
    platform.on("POST", "/posts/{}/comments", |_| Reply::json(400, json!({"error": "comments are closed"})));
    let a = connect_fake(&app, "a").await;
    let post =
        posts::save(&app, None, &with_comment(&[&a], "Hi", &a, "Hey"), Mode::Now).await.unwrap().post.id;
    sched.step().await;
    sched.step().await;
    let t = target_of(&app, &post, &a);
    assert_eq!(t.state, State::Published);
    let c = t.comment.unwrap();
    assert_eq!(c.state, CommentState::Failed);
    assert!(c.reason.as_ref().unwrap().contains("comments are closed"), "{:?}", c.reason);

    let e = retry(&app, "tgt_none").unwrap_err();
    assert_eq!(e.errors[0].code, "unknown_comment");
    platform.on("POST", "/posts/{}/comments", |_| {
        Reply::json(201, json!({"id": "c9", "url": "https://fake.example/c9"}))
    });
    let p = retry(&app, &t.id).unwrap();
    assert_eq!(p.targets[0].comment.as_ref().unwrap().state, CommentState::Waiting);
    sched.step().await;
    let c = comment_of(&app, &post, &a);
    assert_eq!((c.state, c.attempts), (CommentState::Posted, 1));
    let e = retry(&app, &t.id).unwrap_err();
    assert_eq!(e.errors[0].code, "comment_not_retryable");
}

#[tokio::test]
async fn a_rate_limited_comment_waits_as_asked() {
    let (app, _d, platform, sched) = setup().await;
    platform.on_seq(
        "POST",
        "/posts/{}/comments",
        vec![
            Reply::json(429, json!({})).header("retry-after", "120"),
            Reply::json(201, json!({"id": "c1", "url": "u"})),
        ],
    );
    let a = connect_fake(&app, "a").await;
    let post =
        posts::save(&app, None, &with_comment(&[&a], "Hi", &a, "Hey"), Mode::Now).await.unwrap().post.id;
    sched.step().await;
    sched.step().await;
    let c = comment_of(&app, &post, &a);
    assert_eq!(c.state, CommentState::Scheduled);
    assert_eq!(c.due_at.as_deref(), Some(to_rfc3339(T0 + 120).as_str()));
    manual_clock(&app).advance(120);
    sched.step().await;
    assert_eq!(comment_of(&app, &post, &a).state, CommentState::Posted);
}

#[tokio::test]
async fn refused_credentials_refresh_once_then_need_reconnecting() {
    let (app, _d, platform, sched) = setup().await;
    platform.on_seq(
        "POST",
        "/posts/{}/comments",
        vec![Reply::json(401, json!({})), Reply::json(201, json!({"id": "c1", "url": "u"}))],
    );
    let a = connect_fake(&app, "a").await;
    let post =
        posts::save(&app, None, &with_comment(&[&a], "Hi", &a, "Hey"), Mode::Now).await.unwrap().post.id;
    sched.step().await;
    sched.step().await;
    assert_eq!(comment_of(&app, &post, &a).state, CommentState::Posted);
    assert_eq!(platform.calls("POST", "/oauth/token").len(), 1);

    platform.on("POST", "/posts/{}/comments", |_| Reply::json(401, json!({})));
    platform.on("POST", "/oauth/token", |_| Reply::json(400, json!({"error": "invalid_grant"})));
    let b = connect_fake(&app, "b").await;
    let post =
        posts::save(&app, None, &with_comment(&[&b], "Hi", &b, "Hey"), Mode::Now).await.unwrap().post.id;
    sched.step().await;
    sched.step().await;
    let c = comment_of(&app, &post, &b);
    assert_eq!(c.state, CommentState::NeedsAttention);
    assert!(c.reason.unwrap().contains("reconnecting"));
    assert_eq!(accounts::get(&app, &b).unwrap().state, accounts::Health::ReconnectRequired);
    assert_eq!(target_of(&app, &post, &b).state, State::Published);
}

#[tokio::test]
async fn a_comment_interrupted_after_sending_needs_attention_and_one_before_is_posted() {
    let (app, _d, platform, sched) = setup().await;
    let (a, b) = (connect_fake(&app, "a").await, connect_fake(&app, "b").await);
    let pa = posts::save(&app, None, &with_comment(&[&a], "Hi", &a, "A"), Mode::Now).await.unwrap().post.id;
    let pb = posts::save(&app, None, &with_comment(&[&b], "Hi", &b, "B"), Mode::Now).await.unwrap().post.id;
    sched.step().await;
    // Both comments were claimed by a process that stopped; only A's request had gone out.
    let stop = |target: &str, progress: &str| {
        app.store
            .write(|tx| {
                tx.execute(
                    "UPDATE comments SET state = 'posting', claimed_by = 'gone', claimed_at = ?2, attempts = 1, progress = ?3
                     WHERE target_id = ?1",
                    params![target, T0, progress],
                )?;
                Ok(())
            })
            .unwrap()
    };
    stop(&target_of(&app, &pa, &a).id, r#"{"sending":true}"#);
    stop(&target_of(&app, &pb, &b).id, "{}");
    manual_clock(&app).advance(LEASE_SECS + 1);
    sched.step().await;
    let ca = comment_of(&app, &pa, &a);
    assert_eq!(ca.state, CommentState::NeedsAttention);
    assert!(ca.reason.unwrap().contains("check the post before retrying"));
    assert_eq!(comment_of(&app, &pb, &b).state, CommentState::Posted);
    assert_eq!(platform.calls("POST", "/posts/{}/comments").len(), 1);
}

#[tokio::test]
async fn a_failed_request_clears_sending_so_a_retry_may_post() {
    let (app, _d, platform, sched) = setup().await;
    platform.on("POST", "/posts/{}/comments", |_| Reply::json(500, json!({})));
    let a = connect_fake(&app, "a").await;
    let post =
        posts::save(&app, None, &with_comment(&[&a], "Hi", &a, "Hey"), Mode::Now).await.unwrap().post.id;
    sched.step().await;
    sched.step().await;
    let progress: String = app
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT progress FROM comments WHERE target_id = ?1",
                [target_of(&app, &post, &a).id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(progress, "{}");
    assert_eq!(comment_of(&app, &post, &a).state, CommentState::Scheduled);
}

#[tokio::test]
async fn the_comment_is_saved_edited_removed_and_locked_with_its_target() {
    let (app, _d, _platform, sched) = setup().await;
    let a = connect_fake(&app, "a").await;
    let s = posts::save(&app, None, &with_comment(&[&a], "Hi", &a, "One"), Mode::Draft(None)).await.unwrap();
    assert_eq!(s.post.targets[0].comment.as_ref().unwrap().text, "One");
    let s = posts::save(&app, Some(&s.post.id), &with_comment(&[&a], "Hi", &a, "Two"), Mode::Draft(None))
        .await
        .unwrap();
    assert_eq!(s.post.targets[0].comment.as_ref().unwrap().text, "Two");
    let plain = PostInput { text: "Hi".into(), accounts: vec![a.clone()], ..Default::default() };
    let s = posts::save(&app, Some(&s.post.id), &plain, Mode::Draft(None)).await.unwrap();
    assert!(s.post.targets[0].comment.is_none());

    let s = posts::save(&app, Some(&s.post.id), &with_comment(&[&a], "Hi", &a, "Three"), Mode::Now)
        .await
        .unwrap();
    sched.step().await;
    sched.step().await;
    let e = posts::save(&app, Some(&s.post.id), &with_comment(&[&a], "Hi", &a, "Changed"), Mode::Now)
        .await
        .unwrap_err();
    assert_eq!(e.errors[0].code, "comment_not_editable");
    // The same comment again is not a change.
    posts::save(&app, Some(&s.post.id), &with_comment(&[&a], "Hi", &a, "Three"), Mode::Draft(None))
        .await
        .unwrap();
    assert_eq!(comment_of(&app, &s.post.id, &a).state, CommentState::Posted);
}

#[tokio::test]
async fn validation_checks_comments() {
    let platform = fake_platform().await;
    let dir = tempfile::tempdir().unwrap();
    let app = App::open_with(
        Config::for_dir(dir.path()),
        Registry::with(vec![Arc::new(Fake::new(&platform.base)), Arc::new(Pages::new(1, &platform.base))]),
        Arc::new(ManualClock::at(T0)),
    )
    .unwrap();
    let (a, b, c) =
        (connect_fake(&app, "a").await, connect_fake(&app, "b").await, connect_fake(&app, "c").await);
    let page = accounts::save_new(
        &app,
        "pages",
        vec![crate::connectors::NewAccount {
            external_id: "p1".into(),
            name: "Page".into(),
            handle: None,
            picture: None,
            secret: json!({"access_token": "t"}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }],
    )
    .unwrap()
    .remove(0)
    .id;
    let codes = |r: &[crate::core::validation::TargetReport], acc: &str| -> Vec<(String, String)> {
        r.iter()
            .find(|t| t.account_id == acc)
            .unwrap()
            .problems
            .iter()
            .map(|p| (p.code.clone(), p.path.clone().unwrap_or_default()))
            .collect()
    };
    let check = |on: String, text: String| {
        let input = with_comment(&[&a, &b, &c, &page], "Hi", &on, &text);
        let app = app.clone();
        async move { posts::validate(&app, &input, None).await.unwrap() }
    };

    let r = check(page.clone(), "Nice".into()).await;
    let c = codes(&r, &page);
    assert_eq!(c[0], ("comments_not_supported".into(), format!("targets[{page}].comment")));
    let hint = r.iter().find(|t| t.account_id == page).unwrap().problems[0].hint.clone().unwrap();
    assert!(hint.contains("Fake"), "{hint}");

    let r = check(a.clone(), "  ".into()).await;
    assert_eq!(codes(&r, &a)[0], ("comment_empty".into(), format!("targets[{a}].comment.text")));

    let r = check(a.clone(), "x".repeat(201)).await;
    assert_eq!(codes(&r, &a)[0].0, "comment_too_long");

    let r = check(a.clone(), format!("{{link:{a}}} {{link:fake}} {{link:nope}}")).await;
    let found: Vec<String> =
        codes(&r, &a).into_iter().map(|c| c.0).filter(|c| c.starts_with("comment_link")).collect();
    assert_eq!(found, vec!["comment_link_to_itself", "comment_link_ambiguous", "comment_link_unknown"]);

    let r = check(a.clone(), "See {link: fake}".into()).await;
    assert_eq!(codes(&r, &a)[0].0, "comment_link_malformed");

    // {link:…} belongs in a comment, never in a post's own text.
    let mut input = with_comment(&[&a], "Read {link:fake}", &a, "x");
    input.targets.clear();
    let r = posts::validate(&app, &input, None).await.unwrap();
    assert_eq!(codes(&r, &a)[0], ("link_outside_comment".into(), format!("targets[{a}].parts[0].text")));

    // A link counts as a 100-character address on a platform that counts characters.
    let r = check(a.clone(), format!("Read: {{link:{b}}}")).await;
    let t = r.iter().find(|t| t.account_id == a).unwrap();
    assert!(t.problems.is_empty(), "{:?}", t.problems);
    assert_eq!(t.comment_count.unwrap().length, 6 + ASSUMED_LINK_CHARS);
    assert_eq!(t.comment_count.unwrap().limit, 200);

    // Scheduling refuses a post whose comment is invalid.
    let e = posts::save(&app, None, &with_comment(&[&a], "Hi", &a, ""), Mode::Schedule(T0 + 60))
        .await
        .unwrap_err();
    assert_eq!(e.errors[0].code, "comment_empty");
}

/// The fake connector under another id: its published address answers only after a while (like
/// a site that is built after the commit), or a comment's answer is lost after it was sent.
struct Variant {
    id: &'static str,
    inner: Fake,
    lags: bool,
    lose_answer: bool,
}

#[async_trait::async_trait]
impl Connector for Variant {
    fn descriptor(&self) -> crate::connectors::Descriptor {
        let mut d = self.inner.descriptor();
        d.id = self.id.into();
        d.name = self.id.into();
        d
    }
    async fn check(
        &self,
        _: &reqwest::Client,
        _: &crate::connectors::AccountView,
        _: &Value,
    ) -> std::result::Result<(), ConnectorError> {
        Ok(())
    }
    fn published_address_lags(&self) -> bool {
        self.lags
    }
    fn comments(&self) -> Option<crate::connectors::CommentRules> {
        self.inner.comments()
    }
    async fn comment(&self, cx: &mut CommentCx) -> std::result::Result<Outcome, ConnectorError> {
        if self.lose_answer {
            cx.sending()?;
            let mut e = ConnectorError::unknown("the connection closed before the answer");
            e.maybe_sent = true;
            return Err(e);
        }
        self.inner.comment(cx).await
    }
    async fn publish(
        &self,
        cx: &mut crate::connectors::PublishCx,
    ) -> std::result::Result<Outcome, ConnectorError> {
        self.inner.publish(cx).await
    }
}

/// An app with the fake connector on `platform`, plus `variant` publishing through its own stand-in.
async fn with_variant(
    id: &'static str,
    lags: bool,
    lose_answer: bool,
) -> (Arc<App>, tempfile::TempDir, Standin, Standin, Arc<Scheduler>) {
    let platform = fake_platform().await;
    let other = fake_platform().await;
    let dir = tempfile::tempdir().unwrap();
    let variant = Variant { id, inner: Fake::new(&other.base), lags, lose_answer };
    let all: Vec<Arc<dyn Connector>> = vec![Arc::new(Fake::new(&platform.base)), Arc::new(variant)];
    let app = App::open_with(Config::for_dir(dir.path()), Registry::with(all), Arc::new(ManualClock::at(T0)))
        .unwrap();
    accounts::save_app_keys(&app, "fake", "client", "secret").unwrap();
    let sched = Scheduler::new(app.clone());
    (app, dir, platform, other, sched)
}

fn connect_variant(app: &App, id: &str) -> String {
    accounts::save_new(
        app,
        id,
        vec![crate::connectors::NewAccount {
            external_id: id.into(),
            name: id.into(),
            handle: None,
            picture: None,
            secret: json!({"access_token": format!("at-{id}")}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }],
    )
    .unwrap()
    .remove(0)
    .id
}

#[tokio::test]
async fn a_comment_linking_to_a_site_waits_until_the_page_answers() {
    let (app, _d, platform, site_platform, sched) = with_variant("site", true, false).await;
    // The site publishes to an address on the stand-in, which answers 404, then 503, then 200.
    let page = format!("{}/blog/s1", platform.base);
    let p2 = page.clone();
    site_platform.on("POST", "/posts", move |_| Reply::json(201, json!({"id": "s1", "url": p2})));
    platform.on_seq(
        "GET",
        "/blog/s1",
        vec![Reply::json(404, json!({})), Reply::json(503, json!({})), Reply::json(200, json!({}))],
    );
    let x = connect_fake(&app, "x").await;
    let site = connect_variant(&app, "site");
    let input = with_comment(&[&x, &site], "New article", &x, "Full text: {link:site}");
    let post = posts::save(&app, None, &input, Mode::Now).await.unwrap().post.id;
    sched.step().await; // both publish
    sched.step().await; // the comment is claimed; the page answers 404
    let c = comment_of(&app, &post, &x);
    assert_eq!(c.state, CommentState::Scheduled, "{:?}", c.reason);
    assert_eq!(c.reason.as_deref(), Some(format!("Waiting for site to answer at {page}").as_str()));
    assert_eq!(c.attempts, 0, "a wait uses no attempt");
    manual_clock(&app).advance(60);
    sched.step().await; // 503
    assert_eq!(comment_of(&app, &post, &x).state, CommentState::Scheduled);
    manual_clock(&app).advance(60);
    sched.step().await; // 200: posted
    let c = comment_of(&app, &post, &x);
    assert_eq!(c.state, CommentState::Posted, "{:?}", c.reason);
    let sent = platform.calls("POST", "/posts/{}/comments");
    assert_eq!(sent[0].json()["text"], format!("Full text: {page}"));
}

#[tokio::test]
async fn a_site_that_never_answers_fails_the_comment_after_the_wait() {
    let (app, _d, platform, site_platform, sched) = with_variant("site", true, false).await;
    // The site's address is on a port nothing listens on.
    site_platform
        .on("POST", "/posts", |_| Reply::json(201, json!({"id": "s1", "url": "http://127.0.0.1:9/never"})));
    let x = connect_fake(&app, "x").await;
    let site = connect_variant(&app, "site");
    let input = with_comment(&[&x, &site], "Hi", &x, "{link:site}");
    let post = posts::save(&app, None, &input, Mode::Now).await.unwrap().post.id;
    sched.step().await;
    for _ in 0..(LINK_WAIT_SECS / 60 + 2) {
        sched.step().await;
        manual_clock(&app).advance(60);
    }
    sched.step().await;
    let c = comment_of(&app, &post, &x);
    assert_eq!(c.state, CommentState::Failed, "{:?}", c.reason);
    assert!(c.reason.unwrap().contains("did not answer within 30 minutes"));
    assert!(platform.calls("POST", "/posts/{}/comments").is_empty());
}

#[tokio::test]
async fn a_lost_answer_needs_attention_and_is_never_sent_again() {
    let (app, _d, _platform, _other, sched) = with_variant("lossy", false, true).await;
    let a = connect_variant(&app, "lossy");
    let post =
        posts::save(&app, None, &with_comment(&[&a], "Hi", &a, "Hey"), Mode::Now).await.unwrap().post.id;
    sched.step().await; // published through the variant's stand-in
    sched.step().await; // the comment's answer is lost
    let c = comment_of(&app, &post, &a);
    assert_eq!(c.state, CommentState::NeedsAttention, "{:?}", c.reason);
    assert_eq!(c.attempts, 1);
    sched.step().await;
    assert_eq!(comment_of(&app, &post, &a).attempts, 1, "not tried again");
}

#[test]
fn only_a_web_address_is_put_into_a_comment() {
    for good in ["https://example.com/p/1#c", "http://127.0.0.1:9/a?b=c&d=%20", "https://пример.укр/є"]
    {
        assert!(is_address(good), "{good}");
    }
    let long = format!("https://example.com/{}", "a".repeat(MAX_ADDRESS));
    for bad in [
        "",
        "u",
        "javascript:alert(1)",
        "https://",
        "https://example.com/ Buy now",
        "https://example.com/\nhttps://other.example",
        "https://user:pw@example.com/",
        long.as_str(),
    ] {
        assert!(!is_address(bad), "{bad}");
    }
}
