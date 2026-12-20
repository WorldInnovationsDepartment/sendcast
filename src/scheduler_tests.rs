use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use serde_json::{Value, json};

use super::*;
use crate::config::Config;
use crate::connectors::{AccountView, Connector, Descriptor, Registry, fake::Fake};
use crate::core::accounts::Health;
use crate::core::posts::{self, Mode, PostInput, State};
use crate::core::time::ManualClock;
use crate::testing::{Reply, Standin, T0, connect_fake, fake_platform, manual_clock, test_app_with};

async fn setup() -> (Arc<App>, tempfile::TempDir, Standin, Arc<Scheduler>, String) {
    let platform = fake_platform().await;
    let (app, dir) = test_app_with(&platform.base).await;
    accounts::save_app_keys(&app, "fake", "client", "secret").unwrap();
    let acc = connect_fake(&app, "a").await;
    let sched = Scheduler::new(app.clone());
    (app, dir, platform, sched, acc)
}

fn target(app: &App, post: &str) -> posts::Target {
    posts::get(app, post).unwrap().targets.remove(0)
}

async fn due_now(app: &App, accounts: &[&String], text: &str) -> String {
    let input = PostInput {
        text: text.into(),
        accounts: accounts.iter().map(|a| a.to_string()).collect(),
        ..Default::default()
    };
    posts::save(app, None, &input, Mode::Now).await.unwrap().post.id
}

#[tokio::test]
async fn publishes_through_the_fake_connector_against_a_local_stand_in() {
    let (app, _d, platform, sched, acc) = setup().await;
    let post = due_now(&app, &[&acc], "Hello from Sendcast").await;
    sched.step().await;
    let t = target(&app, &post);
    assert_eq!(t.state, State::Published, "{:?}", t.reason);
    assert_eq!(t.url.as_deref(), Some("https://fake.example/p1"));
    assert!(t.published_at.is_some());
    let calls = platform.calls("POST", "/posts");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].json()["text"], "Hello from Sendcast");
    assert_eq!(calls[0].headers["authorization"], "Bearer at-a");
}

#[tokio::test]
async fn two_schedulers_on_one_data_directory_publish_once() {
    let platform = fake_platform().await;
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let open = || {
        App::open_with(
            Config::for_dir(dir.path()),
            Registry::with(vec![Arc::new(Fake::new(&platform.base))]),
            clock.clone(),
        )
        .unwrap()
    };
    let (a1, a2) = (open(), open());
    assert_ne!(a1.worker_id, a2.worker_id);
    let acc = connect_fake(&a1, "a").await;
    let mut posts_ids = vec![];
    for i in 0..10 {
        posts_ids.push(due_now(&a1, &[&acc], &format!("post {i}")).await);
    }
    let (s1, s2) = (Scheduler::new(a1.clone()), Scheduler::new(a2.clone()));
    for _ in 0..6 {
        tokio::join!(s1.step(), s2.step());
    }
    assert_eq!(platform.calls("POST", "/posts").len(), 10);
    for p in posts_ids {
        assert_eq!(target(&a1, &p).state, State::Published);
    }
}

#[tokio::test]
async fn server_error_then_success_keeps_both_attempts() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on_seq(
        "POST",
        "/posts",
        vec![Reply::json(503, json!({"error": "busy"})), Reply::json(201, json!({"id": "p9", "url": "u"}))],
    );
    let post = due_now(&app, &[&acc], "hi").await;
    sched.step().await;
    let t = target(&app, &post);
    assert_eq!(t.state, State::Scheduled);
    assert_eq!(t.due_at.as_deref(), Some(crate::core::time::to_rfc3339(T0 + 30).as_str()));
    manual_clock(&app).advance(30);
    sched.step().await;
    let t = target(&app, &post);
    assert_eq!(t.state, State::Published);
    assert_eq!(t.history.len(), 2);
    assert_eq!(t.history[0].outcome.as_deref(), Some("retry"));
    assert_eq!(t.history[1].outcome.as_deref(), Some("published"));
}

