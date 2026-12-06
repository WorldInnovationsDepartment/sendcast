//! A throwaway instance for the browser tests (`tests/browser`): a temporary data directory, the
//! fake connector pointed at a local stand-in platform, setup already finished, and optionally
//! some connected accounts. Prints one JSON line with what the tests need, then serves until killed.
//!
//! `cargo run --example test_instance -- [--accounts a,b] [--group Music=a,b] [--failed a]
//! [--reconnect b] [--mixed a,b,c] [--site] [--x] [--fresh]`
//! `--failed a` adds a post whose target for account `a` failed; `--mixed a,b,c` adds a post sent a
//! minute ago whose targets were published to `a`, failed on `b` and cancelled for `c`; `--reconnect b` marks account `b`
//! as needing reconnection; `--site` connects a site account (`site`) backed by a GitHub
//! stand-in; `--x` connects an X account (`x`, handle `danylo`) with no long posts; `--fresh` leaves setup unfinished and prints the one-time setup link.

use std::collections::HashMap;
use std::sync::Arc;

use sendcast::app::App;
use sendcast::config::Config;
use sendcast::connectors::Registry;
use sendcast::connectors::fake::Fake;
use sendcast::core::time::SystemClock;
use sendcast::core::{auth, groups};
use sendcast::scheduler::Scheduler;
use serde_json::json;

const PASSWORD: &str = "correct horse battery";

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let fresh = args.iter().any(|a| a == "--fresh");

    let platform = sendcast::testing::fake_platform().await;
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
    let registry = Registry::with(vec![
        Arc::new(Fake::new(&platform.base)),
        Arc::new(sendcast::connectors::git_site::GitSite::new(&github.base)),
        Arc::new(sendcast::connectors::x::X::new(&x_platform.base, &x_platform.base)),
    ]);
    let app = App::open_with(config, registry, Arc::new(SystemClock)).unwrap();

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
