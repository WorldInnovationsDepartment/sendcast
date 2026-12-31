//! Bluesky against a stand-in serving the PDS (and entryway) and the video service.

use std::sync::{Arc, Mutex};

use base64::Engine;
use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::media::MediaKind;
use crate::testing::{Reply, Standin};

/// A JWT whose claims are `scope` and an expiry two hours away (the signature is not checked).
fn jwt(scope: &str) -> String {
    let b = |v: Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string());
    let exp = chrono::Utc::now().timestamp() + 7200;
    format!(
        "{}.{}.sig",
        b(json!({"alg": "ES256K"})),
        b(json!({"scope": scope, "sub": "did:plc:alice", "exp": exp}))
    )
}

fn session_answer(access: &str, refresh: &str) -> Value {
    json!({
        "did": "did:plc:alice", "handle": "alice.bsky.social",
        "accessJwt": access, "refreshJwt": refresh, "active": true,
    })
}

async fn bsky() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/xrpc/com.atproto.server.createSession", |r| {
        let b = r.json();
        if b["password"] == "app-pass-1234" && b["identifier"] == "alice.bsky.social" {
            Reply::ok(session_answer(&jwt("com.atproto.appPass"), "rt-0"))
        } else if b["password"] == "main-password" {
            Reply::ok(session_answer(&jwt("com.atproto.access"), "rt-main"))
        } else {
            Reply::json(
                401,
                json!({"error": "AuthenticationRequired", "message": "Invalid identifier or password"}),
            )
        }
    });
    s.on("GET", "/xrpc/app.bsky.actor.getProfile", |_| {
        Reply::ok(json!({
            "did": "did:plc:alice", "handle": "alice.bsky.social", "displayName": "Alice",
            "avatar": "https://cdn.bsky.app/img/avatar/plain/did:plc:alice/a@jpeg",
        }))
    });
    s.on("GET", "/xrpc/com.atproto.identity.resolveHandle", |r| match r.query["handle"].as_str() {
        "bob.bsky.social" => Reply::ok(json!({"did": "did:plc:bob"})),
        _ => Reply::json(400, json!({"error": "InvalidRequest", "message": "Unable to resolve handle"})),
    });
    let n = Arc::new(Mutex::new(0));
    s.on("POST", "/xrpc/com.atproto.repo.createRecord", move |r| {
        let mut n = n.lock().unwrap();
        *n += 1;
        let rkey = r.json()["rkey"].as_str().unwrap_or("x").to_string();
        Reply::ok(
            json!({"uri": format!("at://did:plc:alice/app.bsky.feed.post/{rkey}"), "cid": format!("cid{n}")}),
        )
    });
    let b = Arc::new(Mutex::new(0));
    s.on("POST", "/xrpc/com.atproto.repo.uploadBlob", move |r| {
        let mut b = b.lock().unwrap();
        *b += 1;
        let mime = r.headers.get("content-type").cloned().unwrap_or_default();
        Reply::ok(json!({"blob": {"$type": "blob", "ref": {"$link": format!("bafkblob{b}")}, "mimeType": mime, "size": r.body_len}}))
    });
    s
}

fn connector(s: &Standin) -> Bluesky {
    Bluesky::new(&s.base, &s.base)
}

fn fields(s: &Standin, password: &str) -> Value {
    json!({"identifier": "@alice.bsky.social", "app_password": password, "service": s.base})
}

struct Sink;
impl ProgressSink for Sink {
    fn save(&self, _: &Value) -> Result<(), ConnectorError> {
        Ok(())
    }
}

async fn secret(s: &Standin) -> Value {
    connector(s)
        .connect_credentials(&http_client(), &fields(s, "app-pass-1234"))
        .await
        .unwrap()
        .remove(0)
        .secret
}

async fn cx(s: &Standin, parts: Vec<Part>) -> PublishCx {
    PublishCx {
        links: Default::default(),
        http: http_client(),
        account: AccountView {
            id: "acc_1".into(),
            external_id: "did:plc:alice".into(),
            name: "Alice".into(),
            handle: Some("alice.bsky.social".into()),
            settings: json!({}),
        },
        secret: secret(s).await,
        app: None,
        content: TargetContent {
            target_id: "tgt_1".into(),
            parts,
            options: json!({}),
            publish_at: None,
            utc_offset_secs: 0,
        },
        progress: json!({}),
        sink: Arc::new(Sink),
    }
}