#[tokio::test]
async fn retries_used_up_fail_with_the_last_error() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on("POST", "/posts", |_| Reply::json(500, json!({"error": "down"})));
    let post = due_now(&app, &[&acc], "hi").await;
    let mut waits = vec![];
    for _ in 0..5 {
        sched.step().await;
        let t = target(&app, &post);
        if t.state == State::Failed {
            break;
        }
        let due = chrono::DateTime::parse_from_rfc3339(t.due_at.as_ref().unwrap()).unwrap().timestamp();
        waits.push(due - app.now());
        manual_clock(&app).set(due);
    }
    let t = target(&app, &post);
    assert_eq!(t.state, State::Failed);
    assert_eq!(t.attempts, 5);
    assert!(t.reason.as_ref().unwrap().contains("500"), "{:?}", t.reason);
    assert_eq!(waits, vec![30, 60, 120, 240], "the wait doubles");
    assert_eq!(platform.calls("POST", "/posts").len(), 5);
}

#[tokio::test]
async fn invalid_request_fails_at_once() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on("POST", "/posts", |_| Reply::json(400, json!({"error": "text contains a forbidden word"})));
    let post = due_now(&app, &[&acc], "hi").await;
    sched.step().await;
    let t = target(&app, &post);
    assert_eq!(t.state, State::Failed);
    assert!(t.reason.unwrap().contains("forbidden word"));
    assert_eq!(platform.calls("POST", "/posts").len(), 1);
}

#[tokio::test]
async fn rejected_credentials_refresh_once_and_repeat() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on_seq(
        "POST",
        "/posts",
        vec![Reply::json(401, json!({})), Reply::json(201, json!({"id": "p1", "url": "u"}))],
    );
    let post = due_now(&app, &[&acc], "hi").await;
    sched.step().await;
    assert_eq!(target(&app, &post).state, State::Published);
    assert_eq!(platform.calls("POST", "/oauth/token").len(), 1);
    let calls = platform.calls("POST", "/posts");
    assert_eq!(calls[1].headers["authorization"], "Bearer at-rt-a+", "the repeat uses the new token");
}

#[tokio::test]
async fn failed_refresh_needs_attention_and_reconnection() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on("POST", "/posts", |_| Reply::json(401, json!({})));
    platform.on("POST", "/oauth/token", |_| Reply::json(400, json!({"error": "invalid_grant"})));
    let post = due_now(&app, &[&acc], "hi").await;
    sched.step().await;
    assert_eq!(target(&app, &post).state, State::NeedsAttention);
    assert_eq!(accounts::get(&app, &acc).unwrap().state, Health::ReconnectRequired);
    assert_eq!(platform.calls("POST", "/posts").len(), 1);
}

async fn stage_video(app: &App) -> String {
    let bytes = crate::media::tests::sample_mp4(b"isom", 1280, 720, 10, 1024);
    let rec = app
        .media
        .ingest(
            &app.store,
            "clip.mp4",
            None,
            futures_util::stream::iter(vec![Ok::<_, String>(Bytes::from(bytes))]),
        )
        .await
        .unwrap();
    rec.id
}

#[tokio::test]
async fn video_processed_then_published() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on_seq(
        "GET",
        "/media/{}",
        vec![Reply::ok(json!({"status": "processing"})), Reply::ok(json!({"status": "ready"}))],
    );
    let media = stage_video(&app).await;
    let input = PostInput {
        text: "clip".into(),
        media: vec![crate::core::validation::MediaRef { id: media, alt: None }],
        accounts: vec![acc.clone()],
        ..Default::default()
    };
    let post = posts::save(&app, None, &input, Mode::Now).await.unwrap().post.id;
    sched.step().await;
    assert_eq!(target(&app, &post).state, State::Processing);
    assert_eq!(platform.calls("POST", "/media")[0].body_len, 1024 + 24 + 8 + 100 + 8 + 84 + 8 + 8 + 8);
    manual_clock(&app).advance(5);
    sched.step().await;
    assert_eq!(target(&app, &post).state, State::Processing);
    manual_clock(&app).advance(5);
    sched.step().await;
    let t = target(&app, &post);
    assert_eq!(t.state, State::Published, "{:?}", t.reason);
    assert_eq!(platform.calls("POST", "/media").len(), 1, "the upload is not repeated");
}

#[tokio::test]
async fn processing_times_out_into_needs_attention() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on("GET", "/media/{}", |_| Reply::ok(json!({"status": "processing"})));
    let media = stage_video(&app).await;
    let input = PostInput {
        text: "clip".into(),
        media: vec![crate::core::validation::MediaRef { id: media, alt: None }],
        accounts: vec![acc.clone()],
        ..Default::default()
    };
    let post = posts::save(&app, None, &input, Mode::Now).await.unwrap().post.id;
    sched.step().await;
    for _ in 0..200 {
        manual_clock(&app).advance(5);
        sched.step().await;
        if target(&app, &post).state != State::Processing {
            break;
        }
    }
    let t = target(&app, &post);
    assert_eq!(t.state, State::NeedsAttention);
    assert!(t.reason.unwrap().contains("check the post on Fake"));
    assert_eq!(platform.calls("POST", "/posts").len(), 0);
}

