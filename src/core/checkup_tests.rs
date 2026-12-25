use super::*;
use crate::connectors::NewAccount;
use crate::core::posts::{Mode, PostInput, save};
use crate::core::validation::MediaRef;
use crate::media::tests::sample_mp4;
use crate::testing::{connect_fake, manual_clock, schedule_simple, test_app};
use serde_json::json;

fn codes(c: &Checkup) -> Vec<&str> {
    c.findings.iter().map(|f| f.code.as_str()).collect()
}

fn no_validation() -> CheckQueue {
    CheckQueue { validate: false, ..Default::default() }
}

async fn video_post(app: &App, account: &str, media: &str, text: &str, at: i64) -> String {
    let input = PostInput {
        text: text.into(),
        media: vec![MediaRef { id: media.into(), alt: None }],
        accounts: vec![account.into()],
        ..Default::default()
    };
    save(app, None, &input, Mode::Schedule(at)).await.unwrap().post.id
}

async fn stage(app: &App, secs: u32) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("v{secs}.mp4"));
    std::fs::write(&path, sample_mp4(b"isom", 1080, 1920, secs, 64)).unwrap();
    app.media.ingest_path(&app.store, &path).await.unwrap().id
}

#[tokio::test]
async fn a_healthy_queue_has_no_findings_and_shows_empty_days() {
    let (app, _d) = test_app().await;
    let a = connect_fake(&app, "a").await;
    schedule_simple(&app, &[&a], "Today", app.now() + 3600).await;
    schedule_simple(&app, &[&a], "In two days", app.now() + 2 * DAY).await;
    let c = check(&app, &CheckQueue { days: 4, ..Default::default() }).await.unwrap();
    assert!(c.ok && c.findings.is_empty(), "{:?}", c.findings);
    assert_eq!((c.posts, c.accounts[0].posts), (2, 2));
    assert_eq!(c.accounts[0].empty_days, ["2027-01-16", "2027-01-18"]);
}

#[tokio::test]
async fn a_signed_out_account_is_one_finding_with_all_its_posts() {
    let (app, _d) = test_app().await;
    let a = connect_fake(&app, "a").await;
    schedule_simple(&app, &[&a], "One", app.now() + 3600).await;
    schedule_simple(&app, &[&a], "Two", app.now() + DAY).await;
    accounts::mark_reconnect_required(&app, &a, "revoked").unwrap();
    let c = check(&app, &no_validation()).await.unwrap();
    assert!(!c.ok);
    assert_eq!(codes(&c), ["reconnect_required"]);
    assert_eq!(c.findings[0].posts.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
}

#[tokio::test]
async fn a_login_that_ends_before_a_post_is_found_in_time() {
    let (app, _d) = test_app().await;
    let new = NewAccount {
        external_id: "x".into(),
        name: "Short".into(),
        handle: None,
        picture: None,
        secret: json!({"access_token": "t"}),
        expires_in: Some(3 * DAY),
        has_refresh: false,
        settings: json!({}),
    };
    // `save_new` counts from the real clock; put the end where this test's clock expects it.
    let a = accounts::save_new(&app, "fake", vec![new]).unwrap()[0].id.clone();
    let ends = app.now() + 3 * DAY;
    app.store
        .write(|tx| {
            Ok(tx.execute("UPDATE accounts SET expires_at = ?1 WHERE id = ?2", rusqlite::params![ends, a])?)
        })
        .unwrap();
    schedule_simple(&app, &[&a], "Before", app.now() + DAY).await;
    schedule_simple(&app, &[&a], "After", app.now() + 4 * DAY).await;
    let c = check(&app, &no_validation()).await.unwrap();
    assert_eq!(codes(&c), ["login_ends_first"]);
    assert_eq!(c.findings[0].posts.len(), 1);
    assert_eq!(c.findings[0].posts[0].title, "After");
}

#[tokio::test]
async fn the_same_video_twice_and_posts_too_close() {
    let (app, _d) = test_app().await;
    let (a, b) = (connect_fake(&app, "a").await, connect_fake(&app, "b").await);
    let (v, w) = (stage(&app, 5).await, stage(&app, 6).await);
    let first = video_post(&app, &a, &v, "One", app.now() + 3600).await;
    let again = video_post(&app, &a, &v, "Two", app.now() + DAY).await;
    // The same video on another account is normal cross-posting.
    video_post(&app, &b, &v, "One", app.now() + 3600).await;
    video_post(&app, &a, &w, "Three", app.now() + DAY + 600).await;
    let c = check(&app, &no_validation()).await.unwrap();
    assert!(c.ok, "warnings do not stop a post");
    let mut found = codes(&c);
    found.sort();
    assert_eq!(found, ["posts_close_together", "same_video"], "{:?}", c.findings);
    let same = c.findings.iter().find(|f| f.code == "same_video").unwrap();
    assert!(same.message.ends_with("the video v5.mp4 is scheduled twice"), "{same:?}");
    assert_eq!(same.posts.iter().map(|p| &p.post_id).collect::<Vec<_>>(), [&first, &again]);
}

#[tokio::test]
async fn a_dense_queue_gives_a_short_answer() {
    let (app, _d) = test_app().await;
    let a = connect_fake(&app, "a").await;
    for i in 0..100 {
        schedule_simple(&app, &[&a], &format!("Post {i}"), app.now() + 60 * (i + 1)).await;
    }
    let c = check(&app, &CheckQueue::default()).await.unwrap();
    assert_eq!(codes(&c), ["posts_close_together"]);
    assert_eq!((c.findings[0].posts.len(), c.findings[0].more_posts), (10, 90));
    assert_eq!(c.findings[0].posts[0].title, "Post 0");
}

#[tokio::test]
async fn validation_finds_what_became_wrong_after_scheduling() {
    let (app, _d) = test_app().await;
    let a = connect_fake(&app, "a").await;
    let v = stage(&app, 5).await;
    let id = video_post(&app, &a, &v, "One", app.now() + 3600).await;
    app.store
        .write(|tx| {
            Ok(tx.execute("UPDATE posts SET content = json_set(content, '$.text', ?1)", ["x".repeat(300)])?)
        })
        .unwrap();
    let c = check(&app, &CheckQueue::default()).await.unwrap();
    assert_eq!(codes(&c), ["text_too_long"]);
    assert_eq!(c.findings[0].posts[0].post_id, id);
    assert!(check(&app, &no_validation()).await.unwrap().ok);

    app.store.write(|tx| Ok(tx.execute("UPDATE media SET deleted_at = 1", [])?)).unwrap();
    let c = check(&app, &no_validation()).await.unwrap();
    assert_eq!(codes(&c), ["media_deleted"]);
}

#[tokio::test]
async fn only_the_period_and_the_account_asked_for() {
    let (app, _d) = test_app().await;
    let (a, b) = (connect_fake(&app, "a").await, connect_fake(&app, "b").await);
    schedule_simple(&app, &[&a, &b], "Both", app.now() + 3600).await;
    schedule_simple(&app, &[&a], "Far", app.now() + 20 * DAY).await;
    let c = check(&app, &CheckQueue { account: Some(b.clone()), ..Default::default() }).await.unwrap();
    assert_eq!((c.posts, c.accounts.len(), c.accounts[0].account_id.as_str()), (1, 1, b.as_str()));
    let e = check(&app, &CheckQueue { days: 0, ..Default::default() }).await.unwrap_err();
    assert_eq!(e.errors[0].path.as_deref(), Some("days"));
    manual_clock(&app).advance(2 * 3600);
    assert_eq!(check(&app, &no_validation()).await.unwrap().posts, 1, "a late post still has to go out");
}
