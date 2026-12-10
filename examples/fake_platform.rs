//! Runs the fake connector's stand-in platform on its own and prints its address, for the memory
//! measurement (`scripts/measure-memory.sh`) and demos. Point an instance at it with
//! `SENDCAST_FAKE_CONNECTOR=<address>`. Request bodies are counted, never kept in full.
//! Each login connects a new account (`u-1`, `u-2`, …), and each account has 60 posts from the
//! last 80 days for analytics to discover and check.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use sendcast::testing::Reply;
use serde_json::json;

#[tokio::main]
async fn main() {
    let platform = sendcast::testing::fake_platform().await;
    let logins = Arc::new(AtomicUsize::new(0));
    platform.on("GET", "/me", move |_| {
        let n = logins.fetch_add(1, Ordering::SeqCst) + 1;
        Reply::ok(json!({"id": format!("u-{n}"), "name": format!("Fake Person {n}"), "handle": format!("fake{n}"), "picture": null}))
    });
    platform.on("GET", "/analytics/posts", |_| {
        let now = chrono::Utc::now().timestamp();
        let posts: Vec<_> = (0..60)
            .map(|i| json!({"id": format!("p{i}"), "text": format!("Post number {i} with a few words of text"),
                "url": format!("https://fake.example/p{i}"), "published_at": now - i * 80 * 86_400 / 60 - 600}))
            .collect();
        Reply::ok(json!({"posts": posts, "next": null}))
    });
    println!("{}", platform.base);
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        platform.clear_log();
    }
}