async fn schedule_at(app: &App, acc: &String, at: i64) -> String {
    crate::testing::schedule_simple(app, &[acc], "planned", at).await
}

#[tokio::test]
async fn short_downtime_still_publishes() {
    let (app, _d, platform, sched, acc) = setup().await;
    let post = schedule_at(&app, &acc, T0 + 60).await;
    manual_clock(&app).advance(60 + 2 * 3600);
    let r = recover_at_start(&app).unwrap();
    assert_eq!(r.missed, 0);
    sched.step().await;
    assert_eq!(target(&app, &post).state, State::Published);
    assert_eq!(platform.calls("POST", "/posts").len(), 1);
}

#[tokio::test]
async fn long_downtime_is_marked_missed() {
    let (app, _d, platform, sched, acc) = setup().await;
    let post = schedule_at(&app, &acc, T0 + 60).await;
    manual_clock(&app).advance(3 * 86_400);
    assert_eq!(recover_at_start(&app).unwrap().missed, 1);
    sched.step().await;
    let t = target(&app, &post);
    assert_eq!(t.state, State::NeedsAttention);
    assert!(t.reason.unwrap().starts_with("missed"));
    assert_eq!(platform.calls("POST", "/posts").len(), 0);
}

#[tokio::test]
async fn stop_during_upload_is_not_published_again() {
    let (app, _d, platform, sched, acc) = setup().await;
    let post = due_now(&app, &[&acc], "hi").await;
    let tid = target(&app, &post).id;
    // A process claimed it, uploaded a file, then stopped.
    app.store
        .write(|tx| {
            tx.execute(
                "UPDATE targets SET state = 'publishing', claimed_by = 'worker_gone', claimed_at = ?2,
                     progress = '{\"media\":{\"med_1\":\"m1\"}}' WHERE id = ?1",
                rusqlite::params![tid, T0],
            )?;
            Ok(())
        })
        .unwrap();
    manual_clock(&app).advance(LEASE_SECS + 1);
    let r = recover_at_start(&app).unwrap();
    assert_eq!(r.attention, 1);
    sched.step().await;
    let t = target(&app, &post);
    assert_eq!(t.state, State::NeedsAttention);
    assert!(t.reason.unwrap().contains("check Fake before retrying"));
    assert_eq!(platform.calls("POST", "/posts").len(), 0);

    // When the progress proves nothing was sent, it is published normally.
    let post2 = due_now(&app, &[&acc], "again").await;
    let tid2 = target(&app, &post2).id;
    app.store
        .write(|tx| {
            tx.execute(
                "UPDATE targets SET state = 'publishing', claimed_by = 'worker_gone', claimed_at = ?2 WHERE id = ?1",
                rusqlite::params![tid2, app.now()],
            )?;
            Ok(())
        })
        .unwrap();
    manual_clock(&app).advance(LEASE_SECS + 1);
    assert_eq!(recover_at_start(&app).unwrap().resumed, 1);
    sched.step().await;
    assert_eq!(target(&app, &post2).state, State::Published);
}

#[tokio::test]
async fn manual_retry_starts_over_with_fresh_attempts() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on("POST", "/posts", |_| Reply::json(400, json!({})));
    let post = due_now(&app, &[&acc], "hi").await;
    sched.step().await;
    let t = target(&app, &post);
    assert_eq!(t.state, State::Failed);
    platform.on("POST", "/posts", |_| Reply::json(201, json!({"id": "p2", "url": "u2"})));
    posts::retry_target(&app, &t.id).unwrap();
    assert_eq!(target(&app, &post).attempts, 0);
    sched.step().await;
    assert_eq!(target(&app, &post).state, State::Published);
}