fn text(t: &str) -> Part {
    Part { text: t.into(), media: vec![] }
}

fn file(
    dir: &std::path::Path,
    name: &str,
    kind: MediaKind,
    mime: &str,
    size: usize,
    alt: Option<&str>,
) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, vec![1u8; size]).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind,
        mime: mime.into(),
        size: size as u64,
        width: Some(1200),
        height: Some(800),
        duration_ms: (kind == MediaKind::Video).then_some(12_000),
        alt: alt.map(String::from),
        path: Some(path),
    }
}

fn posts(s: &Standin) -> Vec<Value> {
    s.calls("POST", "/xrpc/com.atproto.repo.createRecord").iter().map(|r| r.json()).collect()
}

// ---------------------------------------------------------------------------------------------
// Login and renewal

#[tokio::test]
async fn account_connected_with_handle_and_avatar() {
    let s = bsky().await;
    let a = connector(&s).connect_credentials(&http_client(), &fields(&s, "app-pass-1234")).await.unwrap();
    let a = &a[0];
    assert_eq!(
        (a.external_id.as_str(), a.handle.as_deref(), a.name.as_str()),
        ("did:plc:alice", Some("alice.bsky.social"), "Alice")
    );
    assert_eq!(a.picture.as_deref(), Some("https://cdn.bsky.app/img/avatar/plain/did:plc:alice/a@jpeg"));
    assert!(a.has_refresh);
    assert!(a.expires_in.unwrap() > 7000, "read from the access token's expiry");
    // The leading "@" is dropped; Bluesky would read it as an email address.
    assert_eq!(
        s.calls("POST", "/xrpc/com.atproto.server.createSession")[0].json()["identifier"],
        "alice.bsky.social"
    );
    // The session and the app password are sealed; nothing secret is in the settings.
    assert_eq!(a.secret["app_password"], "app-pass-1234");
    assert_eq!(a.settings, json!({}));
}

#[tokio::test]
async fn refused_login_says_to_create_an_app_password_and_links_to_the_guide() {
    let s = bsky().await;
    let e = connector(&s).connect_credentials(&http_client(), &fields(&s, "wrong")).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(e.message.contains("Invalid identifier or password"), "the platform's message: {}", e.message);
    let hint = e.hint.unwrap();
    assert!(hint.contains("App passwords") && hint.contains("docs/connectors/bluesky.md"), "{hint}");
    assert!(!e.message.contains("wrong") && !hint.contains("wrong"), "the password is never repeated");
    // Two-factor accounts are refused the same way when the main password is used.
    s.on("POST", "/xrpc/com.atproto.server.createSession", |_| {
        Reply::json(401, json!({"error": "AuthFactorTokenRequired", "message": "A sign in code has been sent to your email address"}))
    });
    let e = connector(&s).connect_credentials(&http_client(), &fields(&s, "main")).await.unwrap_err();
    assert!(e.hint.unwrap().contains("App passwords"));
}

#[tokio::test]
async fn main_password_that_logs_in_is_not_kept() {
    let s = bsky().await;
    let e =
        connector(&s).connect_credentials(&http_client(), &fields(&s, "main-password")).await.unwrap_err();
    assert!(e.message.contains("not an app password"), "{}", e.message);
    assert!(e.hint.unwrap().contains("docs/connectors/bluesky.md"));
}

#[tokio::test]
async fn other_server_is_used_and_its_pds_is_read_from_the_did_document() {
    let pds = bsky().await;
    let entry = Standin::start().await;
    let pds_base = pds.base.clone();
    entry.on("POST", "/xrpc/com.atproto.server.createSession", move |_| {
        let mut a = session_answer(&jwt("com.atproto.appPass"), "rt-0");
        a["didDoc"] = json!({"id": "did:plc:alice", "service": [{"id": "#atproto_pds", "type": "AtprotoPersonalDataServer", "serviceEndpoint": pds_base}]});
        Reply::ok(a)
    });
    let c = Bluesky::new(&entry.base, &pds.base);
    let f = json!({"identifier": "alice.bsky.social", "app_password": "x", "service": format!("{}/", entry.base)});
    let a = c.connect_credentials(&http_client(), &f).await.unwrap().remove(0);
    assert_eq!(a.secret["service"], entry.base);
    assert_eq!(a.secret["pds"], pds.base);
    assert_eq!(
        pds.calls("GET", "/xrpc/app.bsky.actor.getProfile").len(),
        1,
        "the profile is read from the PDS"
    );
    // A plain-http address on the internet is refused before any request.
    let f = json!({"identifier": "a", "app_password": "x", "service": "http://pds.example.com"});
    assert_eq!(c.connect_credentials(&http_client(), &f).await.unwrap_err().class, ErrorClass::Invalid);
}

