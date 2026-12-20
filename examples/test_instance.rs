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
//! `--analytics` gives the first two `--accounts` tracked posts with numbers (one of them published
//! by Sendcast, printed as `analytics_post`); `--linkedin` connects a LinkedIn account (`linkedin`)
//! for the export import.
//! `--comments` (with `--x` and `--site`) is for comments under published posts: X, LinkedIn,
//! LinkedIn Page and YouTube publish and comment against stand-ins, the site is served by a
//! stand-in host so its pages answer, and LinkedIn (`linkedin`), LinkedIn Page (`linkedin_page`)
//! and YouTube (`youtube`) accounts are connected with the permission to comment. Each of those
//! stand-ins answers `GET /_received`; their addresses are printed under `standins`.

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
        // Off unless `--two-factor`, so the other browser tests sign in with the password alone.
        (
            "SENDCAST_TWO_FACTOR".to_string(),
            if args.iter().any(|a| a == "--two-factor") { "on" } else { "off" }.to_string(),
        ),
    ]);
    let config = Config::from_map(&vars).unwrap();
    let github = sendcast::testing::github_site().await;
    let x_platform = sendcast::testing::Standin::start().await;
    let comments = if args.iter().any(|a| a == "--comments") {
        Some(CommentStandins::start(&x_platform).await)
    } else {
        None
    };
    let mut connectors: Vec<Arc<dyn sendcast::connectors::Connector>> = vec![
        Arc::new(Fake::new(&platform.base)),
        Arc::new(sendcast::connectors::git_site::GitSite::new(&github.base)),
        Arc::new(sendcast::connectors::x::X::new(&x_platform.base, &x_platform.base)),
    ];
    match &comments {
        Some(c) => {
            use sendcast::connectors::{linkedin::LinkedIn, linkedin_page::LinkedInPage, youtube::YouTube};
            let li = &c.linkedin.base;
            connectors.push(Arc::new(LinkedIn::new(li, li).with_comments(true)));
            connectors.push(Arc::new(LinkedInPage::new(li, li).with_comments(true)));
            connectors
                .push(Arc::new(YouTube::new(&c.youtube.base, sendcast::connectors::google::PIECE_UNIT)));
        }
        None => connectors.push(Arc::new(sendcast::connectors::linkedin::LinkedIn::default())),
    }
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
                &json!({"repository": "octo/site", "token": "ghp_test", "site_address": comments.as_ref().map_or("https://site.example".to_string(), |c| c.site.base.clone())}),
            )
            .await
            .unwrap();
        let saved = sendcast::core::accounts::save_new(&app, "git_site", new).unwrap();
        if comments.is_some() {
            // Served from a local stand-in host; shown under the name a real site would have.
            app.store
                .write(|tx| {
                    Ok(tx.execute("UPDATE accounts SET name = 'danylo.dev' WHERE id = ?1", [&saved[0].id])?)
                })
                .unwrap();
        }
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
    if let Some(c) = &comments {
        ids.extend(c.connect(&app));
        out["standins"] = json!({
            "x": x_platform.base,
            "linkedin": c.linkedin.base,
            "youtube": c.youtube.base,
            "site": c.site.base,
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
    if args.iter().any(|a| a == "--linkedin") {
        let new = sendcast::connectors::NewAccount {
            external_id: "li-person".into(),
            name: "Danylo on LinkedIn".into(),
            handle: None,
            picture: None,
            secret: json!({"access_token": "li-at"}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        };
        let saved = sendcast::core::accounts::save_new(&app, "linkedin", vec![new]).unwrap();
        ids.insert("linkedin".to_string(), saved[0].id.clone());
    }
    if args.iter().any(|a| a == "--analytics") {
        out["analytics_post"] =
            json!(seed_analytics(&app, &ids, &arg("--accounts").unwrap_or_default()).await);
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

/// Tracked posts with numbers for the first two accounts: three on the first (one published by
/// Sendcast, with three snapshots), two on the second. Returns the Sendcast one's tracked id.
async fn seed_analytics(app: &Arc<App>, ids: &HashMap<String, String>, accounts: &str) -> String {
    use sendcast::analytics::{NewSnapshot, NewTracked, Numbers, Source, insert_snapshot, upsert_tracked};
    let names: Vec<&str> = accounts.split(',').filter(|s| !s.is_empty()).collect();
    let (a, b) = (&ids[names[0]], &ids[names[1]]);
    let now = app.now();
    // A Sendcast post published to the first account two days ago, as `fx-launch`.
    let post = sendcast::testing::schedule_simple(app, &[a], "Launch day: Sendcast is out", now + 3600).await;
    app.store
        .write(|tx| {
            tx.execute(
                "UPDATE targets SET state = 'published', published_at = ?2, result_id = 'fx-launch', result_url = 'https://fake.example/p/fx-launch' WHERE post_id = ?1",
                rusqlite::params![post, now - 2 * 86_400],
            )?;
            tx.execute("UPDATE posts SET scheduled_at = ?2 WHERE id = ?1", rusqlite::params![post, now - 2 * 86_400])?;
            Ok(())
        })
        .unwrap();
    let n = |views: i64, reactions: i64| Numbers {
        views: Some(views),
        reach: None,
        reactions: Some(reactions),
        comments: Some(reactions / 4),
        shares: Some(reactions / 10),
        saves: None,
        extra: Default::default(),
    };
    // (account, id, text, days ago, snapshots as (seconds ago, numbers))
    type Seed<'a> = (&'a String, &'a str, &'a str, i64, Vec<(i64, Numbers)>);
    let posts: Vec<Seed> = vec![
        (
            a,
            "fx-launch",
            "Launch day: Sendcast is out",
            2,
            vec![(2 * 86_400 - 3600, n(120, 8)), (86_400, n(900, 40)), (3600, n(1400, 61))],
        ),
        (a, "fx-notes", "Release notes for 0.4", 5, vec![(86_400, n(310, 12))]),
        (a, "fx-old", "A post from last season", 120, vec![(86_400, n(5000, 200))]),
        (b, "fx-tour", "Studio tour video", 3, vec![(86_400, n(2600, 95))]),
        (b, "fx-poll", "Which feature next?", 6, vec![(86_400, n(75, 30))]),
    ];
    let mut launch = String::new();
    app.store
        .write(|tx| {
            for (acc, ext, text, days, snaps) in &posts {
                let published = now - days * 86_400;
                let (id, _) = upsert_tracked(
                    tx,
                    &NewTracked {
                        account_id: (*acc).clone(),
                        connector: "fake".into(),
                        external_id: ext.to_string(),
                        url: Some(format!("https://fake.example/p/{ext}")),
                        kind: Some("post".into()),
                        excerpt: Some(text.to_string()),
                        published_at: published,
                    },
                    now,
                    None,
                )?;
                for (ago, numbers) in snaps {
                    let taken = now - ago;
                    insert_snapshot(
                        tx,
                        &id,
                        &NewSnapshot {
                            taken_at: taken,
                            source: Source::Collected,
                            import_id: None,
                            partial: false,
                            numbers: numbers.clone(),
                        },
                    )?;
                }
                if *ext == "fx-launch" {
                    launch = id;
                }
            }
            Ok(())
        })
        .unwrap();
    launch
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

/// Stand-ins for comments under published posts: X's posts and replies (on the X stand-in the
/// instance already has), LinkedIn's posts and comments (members and Pages), YouTube's upload,
/// processing and comment threads, and the host serving the site's built pages.
struct CommentStandins {
    linkedin: Standin,
    youtube: Standin,
    site: Standin,
}

impl CommentStandins {
    async fn start(x: &Standin) -> CommentStandins {
        let n = counter();
        x.on("POST", "/2/tweets", move |_| {
            Reply::json(201, json!({"data": {"id": format!("190{}", next(&n)), "text": "..."}}))
        });
        serve_received(x);

        let linkedin = Standin::start().await;
        let n = counter();
        linkedin.on("POST", "/rest/posts", move |_| {
            Reply::json(201, Value::Null).header("x-restli-id", &format!("urn:li:share:700{}", next(&n)))
        });
        let n = counter();
        linkedin.on("POST", "/rest/socialActions/{}/comments", move |r| {
            let object = r.json()["object"].as_str().unwrap_or_default().to_string();
            let i = next(&n);
            Reply::json(
                201,
                json!({"id": format!("66{i}"), "commentUrn": format!("urn:li:comment:({object},66{i})")}),
            )
            .header("x-restli-id", &format!("66{i}"))
        });
        serve_received(&linkedin);

        let youtube = Standin::start().await;
        youtube.on("POST", "/upload/youtube/v3/videos", |r| {
            let host = r.headers["host"].clone();
            Reply::json(200, Value::Null)
                .header("location", &format!("http://{host}/upload/session/s1?upload_id=xyz"))
        });
        youtube.on("PUT", "/upload/session/s1", |_| {
            Reply::json(201, json!({"id": "vid1", "status": {"uploadStatus": "uploaded"}}))
        });
        youtube.on("GET", "/youtube/v3/videos", |_| {
            Reply::ok(
                json!({"items": [{"id": "vid1", "processingDetails": {"processingStatus": "succeeded"}}]}),
            )
        });
        let n = counter();
        youtube.on("POST", "/youtube/v3/commentThreads", move |_| {
            Reply::ok(json!({"id": format!("Ugx{}", next(&n))}))
        });
        serve_received(&youtube);

        // The site's host: every built page answers.
        let site = Standin::start().await;
        site.on("GET", "/blog/*", |_| Reply::ok(json!({"page": "article"})));
        serve_received(&site);
        CommentStandins { linkedin, youtube, site }
    }

    /// LinkedIn, LinkedIn Page and YouTube accounts whose logins may comment.
    fn connect(&self, app: &App) -> HashMap<String, String> {
        use sendcast::connectors::NewAccount;
        let account = |external_id: &str, name: &str, secret: Value, settings: Value| NewAccount {
            external_id: external_id.into(),
            name: name.into(),
            handle: None,
            picture: None,
            secret,
            expires_in: None,
            has_refresh: false,
            settings,
        };
        let save = |connector: &str, a: NewAccount| {
            sendcast::core::accounts::save_new(app, connector, vec![a]).unwrap()[0].id.clone()
        };
        HashMap::from([
            (
                "linkedin".to_string(),
                save(
                    "linkedin",
                    account(
                        "li-person",
                        "Danylo on LinkedIn",
                        json!({"access_token": "li-at"}),
                        json!({"granted": "openid profile w_member_social w_member_social_feed"}),
                    ),
                ),
            ),
            (
                "linkedin_page".to_string(),
                save(
                    "linkedin_page",
                    account(
                        "12345",
                        "Sendcast Page",
                        json!({"access_token": "li-at"}),
                        json!({"granted": "rw_organization_admin w_organization_social w_organization_social_feed"}),
                    ),
                ),
            ),
            (
                "youtube".to_string(),
                save(
                    "youtube",
                    account(
                        "UC1",
                        "Danylo on YouTube",
                        json!({"access_token": "ya29.a", "refresh_token": "1//rt"}),
                        json!({}),
                    ),
                ),
            ),
        ])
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
