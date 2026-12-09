//! A throwaway instance for the browser tests (`tests/browser`): a temporary data directory, the
//! fake connector pointed at a local stand-in platform, setup already finished, and optionally
//! some connected accounts. Prints one JSON line with what the tests need, then serves until killed.
//!
//! `cargo run --example test_instance -- [--accounts a,b] [--group Music=a,b] [--failed a]
//! [--reconnect b] [--mixed a,b,c] [--site] [--x] [--catalogue] [--fresh]`
//! `--failed a` adds a post whose target for account `a` failed; `--mixed a,b,c` adds a post sent a
//! minute ago whose targets were published to `a`, failed on `b` and cancelled for `c`; `--reconnect b` marks account `b`
//! as needing reconnection; `--site` connects a site account (`site`) backed by a GitHub
//! stand-in; `--boards-down` makes the fake platform's board list fail; `--x` connects an X account (`x`, handle `danylo`) with no long posts; `--fresh` leaves setup unfinished and prints the one-time setup link.
//! `--catalogue` connects one account each of Mastodon (`mastodon`, through its credentials
//! check), Pinterest (`pinterest`, boards from the platform) and Facebook Page (`facebook`, a Page
//! of an account choice), each against its own stand-in. Every stand-in, the fake platform
//! included, then answers `GET /_received` with the requests it received, and their addresses
//! are printed under `standins`.
//! `--images` sets up two image providers: a stand-in `codex` that makes a 384x256 PNG after
//! `--image-delay` seconds (2 by default) and a stand-in `agy` that ends without an image. Without
//! it no image provider is ready: CLIs on this machine are never looked for, unless
//! `--machine-clis` is given (for recording demos with the real codex or agy). Without it codex
//! has two stand-in skills, `blog-covers` and `imagegen`.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use sendcast::app::App;
use sendcast::config::Config;
use sendcast::connectors::Registry;
use sendcast::connectors::fake::Fake;
use sendcast::core::time::SystemClock;
use sendcast::core::{auth, groups};
use sendcast::scheduler::Scheduler;
use sendcast::testing::{Reply, Standin};
use serde_json::{Value, json};