#[tokio::test]
async fn session_renewed_with_the_refresh_token_then_with_the_app_password() {
    let s = bsky().await;
    let c = connector(&s);
    let old = secret(&s).await;
    s.on("POST", "/xrpc/com.atproto.server.refreshSession", |r| {
        if r.headers["authorization"] == "Bearer rt-0" {
            Reply::ok(session_answer("at-renewed", "rt-1"))
        } else {
            Reply::json(400, json!({"error": "ExpiredToken", "message": "Token has expired"}))
        }
    });
    let r = c.refresh(&http_client(), None, &old).await.unwrap().unwrap();
    assert_eq!(
        (r.secret["access_token"].as_str(), r.secret["refresh_token"].as_str()),
        (Some("at-renewed"), Some("rt-1"))
    );
    assert!(r.has_refresh);
    assert_eq!(
        s.calls("POST", "/xrpc/com.atproto.server.createSession").len(),
        1,
        "no new login while the refresh token works"
    );
    // The refresh token from the renewal has expired: log in again without asking.
    let r = c.refresh(&http_client(), None, &r.secret).await.unwrap().unwrap();
    assert_eq!(r.secret["refresh_token"], "rt-0");
    let logins = s.calls("POST", "/xrpc/com.atproto.server.createSession");
    assert_eq!(logins.len(), 2);
    assert_eq!(logins[1].json()["password"], "app-pass-1234");
}

#[tokio::test]
async fn expired_access_is_a_credentials_error_so_the_scheduler_renews_it() {
    let s = bsky().await;
    s.on("POST", "/xrpc/com.atproto.repo.createRecord", |_| {
        Reply::json(400, json!({"error": "ExpiredToken", "message": "Token has expired"}))
    });
    let c = connector(&s);
    let mut cx = cx(&s, vec![text("Hello")]).await;
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Credentials);
    assert!(c.nothing_sent(&cx.progress), "a refused post is not public");
}

#[tokio::test]
async fn renewal_end_to_end_through_the_scheduler() {
    let s = bsky().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(&s))]).await;
    let new = connector(&s).connect_credentials(&http_client(), &fields(&s, "app-pass-1234")).await.unwrap();
    let acc = crate::core::accounts::save_new(&app, "bluesky", new).unwrap()[0].id.clone();
    s.on("POST", "/xrpc/com.atproto.server.refreshSession", |_| Reply::ok(session_answer("at-2", "rt-2")));
    assert!(crate::scheduler::refresh_account(&app, &acc).await.unwrap());
    let secret = crate::core::accounts::secret(&app, &acc).unwrap();
    assert_eq!(
        (secret["access_token"].as_str(), secret["refresh_token"].as_str()),
        (Some("at-2"), Some("rt-2"))
    );
}

// ---------------------------------------------------------------------------------------------
// Counting and validation

async fn report(s: &Standin, own: Vec<&str>, options: Value) -> crate::core::validation::TargetReport {
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(connector(s))]).await;
    let new = connector(s).connect_credentials(&http_client(), &fields(s, "app-pass-1234")).await.unwrap();
    let acc = crate::core::accounts::save_new(&app, "bluesky", new).unwrap()[0].id.clone();
    let own = own.into_iter().map(|t| PartInput { text: t.into(), media: vec![] }).collect();
    let c = Candidate { account_id: acc, target_id: None, own: Some(own), options };
    validate_targets(&app, &PartInput { text: String::new(), media: vec![] }, &[c], None).await.remove(0)
}

#[tokio::test]
async fn three_hundred_emoji_of_several_code_points_pass() {
    let s = bsky().await;
    // A thumbs-up with a skin tone is two code points (8 bytes) and one grapheme.
    let t: String = (0..300).map(|_| "👍🏽").collect();
    assert_eq!(t.chars().count(), 600);
    assert!(t.len() <= MAX_BYTES);
    let r = report(&s, vec![&t], json!({})).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!((r.counts[0].length, r.counts[0].limit), (300, 300));
    // One more grapheme is too long.
    let r = report(&s, vec![&format!("{t}a")], json!({})).await;
    let p = r.problems.iter().find(|p| p.code == "text_too_long").unwrap();
    assert!(p.message.contains("300") && p.message.contains("301"), "{}", p.message);
}

