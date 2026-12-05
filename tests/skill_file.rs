//! Runs every command of `skills/sendcast/SKILL.md`, exactly as written, through a shell against a
//! test instance in remote mode.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

fn commands(skill: &str) -> Vec<String> {
    let mut out = vec![];
    let mut in_sh = false;
    for line in skill.lines() {
        if line.trim_start().starts_with("```") {
            in_sh = !in_sh && line.trim() == "```sh";
            continue;
        }
        if in_sh && line.starts_with("sendcast ") {
            out.push(line.to_string());
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_command_in_the_skill_file_runs_as_written() {
    let skill =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/skills/sendcast/SKILL.md")).unwrap();
    let cmds = commands(&skill);
    assert!(cmds.len() >= 12, "found only {} commands", cmds.len());

    let (app, _d) = sendcast::testing::test_app().await;
    let account = sendcast::testing::connect_fake(&app, "a").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let router = sendcast::server::router(app.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let (_, token) = sendcast::core::auth::create_token(&app, "skill").unwrap();
    sendcast::core::groups::create(&app, "Music", std::slice::from_ref(&account)).unwrap();

    let work = tempfile::tempdir().unwrap();
    std::fs::write(work.path().join("cover.png"), png()).unwrap();
    let bin = Path::new(env!("CARGO_BIN_EXE_sendcast")).parent().unwrap().to_path_buf();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let at = sendcast::core::time::to_rfc3339(app.clock.now() + 86_400);
    let mut vars: Vec<(String, String)> = vec![("ACCOUNT".into(), account), ("AT".into(), at)];

    for cmd in cmds {
        let mut c = Command::new("sh");
        c.arg("-c").arg(&cmd).current_dir(work.path()).env_clear();
        c.env("PATH", &path)
            .env("HOME", work.path())
            .env("SENDCAST_URL", &url)
            .env("SENDCAST_API_TOKEN", &token);
        for (k, v) in &vars {
            c.env(k, v);
        }
        let o = tokio::task::spawn_blocking(move || c.output().unwrap()).await.unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "`{cmd}` failed: {stderr}");
        let out: Value =
            serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("`{cmd}` printed no JSON: {e}"));
        assert!(!String::from_utf8_lossy(&o.stdout).contains(&token), "`{cmd}` printed the token");
        if cmd.starts_with("sendcast stage-media") {
            vars.push(("MEDIA_ID".into(), out["id"].as_str().unwrap().into()));
        }
        if cmd.starts_with("sendcast validate-post") {
            assert_eq!(out["ok"], true, "`{cmd}`: {out}");
        }
        if cmd.starts_with("sendcast schedule-post") {
            vars.push(("POST_ID".into(), out["post"]["id"].as_str().unwrap().into()));
        }
    }
}

/// A 1×1 PNG.
fn png() -> Vec<u8> {
    let b64 =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(b64).unwrap()
}
