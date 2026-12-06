//! Whop against a stand-in serving api.whop.com and the presigned upload address.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::testing::{Reply, Standin};

async fn whop() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/oauth/token", |r| {
        let b = r.json();
        if b["grant_type"] == "refresh_token" {
            return Reply::ok(json!({"access_token": "w-at-2", "refresh_token": "w-rt-2", "expires_in": 3600, "token_type": "Bearer"}));
        }
        Reply::ok(json!({"access_token": "w-at-1", "refresh_token": "w-rt-1", "id_token": "idt", "expires_in": 3600, "token_type": "Bearer"}))
    });
    s.on("GET", "/oauth/userinfo", |_| {
        Reply::ok(json!({"sub": "user_abc", "name": "Danylo", "preferred_username": "danylo", "picture": "https://img.whop.com/p.png"}))
    });
    s.on("GET", "/api/v1/accounts", |_| {
        Reply::ok(json!({"data": [{"id": "biz_1", "title": "Trail Club"}, {"id": "biz_2", "title": "Book Nook"}], "page_info": {"has_next_page": false}}))
    });
    s.on("GET", "/api/v1/forums", |r| {
        let data = match r.query.get("account_id").map(String::as_str) {
            Some("biz_1") => json!([{"id": "frm_1", "experience": {"id": "exp_news", "name": "News"}}, {"id": "frm_2", "experience": {"id": "exp_chat", "name": "General"}}]),
            _ => json!([{"id": "frm_3", "experience": {"id": "exp_books", "name": "Reviews"}}]),
        };
        Reply::ok(json!({"data": data, "page_info": {"has_next_page": false}}))
    });
    let n = Arc::new(Mutex::new(0));
    let base = s.base.clone();
    s.on("POST", "/api/v1/files", move |_| {
        let mut n = n.lock().unwrap();
        *n += 1;
        Reply::ok(json!({
            "object": "file", "id": format!("file_{n}"), "upload_status": "pending",
            "upload_url": format!("{base}/upload/{n}?signature=s"), "upload_headers": {"Content-Type": "image/png"},
        }))
    });
    s.on("PUT", "/upload/{}", |_| Reply::json(200, Value::Null));
    s.on("GET", "/api/v1/files/{}", |r| {
        let id = r.path.rsplit('/').next().unwrap().to_string();
        Reply::ok(json!({"id": id, "upload_status": "ready"}))
    });
    s.on("POST", "/api/v1/forum_posts", |_| Reply::ok(json!({"id": "post_77", "content": "…"})));
    s
}

fn connector(s: &Standin) -> Whop {
    Whop::new(&s.base)
}

fn keys() -> AppKeys {
    AppKeys { client_id: "app_cid".into(), client_secret: "wsecret".into() }
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

fn image(dir: &std::path::Path, name: &str) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, crate::media::tests::sample_png(4, 3)).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind: MediaKind::Image,
        mime: "image/png".into(),
        size: std::fs::metadata(&path).unwrap().len(),
        width: Some(4),
        height: Some(3),
        duration_ms: None,
        alt: None,
        path: Some(path),
    }
}

fn cx(text: &str, media: Vec<MediaFile>, options: Value) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "user_abc".into(),
            name: "Danylo".into(),
            handle: Some("danylo".into()),
            settings: json!({}),
        },
        secret: json!({"access_token": "w-at-1"}),
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts: vec![Part { text: text.into(), media }],
            options,
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

async fn app_with_account(s: &Standin) -> (Arc<crate::app::App>, tempfile::TempDir, String) {
    let (app, d) = crate::testing::test_app_using(vec![Arc::new(connector(s))]).await;
    crate::core::accounts::save_app_keys(&app, "whop", "app_cid", "wsecret").unwrap();
    let new = connector(s).complete_login(&http_client(), &keys(), "https://me/cb", "c", "v").await.unwrap();
    let id = crate::core::accounts::save_new(&app, "whop", new).unwrap()[0].id.clone();
    (app, d, id)
}

#[tokio::test]
async fn login_with_pkce_saves_the_whop_user() {
    let s = whop().await;
    let c = connector(&s);
    let url = c.authorize_url(&keys(), "https://me/cb", "st", "chal").unwrap();
    let q: std::collections::HashMap<_, _> =
        reqwest::Url::parse(&url).unwrap().query_pairs().into_owned().collect();
    assert!(url.starts_with(&format!("{}/oauth/authorize?", s.base)));
    assert_eq!(q["code_challenge"], "chal");
    assert_eq!(q["scope"], "openid profile company:basic:read forum:read forum:post:create");

    let a = c.complete_login(&http_client(), &keys(), "https://me/cb", "code-1", "ver-1").await.unwrap();
    assert_eq!(a[0].external_id, "user_abc");
    assert_eq!(a[0].name, "Danylo");
    assert_eq!(a[0].handle.as_deref(), Some("danylo"));
    assert_eq!(a[0].picture.as_deref(), Some("https://img.whop.com/p.png"));
    assert_eq!(a[0].expires_in, Some(3600));
    assert!(a[0].secret.get("id_token").is_none());
    let b = s.calls("POST", "/oauth/token")[0].json();
    assert_eq!(b["code_verifier"], "ver-1");
    assert_eq!(b["client_id"], "app_cid");
}

