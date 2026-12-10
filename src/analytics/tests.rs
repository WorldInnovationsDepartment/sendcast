use rusqlite::params;
use serde_json::json;

use super::*;
use crate::testing::{T0, test_app};

fn tracked(account: &str, connector: &str, ext: &str) -> NewTracked {
    NewTracked {
        account_id: account.into(),
        connector: connector.into(),
        external_id: ext.into(),
        published_at: T0 - 3600,
        ..Default::default()
    }
}

/// A published target on `account` with `result_id`, written straight to the tables.
pub(crate) fn published_target(
    app: &crate::app::App,
    account: &str,
    connector: &str,
    result_id: &str,
) -> String {
    let post = crate::new_id("post");
    let target = crate::new_id("tgt");
    app.store
        .write(|tx| {
            tx.execute(
                "INSERT INTO posts (id, content, created_at, updated_at) VALUES (?1, '{\"text\":\"hi\"}', ?2, ?2)",
                params![post, T0],
            )?;
            tx.execute(
                "INSERT INTO targets (id, post_id, account_id, connector, state, result_id, published_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'published', ?5, ?6, ?6)",
                params![target, post, account, connector, result_id, T0],
            )?;
            Ok(())
        })
        .unwrap();
    target
}

#[tokio::test]
async fn upsert_tracked_keeps_one_row_per_platform_post() {
    let (app, _d) = test_app().await;
    let (a, new_a) =
        app.store.write(|tx| upsert_tracked(tx, &tracked("acc_1", "x", "1"), T0, Some(T0 + 60))).unwrap();
    assert!(new_a);
    let mut again = tracked("acc_1", "x", "1");
    again.excerpt = Some("filled in later".into());
    let (b, new_b) = app.store.write(|tx| upsert_tracked(tx, &again, T0 + 10, None)).unwrap();
    assert_eq!((a.clone(), new_b), (b, false));
    let (excerpt, next): (Option<String>, Option<i64>) = app
        .store
        .read(|c| {
            Ok(c.query_row("SELECT excerpt, next_check_at FROM tracked_posts WHERE id = ?1", [&a], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?)
        })
        .unwrap();
    assert_eq!(excerpt.as_deref(), Some("filled in later"));
    assert_eq!(next, Some(T0 + 60), "an update does not move the schedule");
    // The same platform id on another account is another post.
    let (_, other) = app.store.write(|tx| upsert_tracked(tx, &tracked("acc_2", "x", "1"), T0, None)).unwrap();
    assert!(other);
}

#[tokio::test]
async fn duplicate_snapshot_is_ignored() {
    let (app, _d) = test_app().await;
    let (id, _) = app.store.write(|tx| upsert_tracked(tx, &tracked("acc_1", "x", "1"), T0, None)).unwrap();
    let mut numbers = Numbers { views: Some(10), reactions: Some(2), ..Default::default() };
    numbers.extra.insert("link_clicks".into(), json!(3));
    let snap =
        NewSnapshot { taken_at: T0, source: Source::Collected, import_id: None, partial: false, numbers };
    assert!(app.store.write(|tx| insert_snapshot(tx, &id, &snap)).unwrap());
    let mut dup = snap.clone();
    dup.numbers.views = Some(99);
    assert!(!app.store.write(|tx| insert_snapshot(tx, &id, &dup)).unwrap());
    let mut imported = snap.clone();
    imported.source = Source::Imported;
    assert!(
        app.store.write(|tx| insert_snapshot(tx, &id, &imported)).unwrap(),
        "another source is another snapshot"
    );
    let (views, reach, extra): (i64, Option<i64>, String) = app
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT views, reach, extra FROM post_snapshots WHERE tracked_post_id = ?1 AND source = 'collected'",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .unwrap();
    assert_eq!(views, 10, "the first snapshot stays");
    assert_eq!(reach, None, "a number the platform did not give is absent, not 0");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&extra).unwrap(), json!({"link_clicks": 3}));
}

#[tokio::test]
async fn newer_account_day_wins_and_keeps_missing_values() {
    let (app, _d) = test_app().await;
    let day =
        |followers, views| AccountDay { day: "2027-01-14".into(), followers, views, ..Default::default() };
    app.store.write(|tx| upsert_day(tx, "acc_1", &day(Some(100), Some(5)), Source::Collected, T0)).unwrap();
    app.store.write(|tx| upsert_day(tx, "acc_1", &day(Some(120), None), Source::Imported, T0 + 10)).unwrap();
    // An older import arriving late does not overwrite.
    app.store.write(|tx| upsert_day(tx, "acc_1", &day(Some(1), Some(1)), Source::Imported, T0 + 5)).unwrap();
    let row: (i64, i64, String) = app
        .store
        .read(|c| {
            Ok(c.query_row("SELECT followers, views, source FROM account_days", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?)
        })
        .unwrap();
    assert_eq!(row, (120, 5, "imported".to_string()));
}

#[tokio::test]
async fn repeated_import_is_recognised() {
    let (app, _d) = test_app().await;
    let start = ImportStart {
        account_id: "acc_1",
        sha256: "abc",
        filename: "export.xlsx",
        period_from: Some("2027-01-01"),
        period_to: Some("2027-01-14"),
    };
    let id = app.store.write(|tx| record_import(tx, &start, T0)).unwrap().expect("first import is recorded");
    app.store.write(|tx| finish_import(tx, &id, 1, 4, 2)).unwrap();
    assert_eq!(app.store.write(|tx| record_import(tx, &start, T0 + 60)).unwrap(), None);
    let found = app.store.read(|c| find_import(c, "acc_1", "abc")).unwrap().unwrap();
    assert_eq!((found.matched, found.added, found.skipped), (1, 4, 2));
    assert_eq!(found.imported_at, crate::core::time::to_rfc3339(T0));
    assert!(app.store.read(|c| find_import(c, "acc_2", "abc")).unwrap().is_none(), "per account");
}

#[tokio::test]
async fn linkedin_target_urn_matches_an_export_url() {
    let (app, _d) = test_app().await;
    let target = published_target(&app, "acc_li", "linkedin", "urn:li:share:7273001112223334445");
    let url = "https://www.linkedin.com/posts/jane-doe_sendcast-launch-share-7273001112223334445-aB1c";
    let mut p = tracked("acc_li", "linkedin", &ids::normalise("linkedin", url).unwrap());
    p.url = Some(url.into());
    let (id, _) = app.store.write(|tx| upsert_tracked(tx, &p, T0, None)).unwrap();
    let linked: Option<String> = app
        .store
        .read(|c| Ok(c.query_row("SELECT target_id FROM tracked_posts WHERE id = ?1", [&id], |r| r.get(0))?))
        .unwrap();
    assert_eq!(linked, Some(target));
    // A post Sendcast did not publish stays unlinked.
    let (other, _) = app
        .store
        .write(|tx| upsert_tracked(tx, &tracked("acc_li", "linkedin", "share:1"), T0, None))
        .unwrap();
    let linked: Option<String> = app
        .store
        .read(|c| {
            Ok(c.query_row("SELECT target_id FROM tracked_posts WHERE id = ?1", [&other], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(linked, None);
}

#[test]
fn excerpt_is_at_most_140_characters() {
    assert_eq!(excerpt("  short\n text "), "short text");
    let long = "é".repeat(300);
    assert_eq!(excerpt(&long).chars().count(), 140);
}