#[tokio::test]
async fn text_over_3000_bytes_is_refused_even_within_300_graphemes() {
    let s = bsky().await;
    let t: String = (0..300).map(|_| "👨‍👩‍👧").collect();
    let r = report(&s, vec![&t], json!({})).await;
    assert_eq!(r.counts[0].length, 300);
    let p = r.problems.iter().find(|p| p.code == "text_too_long").unwrap();
    assert!(p.message.contains("3000 bytes"), "{}", p.message);
    let r = report(&s, vec!["hi"], json!({"langs": ["en", "uk", "de", "fr"]})).await;
    assert!(r.problems.iter().any(|p| p.code == "too_many_languages"), "{:?}", r.problems);
}

// ---------------------------------------------------------------------------------------------
// Rich text

#[test]
fn facets_use_utf8_byte_offsets() {
    let t = "Ünïcödé 🎉 see https://example.com/a?b=1. thanks @bob.bsky.social! #rust, #2024 and #🦀crab";
    let spans = facets::detect(t);
    let found: Vec<(&str, &facets::Feature)> =
        spans.iter().map(|s| (&t[s.start..s.end], &s.feature)).collect();
    assert_eq!(
        found,
        vec![
            ("https://example.com/a?b=1", &facets::Feature::Link("https://example.com/a?b=1".into())),
            ("@bob.bsky.social", &facets::Feature::Mention("bob.bsky.social".into())),
            ("#rust", &facets::Feature::Tag("rust".into())),
            ("#🦀crab", &facets::Feature::Tag("🦀crab".into())),
        ]
    );
    // The link starts after 8 accented letters (2 bytes each but one) and a 4-byte emoji.
    assert_eq!(spans[0].start, t.find("https").unwrap());
    assert_eq!(spans[0].start, "Ünïcödé 🎉 see ".len());
    assert_ne!(spans[0].start, "Ünïcödé 🎉 see ".chars().count());
}

#[test]
fn facets_skip_what_is_not_a_link_mention_or_tag() {
    assert!(
        facets::detect("mail me@example.com, a#b, @nodot, http://localhost and (https://x.org)").iter().all(
            |s| {
                !matches!(&s.feature, facets::Feature::Mention(_) | facets::Feature::Tag(_))
                    && !matches!(&s.feature, facets::Feature::Link(l) if l.contains("localhost"))
            }
        )
    );
    let t = "(https://x.org/a_(b)) and https://x.org/#tag";
    let links: Vec<_> = facets::detect(t).into_iter().map(|s| t[s.start..s.end].to_string()).collect();
    assert_eq!(links, ["https://x.org/a_(b)", "https://x.org/#tag"], "a # inside a link is not a tag");
}

#[tokio::test]
async fn post_with_a_link_and_a_mention_makes_both_clickable() {
    let s = bsky().await;
    let t = "Read 📖 https://example.com/post, by @bob.bsky.social and @ghost.example.com";
    let out = connector(&s).publish(&mut cx(&s, vec![text(t)]).await).await.unwrap();
    let Outcome::Published { id, url } = out else { panic!() };
    assert!(id.starts_with("at://did:plc:alice/app.bsky.feed.post/"));
    let rkey = id.rsplit('/').next().unwrap();
    assert_eq!(rkey.len(), 13, "a TID record key");
    assert_eq!(url.unwrap(), format!("https://bsky.app/profile/alice.bsky.social/post/{rkey}"));
    let body = &posts(&s)[0];
    assert_eq!(
        (body["repo"].as_str(), body["collection"].as_str()),
        (Some("did:plc:alice"), Some("app.bsky.feed.post"))
    );
    let record = &body["record"];
    assert_eq!(record["text"], t);
    let facets = record["facets"].as_array().unwrap();
    assert_eq!(facets.len(), 2, "the handle that does not resolve stays plain text: {facets:?}");
    let slice = |f: &Value| {
        let (a, b) = (
            f["index"]["byteStart"].as_u64().unwrap() as usize,
            f["index"]["byteEnd"].as_u64().unwrap() as usize,
        );
        &t.as_bytes()[a..b]
    };
    assert_eq!(slice(&facets[0]), b"https://example.com/post");
    assert_eq!(
        facets[0]["features"][0],
        json!({"$type": "app.bsky.richtext.facet#link", "uri": "https://example.com/post"})
    );
    assert_eq!(slice(&facets[1]), b"@bob.bsky.social");
    assert_eq!(
        facets[1]["features"][0],
        json!({"$type": "app.bsky.richtext.facet#mention", "did": "did:plc:bob"})
    );
    assert!(record.get("reply").is_none() && record.get("embed").is_none());
    let auth = &s.calls("POST", "/xrpc/com.atproto.repo.createRecord")[0].headers["authorization"];
    assert!(auth.starts_with("Bearer ey"), "{auth}");
}

