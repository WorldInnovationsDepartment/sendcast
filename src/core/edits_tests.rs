use super::*;
use crate::core::posts::{ListFilter, get, save};
use crate::media::tests::{sample_mp4, sample_png};
use crate::testing::{connect_fake, fake_platform, schedule_simple, test_app, test_app_with};

async fn stage(app: &App, name: &str, bytes: Vec<u8>) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    app.media.ingest_path(&app.store, &path).await.unwrap().id
}

fn media(id: &str) -> MediaRef {
    MediaRef { id: id.into(), alt: None }
}

fn one(e: Edit) -> EditPosts {
    EditPosts { edits: vec![e], dry_run: false }
}

fn revision(app: &App, id: &str) -> String {
    app.store.read(|c| posts::revision(c, id)).unwrap().unwrap()
}

fn target_edit(account: &str) -> TargetEdit {
    TargetEdit { account: account.into(), ..Default::default() }
}

#[tokio::test]
async fn a_swapped_file_leaves_everything_else_alone() {
    let (app, _d) = test_app().await;
    let (a, b) = (connect_fake(&app, "a").await, connect_fake(&app, "b").await);
    let v1 = stage(&app, "v1.mp4", sample_mp4(b"isom", 1080, 1920, 10, 64)).await;
    let v2 = stage(&app, "v2.mp4", sample_mp4(b"isom", 1080, 1920, 12, 64)).await;
    let input = PostInput {
        text: "Shared".into(),
        media: vec![media(&v1)],
        accounts: vec![a.clone(), b.clone()],
        targets: vec![TargetInput {
            account: b.clone(),
            parts: Some(vec![PartInput { text: "Own".into(), media: vec![media(&v1)] }]),
            options: Some(json!({"visibility": "private"})),
            comment: None,
        }],
        ..Default::default()
    };
    let before = save(&app, None, &input, Mode::Schedule(app.now() + 3600)).await.unwrap().post;

    let swap = Edit {
        post_id: before.id.clone(),
        swap_media: vec![Swap { from: v1.clone(), to: v2.clone() }],
        ..Default::default()
    };
    let dry = edit(&app, &EditPosts { edits: vec![swap.clone()], dry_run: true }).await.unwrap();
    assert!(!dry.saved);
    let fields: Vec<&str> = dry.posts[0].changes.iter().map(|c| c.field.as_str()).collect();
    assert_eq!(fields, ["media", &format!("targets[{b}].media")]);
    assert!(dry.posts[0].changes[0].after[0].as_str().unwrap().contains("v2.mp4"));
    assert_eq!(get(&app, &before.id).unwrap().media[0].id, v1, "a dry run saves nothing");

    let done = edit(&app, &one(swap)).await.unwrap();
    let after = get(&app, &before.id).unwrap();
    assert!(done.saved);
    assert_eq!(done.posts[0].revision, revision(&app, &before.id));
    assert_eq!((after.text.as_str(), &after.scheduled_at), ("Shared", &before.scheduled_at));
    assert_eq!(after.media[0].id, v2);
    let own = after.targets.iter().find(|t| t.account_id == b).unwrap();
    assert_eq!(own.parts.as_ref().unwrap()[0], PartInput { text: "Own".into(), media: vec![media(&v2)] });
    assert_eq!(own.options["visibility"], "private");
    assert!(after.targets.iter().all(|t| t.state == State::Scheduled));
    let ids = |p: &Post| p.targets.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&before), ids(&after));
}

#[tokio::test]
async fn two_files_change_places() {
    let (app, _d) = test_app().await;
    let a = connect_fake(&app, "a").await;
    let (x, y) =
        (stage(&app, "x.png", sample_png(10, 10)).await, stage(&app, "y.png", sample_png(20, 20)).await);
    let input = PostInput {
        text: "Two".into(),
        media: vec![media(&x), media(&y)],
        accounts: vec![a],
        ..Default::default()
    };
    let p = save(&app, None, &input, Mode::Draft(None)).await.unwrap().post;
    let swap_media = vec![Swap { from: x.clone(), to: y.clone() }, Swap { from: y.clone(), to: x.clone() }];
    edit(&app, &one(Edit { post_id: p.id.clone(), swap_media, ..Default::default() })).await.unwrap();
    let after = get(&app, &p.id).unwrap();
    assert_eq!(after.media.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), [y, x]);
    assert_eq!(after.targets[0].state, State::Draft, "a draft stays a draft");
}

