use std::sync::Arc;

use rusqlite::params;
use serde_json::json;

use super::*;
use crate::config::Config;
use crate::connectors::{Registry, fake::Fake};
use crate::core::posts::{self, Mode as PostMode, PostInput, State};
use crate::core::time::ManualClock;
use crate::scheduler::{Scheduler, next_wake};
use crate::testing::{Reply, Standin, T0, connect_fake, fake_platform, manual_clock, test_app_with};

const DAY: i64 = 86_400;

async fn setup() -> (Arc<App>, tempfile::TempDir, Standin, Arc<Scheduler>, String) {
    let platform = fake_platform().await;
    let (app, dir) = test_app_with(&platform.base).await;
    accounts::save_app_keys(&app, "fake", "client", "secret").unwrap();
    let acc = connect_fake(&app, "a").await;
    let sched = Scheduler::new(app.clone());
    (app, dir, platform, sched, acc)
}

/// Create the account's analytics state the way the scheduler's first wake does.
fn start(app: &App) {
    next_due(app).unwrap();
}

fn posts_reply(
    posts: Vec<(&str, i64)>,
) -> impl Fn(&crate::testing::Recorded) -> Reply + Send + Sync + 'static {
    let posts: Vec<serde_json::Value> = posts
        .into_iter()
        .map(|(id, at)| json!({"id": id, "published_at": at, "text": format!("post {id}"), "kind": "text"}))
        .collect();
    move |_| Reply::ok(json!({"posts": posts, "next": null}))
}