#[tokio::test]
async fn hashtags_and_languages_are_sent() {
    let s = bsky().await;
    let mut cx = cx(&s, vec![text("Rust #rustlang!")]).await;
    cx.content.options = json!({"langs": ["en", "uk"]});
    connector(&s).publish(&mut cx).await.unwrap();
    let record = &posts(&s)[0]["record"];
    assert_eq!(
        record["facets"][0]["features"][0],
        json!({"$type": "app.bsky.richtext.facet#tag", "tag": "rustlang"})
    );
    assert_eq!(record["facets"][0]["index"], json!({"byteStart": 5, "byteEnd": 14}));
    assert_eq!(record["langs"], json!(["en", "uk"]));
}

// ---------------------------------------------------------------------------------------------
// Threads

#[tokio::test]
async fn three_part_thread_is_a_reply_chain() {
    let s = bsky().await;
    let c = connector(&s);
    let mut cx = cx(&s, vec![text("one"), text("two"), text("three")]).await;
    let out = c.publish(&mut cx).await.unwrap();
    let posts = posts(&s);
    assert_eq!(
        posts.iter().map(|p| p["record"]["text"].as_str().unwrap()).collect::<Vec<_>>(),
        ["one", "two", "three"]
    );
    let uri =
        |i: usize| format!("at://did:plc:alice/app.bsky.feed.post/{}", posts[i]["rkey"].as_str().unwrap());
    assert!(matches!(out, Outcome::Published { ref id, .. } if *id == uri(0)));
    assert!(posts[0]["record"].get("reply").is_none());
    assert_eq!(
        posts[1]["record"]["reply"],
        json!({"root": {"uri": uri(0), "cid": "cid1"}, "parent": {"uri": uri(0), "cid": "cid1"}})
    );
    assert_eq!(
        posts[2]["record"]["reply"],
        json!({"root": {"uri": uri(0), "cid": "cid1"}, "parent": {"uri": uri(1), "cid": "cid2"}})
    );
    assert!(c.published_partly(&cx.progress));
}

#[tokio::test]
async fn a_stop_midway_makes_the_target_partial_and_a_retry_continues() {
    let s = bsky().await;
    let n = Arc::new(Mutex::new(0));
    s.on("POST", "/xrpc/com.atproto.repo.createRecord", move |r| {
        let mut n = n.lock().unwrap();
        *n += 1;
        if *n == 2 {
            return Reply::json(
                400,
                json!({"error": "InvalidRequest", "message": "Invalid app.bsky.feed.post record"}),
            );
        }
        let rkey = r.json()["rkey"].as_str().unwrap().to_string();
        Reply::ok(
            json!({"uri": format!("at://did:plc:alice/app.bsky.feed.post/{rkey}"), "cid": format!("cid{n}")}),
        )
    });
    let c = connector(&s);
    let mut cx = cx(&s, vec![text("one"), text("two"), text("three")]).await;
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(
        e.message.starts_with("part 2 of 3:") && e.message.contains("Invalid app.bsky.feed.post record"),
        "{}",
        e.message
    );
    assert!(c.published_partly(&cx.progress), "the scheduler marks the target partial");
    assert!(!c.nothing_sent(&cx.progress));
    assert_eq!(cx.progress["parts"].as_array().unwrap().len(), 1);
    // Retry: part one is not posted again; part two replies to it.
    c.publish(&mut cx).await.unwrap();
    let posts = posts(&s);
    assert_eq!(posts.len(), 4);
    assert_eq!(posts.iter().filter(|p| p["record"]["text"] == "one").count(), 1);
    let first = format!("at://did:plc:alice/app.bsky.feed.post/{}", posts[0]["rkey"].as_str().unwrap());
    assert_eq!(posts[2]["record"]["text"], "two");
    assert_eq!(posts[2]["record"]["reply"]["parent"]["uri"], first);
    assert_eq!(posts[3]["record"]["reply"]["parent"]["cid"], "cid3");
}