#[tokio::test]
async fn one_account_changes_its_text_options_and_comment() {
    let (app, _d) = test_app().await;
    let (a, b) = (connect_fake(&app, "a").await, connect_fake(&app, "b").await);
    let id = schedule_simple(&app, &[&a, &b], "Shared", app.now() + 3600).await;
    let options = json!({"visibility": "private"}).as_object().cloned();
    let change =
        TargetEdit { text: Some("Only a".into()), options, comment: Some("First".into()), ..target_edit(&a) };
    edit(&app, &one(Edit { post_id: id.clone(), targets: vec![change], ..Default::default() }))
        .await
        .unwrap();
    let p = get(&app, &id).unwrap();
    let of = |acc: &str| p.targets.iter().find(|t| t.account_id == acc).unwrap().clone();
    assert_eq!(of(&a).parts.unwrap()[0].text, "Only a");
    assert_eq!(of(&a).options["visibility"], "private");
    assert_eq!(of(&a).comment.unwrap().text, "First");
    assert!(of(&b).parts.is_none() && of(&b).comment.is_none());

    // null removes an option, an empty comment removes the comment.
    let change = TargetEdit {
        options: json!({"visibility": null}).as_object().cloned(),
        comment: Some("".into()),
        ..target_edit(&a)
    };
    edit(&app, &one(Edit { post_id: id.clone(), targets: vec![change], ..Default::default() }))
        .await
        .unwrap();
    let p = get(&app, &id).unwrap();
    let t = p.targets.iter().find(|t| t.account_id == a).unwrap();
    assert!(t.options.get("visibility").is_none() && t.comment.is_none());
    assert_eq!(t.parts.as_ref().unwrap()[0].text, "Only a");
}

#[tokio::test]
async fn many_posts_are_saved_together_or_not_at_all() {
    let (app, _d) = test_app().await;
    let a = connect_fake(&app, "a").await;
    let one_id = schedule_simple(&app, &[&a], "One", app.now() + 3600).await;
    let two_id = schedule_simple(&app, &[&a], "Two", app.now() + 7200).await;
    let later = |id: &str| Edit { post_id: id.into(), shift_minutes: Some(60), ..Default::default() };
    let mut bad = later(&two_id);
    bad.text = Some("x".repeat(300));
    let before = (revision(&app, &one_id), revision(&app, &two_id));
    let e = edit(&app, &EditPosts { edits: vec![later(&one_id), bad], dry_run: false }).await.unwrap_err();
    assert_eq!(e.errors[0].code, "text_too_long");
    assert!(e.errors[0].path.as_deref().unwrap().starts_with("edits[1]."), "{:?}", e.errors[0].path);
    assert_eq!(before, (revision(&app, &one_id), revision(&app, &two_id)), "nothing was saved");

    edit(&app, &EditPosts { edits: vec![later(&one_id), later(&two_id)], dry_run: false }).await.unwrap();
    let due = |id: &str| get(&app, id).unwrap().targets[0].due_at.clone().unwrap();
    assert_eq!(due(&one_id), crate::core::time::to_rfc3339(app.now() + 7200));
    assert_eq!(due(&two_id), crate::core::time::to_rfc3339(app.now() + 10_800));
}

#[tokio::test]
async fn an_edit_of_an_older_version_is_refused() {
    let (app, _d) = test_app().await;
    let a = connect_fake(&app, "a").await;
    let id = schedule_simple(&app, &[&a], "One", app.now() + 3600).await;
    let read = revision(&app, &id);
    let text = |t: &str| Edit {
        post_id: id.clone(),
        if_revision: Some(read.clone()),
        text: Some(t.into()),
        ..Default::default()
    };
    edit(&app, &one(text("Mine"))).await.unwrap();
    let e = edit(&app, &one(text("Theirs"))).await.unwrap_err();
    assert_eq!((e.errors[0].code.as_str(), e.kind.http_status()), ("stale_revision", 409));
    assert_eq!(get(&app, &id).unwrap().text, "Mine");
}

#[tokio::test]
async fn wrong_edits_say_what_is_wrong() {
    let (app, _d) = test_app().await;
    let (a, b) = (connect_fake(&app, "a").await, connect_fake(&app, "b").await);
    let id = schedule_simple(&app, &[&a], "One", app.now() + 3600).await;
    let base = || Edit { post_id: id.clone(), ..Default::default() };
    let cases = [
        (
            Edit { swap_media: vec![Swap { from: "med_x".into(), to: "med_y".into() }], ..base() },
            "media_not_in_post",
        ),
        (Edit { targets: vec![target_edit(&b)], ..base() }, "account_not_in_post"),
        (Edit { shift_minutes: Some(-120), ..base() }, "time_in_past"),
        (Edit { at: Some("2027-01-15T10:00:00".into()), ..base() }, "time_without_offset"),
        (Edit { shift_minutes: Some(i64::MAX), ..base() }, "no_time_to_shift"),
        (Edit { media: Some(vec![media("med_nope")]), ..base() }, "unknown_media"),
        (Edit { post_id: "post_nope".into(), ..Default::default() }, "unknown_post"),
    ];
    for (e, code) in cases {
        let err = edit(&app, &one(e)).await.unwrap_err();
        assert_eq!(err.errors[0].code, code, "{err:?}");
    }
    let twice = EditPosts { edits: vec![base(), base()], dry_run: false };
    assert_eq!(edit(&app, &twice).await.unwrap_err().errors[0].code, "duplicate_post");
    posts::cancel(&app, &id).unwrap();
    let e = edit(&app, &one(Edit { text: Some("x".into()), ..base() })).await.unwrap_err();
    assert_eq!(e.errors[0].code, "post_not_editable");
}