fn snapshots(app: &App, ext: &str) -> Vec<i64> {
    app.store
        .read(|c| {
            let mut st = c.prepare(
                "SELECT s.taken_at FROM post_snapshots s JOIN tracked_posts t ON t.id = s.tracked_post_id
                 WHERE t.external_id = ?1 ORDER BY s.taken_at",
            )?;
            Ok(st.query_map([ext], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .unwrap()
}

fn next_check(app: &App, ext: &str) -> Option<i64> {
    app.store
        .read(|c| {
            Ok(c.query_row("SELECT next_check_at FROM tracked_posts WHERE external_id = ?1", [ext], |r| {
                r.get(0)
            })?)
        })
        .unwrap()
}

fn tracked_count(app: &App) -> i64 {
    app.store.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM tracked_posts", [], |r| r.get(0))?)).unwrap()
}

#[test]
fn check_points_thin_out_and_stop() {
    let p = T0;
    assert_eq!(next_point(p, p), Some(p + 3600));
    assert_eq!(next_point(p, p + 2 * DAY), Some(p + 3 * DAY));
    assert_eq!(next_point(p, p + 10 * DAY), Some(p + 30 * DAY));
    assert_eq!(next_point(p, p + 90 * DAY), None, "after the 90-day check nothing follows");
    assert_eq!(first_check(p, p + 60), Some(p + 3600));
    assert_eq!(first_check(p, p + 10 * DAY), Some(p + 10 * DAY), "found late: checked on discovery");
}

// ---- 3.1 waking

#[tokio::test]
async fn next_wake_includes_the_first_analytics_check() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on("GET", "/analytics/posts", posts_reply(vec![("p1", T0 - 600)]));
    start(&app);
    sched.step().await;
    assert_eq!(snapshots(&app, "p1").len(), 0, "not checked before its first point");
    // Discovery is next due tomorrow; the post's first check is due in 50 minutes.
    assert_eq!(next_wake(&app).unwrap(), Some(T0 - 600 + 3600));
    let _ = acc;
}

#[tokio::test]
async fn analytics_on_and_nothing_due_for_an_hour_sleeps_until_then() {
    let (app, _d, platform, sched, _acc) = setup().await;
    platform.on("GET", "/analytics/posts", posts_reply(vec![("p1", T0)]));
    start(&app);
    sched.step().await;
    assert_eq!(next_wake(&app).unwrap(), Some(T0 + 3600));
    // Time stands still from here; the stand-in is not called again.
    tokio::time::pause();
    let runner = tokio::spawn(sched.clone().run());
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let before = sched.wakeups.load(std::sync::atomic::Ordering::Relaxed);
    tokio::time::sleep(std::time::Duration::from_secs(50 * 60)).await;
    let after = sched.wakeups.load(std::sync::atomic::Ordering::Relaxed);
    runner.abort();
    assert_eq!(after - before, 0, "the timer woke up before the first check was due");
}

// ---- 3.2 claiming and the separate slot

#[tokio::test]
async fn two_schedulers_on_one_store_collect_an_account_once() {
    let platform = fake_platform().await;
    platform.on("GET", "/analytics/posts", posts_reply(vec![("p1", T0 - 5 * DAY)]));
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
    connect_fake(&a1, "a").await;
    start(&a1);
    let (s1, s2) = (Scheduler::new(a1.clone()), Scheduler::new(a2.clone()));
    for _ in 0..3 {
        tokio::join!(s1.step(), s2.step());
    }
    assert_eq!(platform.calls("GET", "/analytics/posts").len(), 1, "discovered once");
    assert_eq!(platform.calls("GET", "/analytics/numbers").len(), 1, "collected once");
    assert_eq!(snapshots(&a1, "p1").len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_due_during_a_slow_collection_publishes_at_once() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on("GET", "/analytics/posts", |_| {
        std::thread::sleep(std::time::Duration::from_secs(3));
        Reply::ok(json!({"posts": [], "next": null}))
    });
    start(&app);
    let slow = sched.clone().dispatch().await.unwrap();
    assert_eq!(slow.len(), 1, "the collection started");
    let input = PostInput { text: "due now".into(), accounts: vec![acc.clone()], ..Default::default() };
    let post = posts::save(&app, None, &input, PostMode::Now).await.unwrap().post.id;
    let began = std::time::Instant::now();
    for t in sched.clone().dispatch().await.unwrap() {
        t.await.unwrap();
    }
    assert_eq!(posts::get(&app, &post).unwrap().targets[0].state, State::Published);
    assert!(began.elapsed() < std::time::Duration::from_secs(2), "publishing did not wait for analytics");
    assert!(!slow[0].is_finished(), "the collection was still running");
    for t in slow {
        t.await.unwrap();
    }
}

// ---- 3.3 check points

#[tokio::test]
async fn a_post_found_ten_days_late_is_checked_then_at_30_and_90_days() {
    let (app, _d, platform, sched, _acc) = setup().await;
    let published = T0 - 10 * DAY;
    platform.on("GET", "/analytics/posts", posts_reply(vec![("late", published)]));
    start(&app);
    sched.step().await;
    assert_eq!(snapshots(&app, "late"), vec![T0], "checked on discovery");
    assert_eq!(next_check(&app, "late"), Some(published + 30 * DAY));

    manual_clock(&app).set(published + 30 * DAY);
    sched.step().await;
    assert_eq!(snapshots(&app, "late").len(), 2);
    assert_eq!(next_check(&app, "late"), Some(published + 90 * DAY));

    manual_clock(&app).set(published + 90 * DAY);
    sched.step().await;
    assert_eq!(snapshots(&app, "late").len(), 3);
    assert_eq!(next_check(&app, "late"), None, "no check after 90 days");
}

#[tokio::test]
async fn a_post_past_90_days_is_no_longer_checked() {
    let (app, _d, platform, sched, _acc) = setup().await;
    let published = T0 - 89 * DAY - 23 * 3600;
    platform.on("GET", "/analytics/posts", posts_reply(vec![("old", published)]));
    start(&app);
    sched.step().await;
    assert_eq!(next_check(&app, "old"), Some(published + 90 * DAY));
    manual_clock(&app).set(published + 90 * DAY + 60);
    sched.step().await;
    assert_eq!(next_check(&app, "old"), None);
    let calls = platform.calls("GET", "/analytics/numbers").len();
    manual_clock(&app).advance(30 * DAY);
    sched.step().await;
    assert_eq!(platform.calls("GET", "/analytics/numbers").len(), calls, "never asked for again");
}

#[tokio::test]
async fn checks_due_within_30_minutes_run_together() {
    let (app, _d, platform, sched, _acc) = setup().await;
    // Found at T0: a's first point is in 10 minutes, b's in 30, c's in 50.
    platform.on(
        "GET",
        "/analytics/posts",
        posts_reply(vec![("a", T0 - 50 * 60), ("b", T0 - 30 * 60), ("c", T0 - 10 * 60)]),
    );
    start(&app);
    sched.step().await;
    let calls = platform.calls("GET", "/analytics/numbers");
    assert_eq!(calls.len(), 1);
    let ids = calls[0].query["ids"].clone();
    assert!(ids.contains('a') && ids.contains('b') && !ids.contains('c'), "{ids}");
    // Their 1-hour points were covered: the next check of each is at 1 day.
    assert_eq!(next_check(&app, "a"), Some(T0 - 50 * 60 + DAY));
    manual_clock(&app).set(T0 + 10 * 60);
    sched.step().await;
    assert_eq!(platform.calls("GET", "/analytics/numbers").len(), 1, "no extra run at a's point");
}

// ---- 3.4 discovery

#[tokio::test]
async fn discovery_runs_daily_and_backfills_90_days_and_200_posts() {
    let (app, _d, platform, sched, _acc) = setup().await;
    let mut many: Vec<(String, i64)> = (0..250).map(|i| (format!("n{i}"), T0 - 3600 - i * 600)).collect();
    many.push(("ancient".into(), T0 - 200 * DAY));
    let posts: Vec<serde_json::Value> =
        many.iter().map(|(id, at)| json!({"id": id, "published_at": at})).collect();
    platform.on("GET", "/analytics/posts", move |_| Reply::ok(json!({"posts": posts, "next": null})));
    start(&app);
    sched.step().await;
    assert_eq!(tracked_count(&app), 200, "the first backfill stops at 200 posts");
    assert_eq!(snapshots(&app, "ancient").len(), 0);
    let n: i64 = app
        .store
        .read(|c| {
            Ok(c.query_row("SELECT COUNT(*) FROM tracked_posts WHERE external_id = 'ancient'", [], |r| {
                r.get(0)
            })?)
        })
        .unwrap();
    assert_eq!(n, 0, "a post from 200 days ago is outside the window");
    assert_eq!(platform.calls("GET", "/analytics/posts").len(), 1);
    assert_eq!(platform.calls("GET", "/analytics/account").len(), 1, "account days with discovery");

    manual_clock(&app).advance(DAY);
    sched.step().await;
    assert_eq!(platform.calls("GET", "/analytics/posts").len(), 2, "discovered again a day later");
    let followers: i64 = app
        .store
        .read(|c| {
            Ok(c.query_row("SELECT followers FROM account_days WHERE day = ?1", [day_of(app.now())], |r| {
                r.get(0)
            })?)
        })
        .unwrap();
    assert_eq!(followers, 42);
}

#[tokio::test]
async fn publishing_a_target_tracks_it_without_a_platform_call() {
    let (app, _d, platform, sched, acc) = setup().await;
    let input = PostInput { text: "Launch day".into(), accounts: vec![acc.clone()], ..Default::default() };
    let post = posts::save(&app, None, &input, PostMode::Now).await.unwrap().post.id;
    sched.step().await;
    let t = posts::get(&app, &post).unwrap().targets.remove(0);
    assert_eq!(t.state, State::Published);
    let (ext, target, excerpt, next): (String, Option<String>, Option<String>, Option<i64>) = app
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT external_id, target_id, excerpt, next_check_at FROM tracked_posts",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?)
        })
        .unwrap();
    assert_eq!(ext, "p1");
    assert_eq!(target, Some(t.id));
    assert_eq!(excerpt.as_deref(), Some("Launch day"));
    assert_eq!(next, Some(T0 + 3600));
    let analytics_calls = platform.requests().iter().filter(|r| r.path.starts_with("/analytics")).count();
    assert_eq!(analytics_calls, 0);
}

#[tokio::test]
async fn a_post_published_from_sendcast_and_discovered_later_stays_linked() {
    let (app, _d, platform, sched, acc) = setup().await;
    start(&app);
    sched.step().await; // first discovery: nothing yet
    let input = PostInput { text: "hello".into(), accounts: vec![acc.clone()], ..Default::default() };
    let post = posts::save(&app, None, &input, PostMode::Now).await.unwrap().post.id;
    sched.step().await;
    platform.on("GET", "/analytics/posts", posts_reply(vec![("p1", T0)]));
    manual_clock(&app).advance(DAY);
    sched.step().await;
    assert_eq!(tracked_count(&app), 1, "discovery found the same post");
    let target: Option<String> = app
        .store
        .read(|c| Ok(c.query_row("SELECT target_id FROM tracked_posts", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(target, Some(posts::get(&app, &post).unwrap().targets[0].id.clone()));
}

// ---- 3.5 failures

#[tokio::test]
async fn three_failures_in_a_row_keep_the_last_error_and_retry_at_the_next_point() {
    let (app, _d, platform, sched, _acc) = setup().await;
    let published = T0 - 10 * DAY;
    platform.on("GET", "/analytics/posts", posts_reply(vec![("p", published)]));
    platform.on("GET", "/analytics/numbers", |_| Reply::json(503, json!({"error": "down"})));
    start(&app);
    sched.step().await;
    let acc_state = |app: &App| {
        let id: String = app
            .store
            .read(|c| Ok(c.query_row("SELECT account_id FROM account_analytics", [], |r| r.get(0))?))
            .unwrap();
        read_state(app, &id).unwrap().unwrap()
    };
    assert_eq!(acc_state(&app).failures, 1);
    assert_eq!(next_check(&app, "p"), Some(published + 30 * DAY), "retried at the next point");
    for point in [30, 90] {
        manual_clock(&app).set(published + point * DAY);
        sched.step().await;
    }
    let s = acc_state(&app);
    assert_eq!(s.failures, 3);
    assert!(s.last_error.unwrap().contains("503"));
    assert_eq!(s.last_error_at, Some(published + 90 * DAY));

    platform.on("GET", "/analytics/numbers", |r| {
        let id = r.query["ids"].clone();
        Reply::ok(json!({"numbers": {id: {"views": 1}}}))
    });
    app.store
        .write(|tx| {
            tx.execute("UPDATE tracked_posts SET next_check_at = ?1", params![app.now()])?;
            Ok(())
        })
        .unwrap();
    sched.step().await;
    assert_eq!(acc_state(&app).failures, 0, "a success clears the count");
}

#[tokio::test]
async fn rejected_credentials_are_renewed_once_like_publishing() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on("GET", "/analytics/posts", posts_reply(vec![("p", T0 - 10 * DAY)]));
    platform.on_seq(
        "GET",
        "/analytics/numbers",
        vec![Reply::json(401, json!({})), Reply::ok(json!({"numbers": {"p": {"views": 3}}}))],
    );
    start(&app);
    sched.step().await;
    assert_eq!(platform.calls("POST", "/oauth/token").len(), 1);
    assert_eq!(snapshots(&app, "p").len(), 1);
    assert_eq!(accounts::get(&app, &acc).unwrap().state, accounts::Health::Ok);

    // A renewal the platform refuses asks the person to reconnect, and collection stops.
    platform.on("GET", "/analytics/numbers", |_| Reply::json(401, json!({})));
    platform.on("POST", "/oauth/token", |_| Reply::json(400, json!({"error": "invalid_grant"})));
    manual_clock(&app).set(T0 + 20 * DAY);
    sched.step().await;
    assert_eq!(accounts::get(&app, &acc).unwrap().state, accounts::Health::ReconnectRequired);
    platform.clear_log();
    manual_clock(&app).advance(30 * DAY);
    sched.step().await;
    assert!(platform.requests().iter().all(|r| !r.path.starts_with("/analytics")));
}

#[tokio::test]
async fn without_the_permission_no_request_is_sent() {
    let (app, _d, platform, sched, _acc) = setup().await;
    let acc = accounts::save_new(
        &app,
        "fake",
        vec![crate::connectors::NewAccount {
            external_id: "old-login".into(),
            name: "Old".into(),
            handle: None,
            picture: None,
            secret: json!({"access_token": "t", "no_analytics": true}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }],
    )
    .unwrap()
    .remove(0)
    .id;
    start(&app);
    platform.clear_log();
    sched.step().await;
    let mine = platform
        .requests()
        .iter()
        .filter(|r| r.path.starts_with("/analytics") && r.headers["authorization"] == "Bearer t")
        .count();
    assert_eq!(mine, 0);
    assert!(!active_accounts(&app).unwrap().contains(&acc));
}

#[tokio::test]
async fn a_refused_permission_stops_requests_until_reconnected() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on("GET", "/analytics/posts", posts_reply(vec![("p", T0 - 10 * DAY)]));
    platform.on("GET", "/analytics/numbers", |_| Reply::ok(json!({"error": "permission"})));
    start(&app);
    sched.step().await;
    let s = read_state(&app, &acc).unwrap().unwrap();
    assert!(s.permission_denied);
    assert!(!active_accounts(&app).unwrap().contains(&acc));
    platform.clear_log();
    manual_clock(&app).advance(40 * DAY);
    sched.step().await;
    assert!(platform.requests().iter().all(|r| !r.path.starts_with("/analytics")), "nothing sent");
    // Reconnecting clears it.
    connect_fake(&app, "a").await;
    assert!(!read_state(&app, &acc).unwrap().unwrap().permission_denied);
}

// ---- collect now

#[tokio::test]
async fn collect_now_is_refused_within_15_minutes() {
    let (app, _d, platform, _sched, acc) = setup().await;
    platform.on("GET", "/analytics/posts", posts_reply(vec![("p", T0 - 2 * DAY)]));
    start(&app);
    let r = collect_now(&app, &acc).await.unwrap();
    assert_eq!(r.discovered, 1);
    assert_eq!(r.checked, 1);
    manual_clock(&app).advance(5 * 60);
    let e = collect_now(&app, &acc).await.unwrap_err();
    assert_eq!(e.errors[0].code, "collected_recently");
    assert!(
        e.errors[0].message.contains(&crate::core::time::to_rfc3339(T0 + 900)),
        "{}",
        e.errors[0].message
    );
    manual_clock(&app).advance(10 * 60);
    assert!(collect_now(&app, &acc).await.is_ok());
}

#[tokio::test]
async fn turning_analytics_off_stops_collection_and_keeps_snapshots() {
    let (app, _d, platform, sched, acc) = setup().await;
    platform.on("GET", "/analytics/posts", posts_reply(vec![("p", T0 - 10 * DAY)]));
    start(&app);
    sched.step().await;
    assert_eq!(snapshots(&app, "p").len(), 1);
    let c = app.registry.get("fake").unwrap();
    set_enabled(&app, &acc, c.as_ref(), false).unwrap();
    platform.clear_log();
    manual_clock(&app).advance(40 * DAY);
    sched.step().await;
    assert!(platform.requests().iter().all(|r| !r.path.starts_with("/analytics")));
    assert_eq!(snapshots(&app, "p").len(), 1, "past snapshots stay");
}

#[tokio::test]
async fn a_full_scan_tracks_every_post_and_checks_old_ones_once() {
    let (app, _d, platform, sched, acc) = setup().await;
    let mut many: Vec<(String, i64)> = (0..250).map(|i| (format!("n{i}"), T0 - 3600 - i * 600)).collect();
    many.push(("ancient".into(), T0 - 400 * DAY));
    let posts: Vec<serde_json::Value> =
        many.iter().map(|(id, at)| json!({"id": id, "published_at": at})).collect();
    platform.on("GET", "/analytics/posts", move |_| Reply::ok(json!({"posts": posts, "next": null})));
    start(&app);
    sched.step().await;
    assert_eq!(tracked_count(&app), 200);

    manual_clock(&app).advance(COLLECT_NOW_SECS);
    let r = scan_all(&app, &acc).await.unwrap();
    assert_eq!(r.error, None);
    assert_eq!(tracked_count(&app), 251, "every post, past 90 days and 200 posts");
    assert_eq!(r.discovered, 51);
    assert_eq!(snapshots(&app, "ancient").len(), 1, "an old post is checked once");
    assert_eq!(next_check(&app, "ancient"), None, "and not again");
    let asked = platform.calls("GET", "/analytics/account");
    assert_eq!(asked.last().unwrap().query["from"], day_of(app.now() - 364 * DAY), "a year of account days");

    // Within 15 minutes, a scan is refused like Collect now.
    let e = scan_all(&app, &acc).await.unwrap_err();
    assert_eq!(e.errors[0].code, "collected_recently");
}