#[tokio::test]
async fn renewal_keeps_the_rotated_refresh_token_and_a_refused_one_asks_to_reconnect() {
    let s = whop().await;
    let c = connector(&s);
    let r = c
        .refresh(&http_client(), Some(&keys()), &json!({"access_token": "w-at-1", "refresh_token": "w-rt-1"}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(r.secret["access_token"], "w-at-2");
    assert_eq!(r.secret["refresh_token"], "w-rt-2");
    s.on("POST", "/oauth/token", |_| {
        Reply::json(
            400,
            json!({"error": "invalid_grant", "error_description": "Refresh token has been revoked"}),
        )
    });
    let e =
        c.refresh(&http_client(), Some(&keys()), &json!({"refresh_token": "w-rt-old"})).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Refresh token has been revoked"), "{}", e.message);
}

#[tokio::test]
async fn the_forums_of_the_companies_are_listed_to_choose_from() {
    let s = whop().await;
    let (app, _d, acc) = app_with_account(&s).await;
    let v =
        crate::ops::call(app.clone(), "list-option-values", json!({"account_id": acc, "option": "forum"}))
            .await
            .unwrap();
    assert_eq!(
        v,
        json!([
            {"value": "exp_news", "label": "Trail Club: News"},
            {"value": "exp_chat", "label": "Trail Club: General"},
            {"value": "exp_books", "label": "Book Nook: Reviews"},
        ])
    );
    let f = &s.calls("GET", "/api/v1/forums")[0];
    assert_eq!(f.headers["authorization"], "Bearer w-at-1");
    assert_eq!(f.headers["api-version-date"], API_VERSION);

    // A forum not among them fails; a target without a forum is refused.
    let shared = PartInput { text: "hi".into(), media: vec![] };
    let c = |o: Value| Candidate { account_id: acc.clone(), target_id: None, own: None, options: o };
    let r = &validate_targets(&app, &shared, &[c(json!({"forum": "exp_other"}))], None).await[0];
    assert!(r.problems.iter().any(|p| p.code == "option_not_allowed"), "{:?}", r.problems);
    let r = &validate_targets(&app, &shared, &[c(json!({}))], None).await[0];
    assert!(r.problems.iter().any(|p| p.code == "forum_required"), "{:?}", r.problems);
    let r = &validate_targets(&app, &shared, &[c(json!({"forum": "exp_books"}))], None).await[0];
    assert!(r.problems.is_empty(), "{:?}", r.problems);
}

#[tokio::test]
async fn a_forum_post_with_images_uploads_each_once_then_posts() {
    let s = whop().await;
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx(
        "**Trail** update",
        vec![image(dir.path(), "a.png"), image(dir.path(), "b.png")],
        json!({"forum": "exp_news", "title": "Weekend"}),
    );
    let out = connector(&s).publish(&mut cx).await.unwrap();
    assert_eq!(
        out,
        Outcome::Published {
            id: "post_77".into(),
            url: Some("https://whop.com/experiences/exp_news/post_77".into())
        }
    );
    let puts = s.calls("PUT", "/upload/{}");
    assert_eq!(puts.len(), 2);
    assert_eq!(puts[0].headers["content-type"], "image/png");
    assert!(!puts[0].headers.contains_key("authorization"), "the presigned upload carries no token");
    assert_eq!(puts[0].body_len as u64, cx.content.parts[0].media[0].size);
    let post = &s.calls("POST", "/api/v1/forum_posts")[0];
    assert_eq!(
        post.json(),
        json!({"experience_id": "exp_news", "content": "**Trail** update", "title": "Weekend", "attachments": [{"id": "file_1"}, {"id": "file_2"}]})
    );
    connector(&s).publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/api/v1/forum_posts").len(), 1, "a retry posts nothing new");
    assert_eq!(s.calls("POST", "/api/v1/files").len(), 2);
}

#[tokio::test]
async fn a_file_still_processing_waits_and_the_post_follows_when_ready() {
    let s = whop().await;
    s.on_seq(
        "GET",
        "/api/v1/files/{}",
        vec![
            Reply::ok(json!({"id": "file_1", "upload_status": "processing"})),
            Reply::ok(json!({"id": "file_1", "upload_status": "ready"})),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let mut cx = cx("x", vec![image(dir.path(), "a.png")], json!({"forum": "exp_news"}));
    let out = connector(&s).publish(&mut cx).await.unwrap();
    assert_eq!(out, Outcome::Processing { poll_after_secs: 5 });
    assert!(connector(&s).nothing_sent(&cx.progress), "an upload alone is not public");
    let out = connector(&s).poll(&mut cx).await.unwrap();
    assert!(matches!(out, Outcome::Published { .. }));
    assert_eq!(s.calls("POST", "/api/v1/files").len(), 1);
}

#[tokio::test]
async fn refusals_carry_whops_message_and_a_lost_answer_is_unknown() {
    let s = whop().await;
    s.on("POST", "/api/v1/forum_posts", |_| {
        Reply::json(400, json!({"error": {"code": "parameter_invalid", "message": "You cannot post in this forum.", "type": "invalid_request_error"}}))
    });
    let mut c1 = cx("x", vec![], json!({"forum": "exp_news"}));
    let e = connector(&s).publish(&mut c1).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("You cannot post in this forum."), "{}", e.message);
    assert!(connector(&s).nothing_sent(&c1.progress));

    s.on("POST", "/api/v1/forum_posts", |_| {
        Reply::json(
            403,
            json!({"error": "insufficient_scope", "error_description": "forum:post:create is required"}),
        )
    });
    let e = connector(&s).publish(&mut c1).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut buf).await;
            drop(sock);
        }
    });
    let mut c2 = cx("x", vec![], json!({"forum": "exp_news"}));
    let e = Whop::new(&dead).publish(&mut c2).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown, "{e:?}");
    assert!(!connector(&s).nothing_sent(&c2.progress));
}