#[tokio::test]
async fn a_lost_answer_is_looked_up_under_its_record_key_instead_of_posting_twice() {
    let s = bsky().await;
    let c = connector(&s);
    let mut cx = cx(&s, vec![text("one"), text("two")]).await;
    cx.progress = json!({"parts": [{"uri": "at://did:plc:alice/app.bsky.feed.post/3kaaaaaaaaaa2", "cid": "c1"}], "posting": {"index": 1, "rkey": "3kbbbbbbbbbb2"}});
    assert!(!c.nothing_sent(&cx.progress), "the post may be public: the person decides");
    assert!(c.nothing_sent(&json!({"blobs": {"med_a": {"ref": "x"}}})), "uploads are not public");
    s.on("GET", "/xrpc/com.atproto.repo.getRecord", |r| {
        assert_eq!(r.query["rkey"], "3kbbbbbbbbbb2");
        Reply::ok(
            json!({"uri": "at://did:plc:alice/app.bsky.feed.post/3kbbbbbbbbbb2", "cid": "c2", "value": {}}),
        )
    });
    c.publish(&mut cx).await.unwrap();
    assert!(posts(&s).is_empty(), "it was public already");
    assert_eq!(cx.progress["parts"][1]["cid"], "c2");
    // Not found: it is posted under the same key.
    s.on("GET", "/xrpc/com.atproto.repo.getRecord", |_| {
        Reply::json(400, json!({"error": "RecordNotFound", "message": "Could not locate record"}))
    });
    cx.progress = json!({"parts": [{"uri": "at://did:plc:alice/app.bsky.feed.post/3kaaaaaaaaaa2", "cid": "c1"}], "posting": {"index": 1, "rkey": "3kbbbbbbbbbb2"}});
    c.publish(&mut cx).await.unwrap();
    assert_eq!(posts(&s)[0]["rkey"], "3kbbbbbbbbbb2");
}

#[tokio::test]
async fn a_refused_connection_is_temporary_not_unknown() {
    let s = bsky().await;
    let c = connector(&s);
    let mut cx = cx(&s, vec![text("one")]).await;
    // Point the PDS at a closed port after logging in.
    cx.secret["pds"] = json!("http://127.0.0.1:9");
    let e = c.publish(&mut cx).await.unwrap_err();
    // The connection was refused, so nothing arrived: not unknown.
    assert_eq!(e.class, ErrorClass::Temporary);
}

// ---------------------------------------------------------------------------------------------
// Media

#[tokio::test]
async fn four_images_with_alternative_text_and_aspect_ratio() {
    let s = bsky().await;
    let dir = tempfile::tempdir().unwrap();
    let imgs: Vec<MediaFile> = (1..=4)
        .map(|i| {
            file(
                dir.path(),
                &format!("{i}.jpg"),
                MediaKind::Image,
                "image/jpeg",
                3000,
                Some(&format!("Photo {i}")),
            )
        })
        .collect();
    let c = connector(&s);
    let mut cx = cx(&s, vec![Part { text: "Four".into(), media: imgs }]).await;
    c.publish(&mut cx).await.unwrap();
    let uploads = s.calls("POST", "/xrpc/com.atproto.repo.uploadBlob");
    assert_eq!(uploads.len(), 4);
    assert_eq!((uploads[0].headers["content-type"].as_str(), uploads[0].body_len), ("image/jpeg", 3000));
    let embed = &posts(&s)[0]["record"]["embed"];
    assert_eq!(embed["$type"], "app.bsky.embed.images");
    assert_eq!(embed["images"][3]["alt"], "Photo 4");
    assert_eq!(embed["images"][3]["image"]["ref"]["$link"], "bafkblob4");
    assert_eq!(embed["images"][0]["aspectRatio"], json!({"width": 1200, "height": 800}));
    // A retry after publishing uploads nothing again.
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/xrpc/com.atproto.repo.uploadBlob").len(), 4);
}