#[tokio::test]
async fn dismissed_target_leaves_attention_until_its_state_changes() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on("POST", "/posts", |_| Reply::json(400, json!({})));
    let post = due_now(&app, &[&acc], "hi").await;
    sched.step().await;
    let t = target(&app, &post);
    assert_eq!(t.state, State::Failed);
    let listed = |app: &App| posts::attention(app).unwrap().targets.iter().any(|a| a.target_id == t.id);
    assert!(listed(&app));

    // Fixed by hand on the platform: dismissed, it keeps its state but leaves the list.
    posts::dismiss_target(&app, &t.id).unwrap();
    assert_eq!(target(&app, &post).state, State::Failed);
    assert!(!listed(&app));

    // Retried and failing again, it is a new problem and shows again.
    posts::retry_target(&app, &t.id).unwrap();
    sched.step().await;
    assert_eq!(target(&app, &post).state, State::Failed);
    assert!(listed(&app));

    // Only a target with a problem can be dismissed.
    platform.on("POST", "/posts", |_| Reply::json(201, json!({"id": "p2", "url": "u2"})));
    posts::retry_target(&app, &t.id).unwrap();
    sched.step().await;
    assert_eq!(target(&app, &post).state, State::Published);
    let e = posts::dismiss_target(&app, &t.id).unwrap_err();
    assert_eq!(e.errors[0].code, "not_dismissable");
}

#[tokio::test]
async fn token_refreshed_before_expiry() {
    let (app, _d, platform, sched, _acc) = setup().await;
    let soon = accounts::save_new(
        &app,
        "fake",
        vec![crate::connectors::NewAccount {
            external_id: "soon".into(),
            name: "Soon".into(),
            handle: None,
            picture: None,
            secret: json!({"access_token": "old", "refresh_token": "rt-soon"}),
            expires_in: Some(300),
            has_refresh: true,
            settings: json!({}),
        }],
    )
    .unwrap()
    .remove(0);
    assert_eq!(next_wake(&app).unwrap(), Some(T0 + 300 - REFRESH_AHEAD_SECS));
    sched.step().await;
    assert_eq!(platform.calls("POST", "/oauth/token").len(), 1);
    assert_eq!(accounts::secret(&app, &soon.id).unwrap()["access_token"], "at-rt-soon+");
    assert_eq!(
        accounts::get(&app, &soon.id).unwrap().expires_at.unwrap(),
        crate::core::time::to_rfc3339(T0 + 3600)
    );
}

#[tokio::test(start_paused = true)]
async fn idle_instance_does_not_wake_for_ten_minutes() {
    let (app, _d) = crate::testing::test_app().await;
    let sched = Scheduler::new(app.clone());
    let runner = tokio::spawn(sched.clone().run());
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let before = sched.wakeups.load(std::sync::atomic::Ordering::Relaxed);
    tokio::time::sleep(std::time::Duration::from_secs(600)).await;
    let after = sched.wakeups.load(std::sync::atomic::Ordering::Relaxed);
    runner.abort();
    assert_eq!(after - before, 0, "the timer woke up while there was nothing to do");
}

/// A connector that panics, to show the panic boundary.
struct Panicky;

#[async_trait]
impl Connector for Panicky {
    fn descriptor(&self) -> Descriptor {
        let mut d = Fake::new("http://x").descriptor();
        d.id = "panicky".into();
        d
    }
    async fn check(&self, _: &reqwest::Client, _: &AccountView, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
    async fn publish(&self, _cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        panic!("bug in a connector")
    }
}

#[tokio::test]
async fn a_panicking_connector_fails_only_its_target() {
    let platform = fake_platform().await;
    let dir = tempfile::tempdir().unwrap();
    let app = App::open_with(
        Config::for_dir(dir.path()),
        Registry::with(vec![Arc::new(Fake::new(&platform.base)), Arc::new(Panicky)]),
        Arc::new(ManualClock::at(T0)),
    )
    .unwrap();
    let good = connect_fake(&app, "good").await;
    let bad = accounts::save_new(
        &app,
        "panicky",
        vec![crate::connectors::NewAccount {
            external_id: "p".into(),
            name: "Panicky".into(),
            handle: None,
            picture: None,
            secret: json!({}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }],
    )
    .unwrap()
    .remove(0)
    .id;
    let post = due_now(&app, &[&good, &bad], "hi").await;
    Scheduler::new(app.clone()).step().await;
    let p = posts::get(&app, &post).unwrap();
    let g = p.targets.iter().find(|t| t.account_id == good).unwrap();
    let b = p.targets.iter().find(|t| t.account_id == bad).unwrap();
    assert_eq!(g.state, State::Published);
    assert_eq!(b.state, State::Failed);
    assert!(b.reason.as_ref().unwrap().contains("internal error"));
}