const PASSWORD: &str = "correct horse battery";

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let fresh = args.iter().any(|a| a == "--fresh");

    let platform = sendcast::testing::fake_platform().await;
    if args.iter().any(|a| a == "--boards-down") {
        platform.on("GET", "/boards", |_| sendcast::testing::Reply::json(503, json!({"error": "down"})));
    }
    let dir = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("http://{addr}");
    let vars = HashMap::from([
        ("SENDCAST_DATA_DIR".to_string(), dir.path().display().to_string()),
        ("SENDCAST_LISTEN".to_string(), addr.to_string()),
        ("SENDCAST_PUBLIC_URL".to_string(), url.clone()),
        ("SENDCAST_TIME_ZONE".to_string(), "Europe/Kyiv".to_string()),
    ]);
    let config = Config::from_map(&vars).unwrap();
    let github = sendcast::testing::github_site().await;
    let x_platform = sendcast::testing::Standin::start().await;
    let mut connectors: Vec<Arc<dyn sendcast::connectors::Connector>> = vec![
        Arc::new(Fake::new(&platform.base)),
        Arc::new(sendcast::connectors::git_site::GitSite::new(&github.base)),
        Arc::new(sendcast::connectors::x::X::new(&x_platform.base, &x_platform.base)),
    ];
    let catalogue = if args.iter().any(|a| a == "--catalogue") {
        let c = Catalogue::start().await;
        serve_received(&platform);
        connectors.push(Arc::new(sendcast::connectors::mastodon::Mastodon));
        connectors.push(Arc::new(sendcast::connectors::pinterest::Pinterest::new(
            &c.pinterest.base,
            &c.pinterest.base,
        )));
        let f = &c.facebook.base;
        connectors.push(Arc::new(sendcast::connectors::facebook_page::FacebookPage::new(f, f, f, f)));
        Some(c)
    } else {
        None
    };
    let app = App::open_with(config, Registry::with(connectors), Arc::new(SystemClock)).unwrap();
    // Only stand-in CLIs, never the ones installed on this machine.
    let image_bin = dir.path().join("image-bin");
    std::fs::create_dir_all(&image_bin).unwrap();
    if !args.iter().any(|a| a == "--machine-clis") {
        app.images.set_search_dirs(vec![image_bin.clone()]);
        // Two stand-in codex skills, never the ones of this machine.
        let skills = dir.path().join("codex-skills");
        for (name, about) in [
            ("blog-covers", "Covers in the style of my blog: flat shapes, teal and sand, no text."),
            ("imagegen", "Generate or edit raster images."),
        ] {
            std::fs::create_dir_all(skills.join(name)).unwrap();
            std::fs::write(
                skills.join(name).join("SKILL.md"),
                format!("---\nname: {name}\ndescription: {about}\n---\n"),
            )
            .unwrap();
        }
        app.images.set_skill_dirs(vec![skills]);
    }
    if args.iter().any(|a| a == "--images") {
        let delay = arg("--image-delay").unwrap_or_else(|| "2".into());
        std::fs::write(image_bin.join("cover.png"), gradient_png(384, 256)).unwrap();
        let codex = format!(
            "#!/bin/sh\nsleep {delay}\ncp '{}' image.png\necho $$ >> image.png\necho image.png\n",
            image_bin.join("cover.png").display()
        );
        let agy = "#!/bin/sh\nsleep 1\necho 'Generating image...'\necho 'Image generation failed: the image service answered HTTP 500.'\n";
        for (name, body) in [("codex", codex.as_str()), ("agy", agy)] {
            std::fs::write(image_bin.join(name), body).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(image_bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    let link = auth::setup_link(&app).unwrap().unwrap();
    let mut out = json!({"url": url, "platform": platform.base, "password": PASSWORD});
    if fresh {
        out["setup_link"] = json!(link);
    } else {
        let token = link.split("token=").nth(1).unwrap();
        auth::complete_setup(&app, token, PASSWORD, "Europe/Kyiv").unwrap();
        let (_, api_token) = auth::create_token(&app, "browser-tests").unwrap();
        out["token"] = json!(api_token);
    }
    let mut ids = HashMap::new();
    for name in arg("--accounts").unwrap_or_default().split(',').filter(|s| !s.is_empty()) {
        ids.insert(name.to_string(), sendcast::testing::connect_fake(&app, name).await);
    }
    if args.iter().any(|a| a == "--site") {
        use sendcast::connectors::Connector;
        let new = sendcast::connectors::git_site::GitSite::new(&github.base)
            .connect_credentials(
                &app.http,
                &json!({"repository": "octo/site", "token": "ghp_test", "site_address": "https://site.example"}),
            )
            .await
            .unwrap();
        let saved = sendcast::core::accounts::save_new(&app, "git_site", new).unwrap();
        ids.insert("site".to_string(), saved[0].id.clone());
    }
    if args.iter().any(|a| a == "--x") {
        let new = sendcast::connectors::NewAccount {
            external_id: "1500".into(),
            name: "Danylo on X".into(),
            handle: Some("danylo".into()),
            picture: None,
            secret: json!({"access_token": "x-at", "refresh_token": "x-rt"}),
            expires_in: Some(7200),
            has_refresh: true,
            settings: json!({"long_posts": false}),
        };
        let saved = sendcast::core::accounts::save_new(&app, "x", vec![new]).unwrap();
        ids.insert("x".to_string(), saved[0].id.clone());
    }
    if let Some(c) = &catalogue {
        ids.extend(c.connect(&app).await);
        out["standins"] = json!({
            "fake": platform.base,
            "mastodon": c.mastodon.base,
            "pinterest": c.pinterest.base,
            "facebook": c.facebook.base,
        });
    }
    if let Some(spec) = arg("--group") {
        let (name, members) = spec.split_once('=').unwrap_or((spec.as_str(), ""));
        let members: Vec<String> = members.split(',').filter_map(|m| ids.get(m).cloned()).collect();
        groups::create(&app, name, &members).unwrap();
    }
    if let Some(name) = arg("--failed") {
        let id = &ids[&name];
        let post =
            sendcast::testing::schedule_simple(&app, &[id], "A post the platform refused", app.now() + 7200)
                .await;
        app.store
            .write(|tx| {
                tx.execute(
                    "UPDATE targets SET state = 'failed', reason = 'Fake refused the post: the text is not allowed', attempts = 1 WHERE post_id = ?1",
                    [&post],
                )?;
                Ok(())
            })
            .unwrap();
        out["failed_post"] = json!(post);
    }
    if let Some(spec) = arg("--mixed") {
        let names: Vec<&str> = spec.split(',').collect();
        let accs: Vec<&String> = names.iter().map(|n| &ids[*n]).collect();
        let post =
            sendcast::testing::schedule_simple(&app, &accs, "Sent to three places", app.now() + 3600).await;
        let at = app.now() - 60;
        app.store
            .write(|tx| {
                tx.execute("UPDATE posts SET scheduled_at = ?2 WHERE id = ?1", rusqlite::params![post, at])?;
                for (acc, state) in accs.iter().zip(["published", "failed", "cancelled"]) {
                    let published = (state == "published").then_some(at);
                    tx.execute(
                        "UPDATE targets SET state = ?3, published_at = ?4, due_at = ?5 WHERE post_id = ?1 AND account_id = ?2",
                        rusqlite::params![post, acc, state, published, at],
                    )?;
                }
                Ok(())
            })
            .unwrap();
        out["mixed_post"] = json!(post);
    }
    if let Some(name) = arg("--reconnect") {
        sendcast::core::accounts::mark_reconnect_required(&app, &ids[&name], "Fake refused the saved access")
            .unwrap();
    }
    out["accounts"] = json!(ids);
    println!("{out}");

    tokio::spawn(Scheduler::new(app.clone()).run());
    axum::serve(listener, sendcast::server::router(app)).await.unwrap();
    drop(dir);
}

/// A real, viewable PNG: a teal-to-ink diagonal gradient, uncompressed (stored deflate blocks).
fn gradient_png(w: u32, h: u32) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    }
    let mut raw = Vec::with_capacity(((w * 3 + 1) * h) as usize);
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let t = (x + y) as f32 / (w + h) as f32;
            let mix = |a: f32, b: f32| (a + (b - a) * t) as u8;
            raw.extend_from_slice(&[mix(14.0, 236.0), mix(116.0, 232.0), mix(110.0, 222.0)]);
        }
    }
    let mut z = vec![0x78, 0x01];
    for (i, block) in raw.chunks(65_535).enumerate() {
        let last = (i + 1) * 65_535 >= raw.len();
        z.push(last as u8);
        z.extend_from_slice(&(block.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        z.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Stand-ins for one credentials connector (Mastodon), one with platform values (Pinterest's
/// boards) and one with an account choice (Facebook Page), with the routes their connectors'
/// own tests use for connecting and for publishing text and images.
struct Catalogue {
    mastodon: Standin,
    pinterest: Standin,
    facebook: Standin,
}

impl Catalogue {
    async fn start() -> Catalogue {
        let mastodon = Standin::start().await;
        mastodon.on("GET", "/api/v1/accounts/verify_credentials", |r| {
            if r.headers.get("authorization").map(String::as_str) == Some("Bearer masto-token") {
                Reply::ok(json!({"id": "109", "username": "dan", "acct": "dan", "display_name": "Danylo",
                    "avatar": null, "url": "https://social.example/@dan"}))
            } else {
                Reply::json(401, json!({"error": "The access token is invalid"}))
            }
        });
        mastodon.on("GET", "/api/v2/instance", |_| {
            Reply::ok(json!({
                "domain": "social.example",
                "configuration": {
                    "statuses": {"max_characters": 500, "max_media_attachments": 4, "characters_reserved_per_url": 23},
                    "media_attachments": {
                        "supported_mime_types": ["image/jpeg", "image/png", "image/gif", "video/mp4"],
                        "description_limit": 1500, "image_size_limit": 16_777_216, "video_size_limit": 103_809_024,
                    },
                },
            }))
        });
        let n = counter();
        let base = mastodon.base.clone();
        mastodon.on("POST", "/api/v1/statuses", move |_| {
            let i = next(&n);
            Reply::ok(json!({"id": format!("11{i}"), "url": format!("{base}/@dan/11{i}")}))
        });
        let n = counter();
        mastodon.on("POST", "/api/v2/media", move |_| {
            let i = next(&n);
            Reply::ok(json!({"id": format!("M{i}"), "type": "image", "url": format!("https://files.example/M{i}.png")}))
        });

        let pinterest = Standin::start().await;
        pinterest.on("GET", "/v5/user_account", |_| {
            Reply::ok(json!({"id": "549755885175", "username": "danylo", "business_name": "Danylo Studio",
                "account_type": "BUSINESS"}))
        });
        pinterest.on("GET", "/v5/boards", |_| {
            Reply::ok(json!({"items": [{"id": "1001", "name": "Recipes"}, {"id": "1002", "name": "Travel"}],
                "bookmark": null}))
        });
        let n = counter();
        pinterest.on("POST", "/v5/pins", move |r| {
            Reply::json(
                201,
                json!({"id": format!("81374422642079588{}", next(&n)), "board_id": r.json()["board_id"]}),
            )
        });

        let facebook = Standin::start().await;
        let n = counter();
        facebook.on("POST", "/v27.0/{}/photos", move |_| Reply::ok(json!({"id": format!("ph{}", next(&n))})));
        let n = counter();
        facebook
            .on("POST", "/v27.0/{}/feed", move |_| Reply::ok(json!({"id": format!("101_900{}", next(&n))})));
        facebook.on("GET", "/v27.0/{}", |r| {
            let id = r.path.rsplit('/').next().unwrap_or_default().to_string();
            Reply::ok(json!({"id": id, "permalink_url": format!("https://www.facebook.com/page/posts/{id}")}))
        });

        for s in [&mastodon, &pinterest, &facebook] {
            serve_received(s);
        }
        Catalogue { mastodon, pinterest, facebook }
    }

    /// Connect one account of each; returns their ids by name.
    async fn connect(&self, app: &App) -> HashMap<String, String> {
        use sendcast::connectors::{Connector, NewAccount};
        use sendcast::core::accounts::save_new;
        let mut ids = HashMap::new();
        let found = sendcast::connectors::mastodon::Mastodon
            .connect_credentials(
                &app.http,
                &json!({"server": self.mastodon.base, "access_token": "masto-token"}),
            )
            .await
            .expect("the Mastodon stand-in accepts the token");
        ids.insert("mastodon".to_string(), save_new(app, "mastodon", found).unwrap()[0].id.clone());
        let pin = NewAccount {
            external_id: "549755885175".into(),
            name: "Danylo Studio".into(),
            handle: Some("danylo".into()),
            picture: None,
            secret: json!({"access_token": "pina-token"}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        };
        ids.insert("pinterest".to_string(), save_new(app, "pinterest", vec![pin]).unwrap()[0].id.clone());
        let page = NewAccount {
            external_id: "101".into(),
            name: "Danylo's Page".into(),
            handle: None,
            picture: None,
            secret: json!({"access_token": "PAGE-TOKEN-101", "page_id": "101"}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        };
        ids.insert("facebook".to_string(), save_new(app, "facebook_page", vec![page]).unwrap()[0].id.clone());
        ids
    }
}

fn counter() -> Arc<AtomicUsize> {
    Arc::new(AtomicUsize::new(0))
}

fn next(n: &AtomicUsize) -> usize {
    n.fetch_add(1, Ordering::SeqCst) + 1
}

/// Make `GET /_received` answer with every other request the stand-in received: method, path,
/// the authorization and content-type headers, the body (JSON when it parses, else text) and
/// its full size.
fn serve_received(s: &Standin) {
    let log = s.clone();
    s.on("GET", "/_received", move |_| {
        let all: Vec<Value> = log
            .requests()
            .into_iter()
            .filter(|r| r.path != "/_received")
            .map(|r| {
                let body = match r.json() {
                    Value::Null => json!(String::from_utf8_lossy(&r.body)),
                    v => v,
                };
                json!({
                    "method": r.method,
                    "path": r.path,
                    "authorization": r.headers.get("authorization"),
                    "content_type": r.headers.get("content-type"),
                    "body": body,
                    "body_len": r.body_len,
                })
            })
            .collect();
        Reply::ok(json!(all))
    });
}