#[tokio::test]
async fn expired_upload_is_uploaded_again_on_retry() {
    let s = bsky().await;
    s.on_seq(
        "POST",
        "/xrpc/com.atproto.repo.createRecord",
        vec![
            Reply::json(400, json!({"error": "InvalidRequest", "message": "Could not find blob: bafkblob1"})),
            Reply::ok(json!({"uri": "at://did:plc:alice/app.bsky.feed.post/3k", "cid": "c"})),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let img = file(dir.path(), "a.png", MediaKind::Image, "image/png", 100, None);
    let c = connector(&s);
    let mut cx = cx(&s, vec![Part { text: "".into(), media: vec![img] }]).await;
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    c.publish(&mut cx).await.unwrap();
    assert_eq!(s.calls("POST", "/xrpc/com.atproto.repo.uploadBlob").len(), 2);
    assert_eq!(
        posts(&s)[1]["record"]["embed"]["images"][0]["alt"],
        "",
        "alt is required by the record, empty when not given"
    );
}

#[tokio::test]
async fn video_goes_through_the_video_service_with_alternative_text() {
    let s = bsky().await;
    s.on("GET", "/xrpc/com.atproto.server.getServiceAuth", |_| Reply::ok(json!({"token": "svc-token"})));
    s.on("POST", "/xrpc/app.bsky.video.uploadVideo", |_| {
        Reply::ok(json!({"jobId": "job-1", "did": "did:plc:alice", "state": "JOB_STATE_CREATED"}))
    });
    s.on_seq(
        "GET",
        "/xrpc/app.bsky.video.getJobStatus",
        vec![
            Reply::ok(json!({"jobStatus": {"jobId": "job-1", "did": "did:plc:alice", "state": "JOB_STATE_ENCODING", "progress": 40}})),
            Reply::ok(json!({"jobStatus": {"jobId": "job-1", "did": "did:plc:alice", "state": "JOB_STATE_COMPLETED",
                "blob": {"$type": "blob", "ref": {"$link": "bafkvideo"}, "mimeType": "video/mp4", "size": 900}}})),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let video =
        file(dir.path(), "clip.mp4", MediaKind::Video, "video/mp4", 2_500_000, Some("A cat on a keyboard"));
    let c = connector(&s);
    let mut cx = cx(&s, vec![Part { text: "Watch".into(), media: vec![video] }]).await;
    assert_eq!(c.publish(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 5 });
    let auth = &s.calls("GET", "/xrpc/com.atproto.server.getServiceAuth")[0];
    assert_eq!(auth.query["lxm"], "com.atproto.repo.uploadBlob");
    assert_eq!(auth.query["aud"], "did:web:127.0.0.1");
    let up = &s.calls("POST", "/xrpc/app.bsky.video.uploadVideo")[0];
    assert_eq!((up.query["did"].as_str(), up.query["name"].as_str()), ("did:plc:alice", "clip.mp4"));
    assert_eq!(up.headers["authorization"], "Bearer svc-token");
    assert_eq!((up.headers["content-type"].as_str(), up.body_len), ("video/mp4", 2_500_000));
    assert!(c.nothing_sent(&cx.progress));
    assert_eq!(c.poll(&mut cx).await.unwrap(), Outcome::Processing { poll_after_secs: 5 });
    assert!(matches!(c.poll(&mut cx).await.unwrap(), Outcome::Published { .. }));
    let embed = &posts(&s)[0]["record"]["embed"];
    assert_eq!(embed["$type"], "app.bsky.embed.video");
    assert_eq!(embed["video"]["ref"]["$link"], "bafkvideo");
    assert_eq!(embed["alt"], "A cat on a keyboard");
    assert_eq!(s.calls("POST", "/xrpc/app.bsky.video.uploadVideo").len(), 1, "uploaded once");
    assert!(s.calls("POST", "/xrpc/com.atproto.repo.uploadBlob").is_empty());
}

#[tokio::test]
async fn failed_video_processing_carries_bluesky_reason() {
    let s = bsky().await;
    s.on("GET", "/xrpc/com.atproto.server.getServiceAuth", |_| Reply::ok(json!({"token": "svc"})));
    s.on("POST", "/xrpc/app.bsky.video.uploadVideo", |_| {
        Reply::ok(json!({"jobId": "job-2", "did": "did:plc:alice", "state": "JOB_STATE_FAILED", "message": "Video is too long"}))
    });
    let dir = tempfile::tempdir().unwrap();
    let video = file(dir.path(), "long.mp4", MediaKind::Video, "video/mp4", 1000, None);
    let mut cx = cx(&s, vec![Part { text: "".into(), media: vec![video] }]).await;
    let e = connector(&s).publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("Video is too long"), "{}", e.message);
}

#[tokio::test]
async fn rate_limit_waits_for_the_reset() {
    let s = bsky().await;
    let reset = (chrono::Utc::now().timestamp() + 120).to_string();
    s.on("POST", "/xrpc/com.atproto.repo.createRecord", move |_| {
        Reply::json(429, json!({"error": "RateLimitExceeded", "message": "Rate Limit Exceeded"}))
            .header("ratelimit-reset", &reset)
    });
    let e = connector(&s).publish(&mut cx(&s, vec![text("hi")]).await).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary);
    assert!((100..=121).contains(&e.retry_after.unwrap()), "{:?}", e.retry_after);
}

#[tokio::test]
async fn a_gateway_timeout_while_posting_is_unknown_and_keeps_the_record_key() {
    let s = bsky().await;
    s.on("POST", "/xrpc/com.atproto.repo.createRecord", |_| {
        Reply::json(504, json!({"error": "GatewayTimeout"}))
    });
    let c = connector(&s);
    let mut cx = cx(&s, vec![text("hi")]).await;
    let e = c.publish(&mut cx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Unknown);
    assert!(!c.nothing_sent(&cx.progress));
    assert_eq!(cx.progress["posting"]["index"], 0);
    assert_eq!(cx.progress["posting"]["rkey"].as_str().unwrap().len(), 13);
}

#[test]
fn declaration_is_complete_and_points_to_its_guide() {
    let d = Bluesky::default().descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert_eq!(d.guide, "docs/connectors/bluesky.md");
    assert!(d.hosts.contains(&ENTERED_ADDRESS.to_string()));
    assert_eq!(d.media.max_documents, 0);
}

/// A server other than the default one, and the public directory naming `host` as alice's PDS.
async fn other_server(host: Option<&str>) -> (Standin, Standin, Bluesky) {
    let (pds, plc) = (bsky().await, Standin::start().await);
    let endpoint = host.map(String::from).unwrap_or(pds.base.clone());
    plc.on("GET", "/did:plc:alice", move |_| {
        Reply::ok(
            json!({"id": "did:plc:alice", "service": [{"id": "#atproto_pds", "serviceEndpoint": endpoint}]}),
        )
    });
    let c = Bluesky::new(SERVICE, VIDEO).with_directory(&plc.base);
    (pds, plc, c)
}

#[tokio::test]
async fn an_entered_server_must_host_the_account_it_claims() {
    let (pds, plc, c) = other_server(None).await;
    c.connect_credentials(&http_client(), &fields(&pds, "app-pass-1234")).await.unwrap();
    assert_eq!(plc.requests().len(), 1);

    let (pds, _plc, c) = other_server(Some("https://real.example.com")).await;
    let e = c.connect_credentials(&http_client(), &fields(&pds, "app-pass-1234")).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("is not the server that hosts"), "{}", e.message);
}

#[test]
fn a_pds_address_from_a_server_is_checked() {
    let entered = "https://pds.example.com";
    assert_eq!(safe_pds("https://m.host.bsky.network/", entered).unwrap(), "https://m.host.bsky.network");
    assert!(safe_pds("https://192.168.1.4", "https://192.168.1.4").is_some(), "the entered host");
    for bad in [
        "http://127.0.0.1:8080",
        "https://10.0.0.1",
        "https://169.254.169.254",
        "http://pds.example.com",
        "https://nas",
        "https://x.example/path?q=",
        "https://x.example/#",
    ] {
        assert!(safe_pds(bad, entered).is_none(), "{bad}");
    }
    let old = json!({"service": entered, "pds": "http://127.0.0.1:1", "identifier": "a", "app_password": "p",
        "did": "did:plc:a", "handle": "a", "access_token": "t", "refresh_token": "r"});
    assert_eq!(Session::from_secret(&old).unwrap_err().class, ErrorClass::Credentials);
}

#[test]
fn an_extreme_expiry_is_kept_within_a_year() {
    for exp in [i64::MAX, i64::MIN] {
        let b = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json!({"exp": exp}).to_string());
        assert!((60..=365 * 86_400).contains(&expires_in(&format!("h.{b}.s"))));
    }
}