#[tokio::test]
async fn shared_text_nobody_publishes_is_refused() {
    let (app, _d) = test_app().await;
    let a = connect_fake(&app, "a").await;
    let id = schedule_simple(&app, &[&a], "One", app.now() + 3600).await;
    let own = TargetEdit { text: Some("Own".into()), ..target_edit(&a) };
    edit(&app, &one(Edit { post_id: id.clone(), targets: vec![own], ..Default::default() })).await.unwrap();
    let e = edit(&app, &one(Edit { post_id: id, text: Some("Lost".into()), ..Default::default() })).await;
    assert_eq!(e.unwrap_err().errors[0].code, "text_unused");
}

/// The scheduler starts a post while an edit of it is being checked. Saving then used to put the
/// target back to `scheduled`, and it was published a second time.
#[tokio::test]
async fn an_edit_never_brings_back_a_post_that_started() {
    let platform = fake_platform().await;
    let (app, _d) = test_app_with(&platform.base).await;
    let a = connect_fake(&app, "a").await;
    let id = schedule_simple(&app, &[&a], "One", app.now()).await;
    let input = PostInput { text: "New".into(), accounts: vec![a], ..Default::default() };
    let checked = posts::prepare(&app, Some(&id), &input, Mode::Schedule(app.now())).await.unwrap();

    let scheduler = crate::scheduler::Scheduler::new(app.clone());
    scheduler.step().await;
    assert_eq!(get(&app, &id).unwrap().targets[0].state, State::Published);

    let e = posts::commit(&app, &[checked]).unwrap_err();
    assert_eq!(e.errors[0].code, "post_moved_on");
    scheduler.step().await;
    assert_eq!(platform.calls("POST", "/posts").len(), 1, "published once");
    assert_eq!(posts::list(&app, &ListFilter::default()).unwrap()[0].text, "One");
}

fn set_target(app: &App, post: &str, sets: &str) {
    app.store
        .write(|tx| Ok(tx.execute(&format!("UPDATE targets SET {sets} WHERE post_id = ?1"), [post])?))
        .unwrap();
}

#[tokio::test]
async fn new_content_never_continues_an_upload_of_the_old_one() {
    let (app, _d) = test_app().await;
    let a = connect_fake(&app, "a").await;
    let id = schedule_simple(&app, &[&a], "Old", app.now() + 3600).await;
    let text = |t: &str| one(Edit { post_id: id.clone(), text: Some(t.into()), ..Default::default() });
    let progress = || get(&app, &id).unwrap().targets[0].progress.clone();

    // Part of it is public already: only the time can change.
    let sent = r#"{"parts":[{"id":"p1","url":"u"}]}"#;
    set_target(&app, &id, &format!("attempts = 1, progress = '{sent}'"));
    assert_eq!(edit(&app, &text("New")).await.unwrap_err().errors[0].code, "already_sending");
    let later = one(Edit { post_id: id.clone(), shift_minutes: Some(5), ..Default::default() });
    edit(&app, &later).await.unwrap();
    assert_eq!(progress()["parts"][0]["id"], "p1", "a new time keeps the progress");

    // Nothing reached the platform: it starts over with the new content.
    let c = app.registry.get("fake").unwrap();
    let harmless = json!({"processing": []});
    assert!(c.nothing_sent(&harmless));
    set_target(&app, &id, &format!("progress = '{harmless}'"));
    edit(&app, &text("New")).await.unwrap();
    assert_eq!((progress(), get(&app, &id).unwrap().text), (json!({}), "New".into()));
}

#[tokio::test]
async fn an_attempt_made_during_the_check_is_noticed() {
    let (app, _d) = test_app().await;
    let a = connect_fake(&app, "a").await;
    let id = schedule_simple(&app, &[&a], "Old", app.now() + 3600).await;
    let input = PostInput { text: "New".into(), accounts: vec![a], ..Default::default() };
    let checked = posts::prepare(&app, Some(&id), &input, Mode::Schedule(app.now() + 3600)).await.unwrap();
    // Tried, failed for a moment, and scheduled again: the same state, but not the same post.
    set_target(&app, &id, "attempts = 1");
    assert_eq!(posts::commit(&app, &[checked]).unwrap_err().errors[0].code, "post_moved_on");
}

#[tokio::test]
async fn shared_text_counts_only_accounts_still_to_publish() {
    let (app, _d) = test_app().await;
    let (a, b, c) =
        (connect_fake(&app, "a").await, connect_fake(&app, "b").await, connect_fake(&app, "c").await);
    let id = schedule_simple(&app, &[&a, &b, &c], "Shared", app.now() + 3600).await;
    let own = TargetEdit { text: Some("Own".into()), ..target_edit(&b) };
    edit(&app, &one(Edit { post_id: id.clone(), targets: vec![own], ..Default::default() })).await.unwrap();
    let text = one(Edit { post_id: id.clone(), text: Some("New".into()), ..Default::default() });
    let r = edit(&app, &text).await.unwrap();
    assert_eq!(r.warnings[0].code, "own_text_kept");

    for acc in [&a, &c] {
        app.store
            .write(
                |tx| Ok(tx.execute("UPDATE targets SET state = 'published' WHERE account_id = ?1", [acc])?),
            )
            .unwrap();
    }
    let text = one(Edit { post_id: id, text: Some("Newer".into()), ..Default::default() });
    assert_eq!(edit(&app, &text).await.unwrap_err().errors[0].code, "text_unused");
}

#[tokio::test]
async fn an_account_with_no_parts_and_a_lost_alt_text() {
    let (app, _d) = test_app().await;
    let a = connect_fake(&app, "a").await;
    let input = PostInput {
        text: "Shared".into(),
        accounts: vec![a.clone()],
        targets: vec![TargetInput { account: a.clone(), parts: Some(vec![]), options: None, comment: None }],
        ..Default::default()
    };
    let id = save(&app, None, &input, Mode::Draft(None)).await.unwrap().post.id;
    let own = TargetEdit { text: Some("Own".into()), ..target_edit(&a) };
    edit(&app, &one(Edit { post_id: id.clone(), targets: vec![own], ..Default::default() })).await.unwrap();
    assert_eq!(get(&app, &id).unwrap().targets[0].parts.as_ref().unwrap()[0].text, "Own");

    let (x, y) =
        (stage(&app, "x.png", sample_png(10, 10)).await, stage(&app, "y.png", sample_png(20, 20)).await);
    let input = PostInput {
        text: "Pic".into(),
        media: vec![MediaRef { id: x.clone(), alt: Some("A red guitar".into()) }],
        accounts: vec![a],
        ..Default::default()
    };
    let id = save(&app, None, &input, Mode::Draft(None)).await.unwrap().post.id;
    let swap = Edit { post_id: id, swap_media: vec![Swap { from: x, to: y }], ..Default::default() };
    let r = edit(&app, &one(swap)).await.unwrap();
    assert!(r.posts[0].changes[0].before[0].as_str().unwrap().contains("alt: A red guitar"));
    assert!(!r.posts[0].changes[0].after[0].as_str().unwrap().contains("alt:"));
}

#[tokio::test]
async fn an_article_dated_by_its_day_follows_a_new_time() {
    let (app, _d) = test_app().await;
    let a = connect_fake(&app, "a").await;
    let at = app.now() + 3600;
    let id = schedule_simple(&app, &[&a], "Article", at).await;
    let options = json!({ "date": posts::local_date(&app, at), "slug": "article" });
    set_target(&app, &id, &format!("connector = 'git_site', options = '{options}'"));
    let date = |i: &PostInput| i.targets[0].options.as_ref().unwrap()["date"].clone();
    let later = Edit { post_id: id.clone(), shift_minutes: Some(48 * 60), ..Default::default() };
    let day = posts::local_date(&app, at + 2 * 86_400);
    let post = get(&app, &id).unwrap();
    assert_eq!(date(&plan(&app, &post, &later).unwrap().input), json!(day));
    // A date the person sets wins.
    let own = json!({ "date": "2020-01-01" }).as_object().unwrap().clone();
    let set = Edit { targets: vec![TargetEdit { options: Some(own), ..target_edit(&a) }], ..later };
    assert_eq!(date(&plan(&app, &post, &set).unwrap().input), "2020-01-01");

    posts::reschedule(&app, &id, at + 2 * 86_400).unwrap();
    assert_eq!(get(&app, &id).unwrap().targets[0].options["date"], json!(day));
}
