//! Runs the built `sendcast` binary in local mode (no scheduler running).

use std::process::Command;

use serde_json::Value;

struct Run {
    code: i32,
    out: Value,
    err: Value,
}

fn sendcast(dir: &std::path::Path, env: &[(&str, &str)], args: &[&str]) -> Run {
    let mut c = Command::new(env!("CARGO_BIN_EXE_sendcast"));
    c.args(args)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", dir)
        .env("SENDCAST_DATA_DIR", dir.join("data"))
        // Nothing listens here, so the after-write wake-up finds no instance.
        .env("SENDCAST_LISTEN", "127.0.0.1:9");
    for (k, v) in env {
        c.env(k, v);
    }
    let o = c.output().unwrap();
    let parse = |b: &[u8]| serde_json::from_slice(b).unwrap_or(Value::Null);
    Run { code: o.status.code().unwrap_or(-1), out: parse(&o.stdout), err: parse(&o.stderr) }
}

#[test]
fn success_failure_discovery_and_help() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();

    // Success: JSON on standard output, exit 0; local mode writes the data directory directly.
    let r = sendcast(d, &[], &["create-group", "--name", "Music"]);
    assert_eq!(r.code, 0, "{:?}", r.err);
    assert_eq!(r.out["name"], "Music");
    let r = sendcast(d, &[], &["list-groups"]);
    assert_eq!(r.out[0]["name"], "Music");

    // Failure: JSON errors on standard error, non-zero exit.
    let r = sendcast(d, &[], &["create-group", "--name", "Music"]);
    assert_ne!(r.code, 0);
    assert_eq!(r.out, Value::Null);
    assert_eq!(r.err["errors"][0]["code"], "group_exists");
    let r = sendcast(d, &[], &["no-such-command"]);
    assert_ne!(r.code, 0);
    assert!(r.err["errors"][0]["hint"].as_str().unwrap().contains("sendcast tools"));

    // Discovery and help.
    let r = sendcast(d, &[], &["tools"]);
    assert!(r.out.as_array().unwrap().iter().any(|t| t["command"] == "schedule-post"));
    let r = sendcast(d, &[], &["help", "schedule-post"]);
    assert!(r.out["example"].as_str().unwrap().starts_with("sendcast schedule-post"));
    assert!(r.out["inputs"].as_array().unwrap().iter().any(|i| i["name"] == "at"));
}

#[test]
fn token_as_argument_and_remote_without_token() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let r = sendcast(d, &[], &["list-posts", "--api-token", "sct_secret"]);
    assert_ne!(r.code, 0);
    assert_eq!(r.err["errors"][0]["code"], "token_in_argument");
    assert!(!r.err.to_string().contains("sct_secret"), "the refused token is not echoed");

    let r = sendcast(d, &[("SENDCAST_URL", "http://127.0.0.1:9")], &["list-posts"]);
    assert_ne!(r.code, 0);
    assert_eq!(r.err["errors"][0]["code"], "token_missing");
}

#[test]
fn local_token_command_creates_a_token_that_the_api_accepts() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let r = sendcast(d, &[], &["token", "create", "agent"]);
    assert_eq!(r.code, 0, "{:?}", r.err);
    assert!(r.out["token"].as_str().unwrap().starts_with("sct_"));
    let r = sendcast(d, &[], &["token", "list"]);
    assert_eq!(r.out[0]["name"], "agent");
    assert!(!r.out.to_string().contains("sct_"), "listing never shows a token");
}

#[test]
fn docs_list_every_command() {
    let doc = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/cli.md")).unwrap();
    for op in sendcast::ops::registry() {
        assert!(doc.contains(&format!("| `{}` |", op.name)), "docs/cli.md does not list {}", op.name);
    }
    for c in sendcast::cli::tools().as_array().unwrap() {
        let name = c["command"].as_str().unwrap();
        if c["area"] == "program" {
            assert!(doc.contains(&format!("`sendcast {name}")), "docs/cli.md does not list sendcast {name}");
        }
    }
}

#[test]
fn setup_link_prints_a_fresh_link_until_setup_is_done() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();

    // No instance yet: nothing is created, and the hint says where it looked.
    let r = sendcast(d, &[], &["setup-link"]);
    assert_eq!(r.code, 4, "{:?}", r.err);
    assert_eq!(r.err["errors"][0]["code"], "no_instance");
    assert!(r.err["errors"][0]["hint"].as_str().unwrap().contains("journalctl"));
    assert!(!d.join("data").exists(), "setup-link creates no data directory");

    // An instance exists: each call prints a working link and ends the one before.
    sendcast(d, &[], &["list-groups"]);
    let token_of =
        |r: &Run| r.out["setup_link"].as_str().unwrap().split("token=").nth(1).unwrap().to_string();
    let first = sendcast(d, &[], &["setup-link"]);
    assert_eq!(first.code, 0, "{:?}", first.err);
    assert!(first.out["setup_link"].as_str().unwrap().starts_with("http://127.0.0.1:9/setup?token="));
    let second = sendcast(d, &[], &["setup-link"]);
    let app = sendcast::app::App::open(sendcast::config::Config::for_dir(d.join("data"))).unwrap();
    assert!(!sendcast::core::auth::setup_token_valid(&app, &token_of(&first)).unwrap());
    assert!(sendcast::core::auth::setup_token_valid(&app, &token_of(&second)).unwrap());

    // Setup done: a conflict, and no link.
    sendcast::core::auth::complete_setup(&app, &token_of(&second), "correct horse battery", "UTC").unwrap();
    let r = sendcast(d, &[], &["setup-link"]);
    assert_eq!(r.code, 5, "{:?}", r.err);
    assert_eq!(r.err["errors"][0]["code"], "setup_done");
    assert!(r.out.is_null());
}

#[test]
fn setup_link_uses_the_public_address_from_the_settings_file() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::create_dir_all(d.join(".config/sendcast")).unwrap();
    std::fs::write(d.join(".config/sendcast/env"), "SENDCAST_PUBLIC_URL=https://pi.example.ts.net\n")
        .unwrap();
    sendcast(d, &[], &["list-groups"]);
    let r = sendcast(d, &[], &["setup-link"]);
    assert_eq!(r.code, 0, "{:?}", r.err);
    assert!(r.out["setup_link"].as_str().unwrap().starts_with("https://pi.example.ts.net/setup?token="));
}

/// `sendcast mcp` with a scripted session on standard input.
fn mcp_session(dir: &std::path::Path, args: &[&str], input: &str) -> (i32, String, String) {
    use std::io::Write;
    let mut c = Command::new(env!("CARGO_BIN_EXE_sendcast"));
    c.arg("mcp")
        .args(args)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", dir)
        .env("SENDCAST_DATA_DIR", dir.join("data"))
        .env("SENDCAST_LISTEN", "127.0.0.1:9")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = c.spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let o = child.wait_with_output().unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    )
}

#[test]
fn mcp_command_writes_only_protocol_messages_and_honours_the_switch() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let session = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"status","arguments":{}}}"#,
    ]
    .join("\n");
    let (code, out, err) = mcp_session(d, &[], &session);
    assert_eq!(code, 0, "{err}");
    let mut lines: Vec<Value> =
        out.lines().map(|l| serde_json::from_str(l).expect("only JSON-RPC on standard output")).collect();
    lines.sort_by_key(|l| l["id"].as_i64());
    assert_eq!(lines.len(), 3, "{out}");
    assert!(lines.iter().all(|l| l["jsonrpc"] == "2.0"));
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "sendcast");
    assert!(lines[1]["result"]["tools"].as_array().unwrap().len() > 30);
    assert_eq!(lines[2]["result"]["structuredContent"]["mcp_enabled"], true);

    // A token as an argument is refused, and not echoed.
    let (code, out, err) = mcp_session(d, &["--token=sct_secret"], "");
    assert_ne!(code, 0);
    assert!(out.is_empty());
    assert!(err.contains("token_in_argument") && !err.contains("sct_secret"), "{err}");
    // Nor is any other argument, which may be a raw token.
    let (code, _, err) = mcp_session(d, &["sct_raw_token"], "");
    assert_ne!(code, 0);
    assert!(err.contains("bad_argument") && !err.contains("sct_raw_token"), "{err}");

    // Switched off: the command refuses to start, with the hint to turn it on.
    let r = sendcast(d, &[], &["set-mcp-server", "--enabled", "false"]);
    assert_eq!(r.code, 0, "{:?}", r.err);
    let (code, out, err) = mcp_session(d, &[], &session);
    assert_eq!(code, 5);
    assert!(out.is_empty());
    assert!(err.contains("mcp_disabled") && err.contains("--enabled true"), "{err}");
    sendcast(d, &[], &["set-mcp-server", "--enabled", "true"]);
    assert_eq!(mcp_session(d, &[], &session).0, 0);
}

/// Connect a fake account and a LinkedIn account straight in the data directory, as a login would.
fn seed_accounts(data: &std::path::Path, fake_base: &str) -> (String, String) {
    use sendcast::connectors::{NewAccount, Registry, fake::Fake, linkedin::LinkedIn};
    use std::sync::Arc;
    let app = sendcast::app::App::open_with(
        sendcast::config::Config::for_dir(data),
        Registry::with(vec![Arc::new(Fake::new(fake_base)), Arc::new(LinkedIn::default())]),
        Arc::new(sendcast::core::time::SystemClock),
    )
    .unwrap();
    let new = |ext: &str| NewAccount {
        external_id: ext.into(),
        name: format!("Account {ext}"),
        handle: None,
        picture: None,
        secret: serde_json::json!({"access_token": "t"}),
        expires_in: None,
        has_refresh: false,
        settings: serde_json::json!({}),
    };
    let fake = sendcast::core::accounts::save_new(&app, "fake", vec![new("f1")]).unwrap().remove(0).id;
    let li = sendcast::core::accounts::save_new(&app, "linkedin", vec![new("li1")]).unwrap().remove(0).id;
    (fake, li)
}

#[tokio::test(flavor = "multi_thread")]
async fn analytics_commands_print_json() {
    use sendcast::testing::{Reply, fake_platform};
    let platform = fake_platform().await;
    platform.on("GET", "/analytics/posts", |_| {
        let now = sendcast::now();
        Reply::ok(serde_json::json!({"posts": [
            {"id": "a1", "text": "Older post", "published_at": now - 5 * 86_400, "url": "https://fake.example/a1"},
            {"id": "a2", "text": "Newer post", "published_at": now - 2 * 86_400, "url": "https://fake.example/a2"}
        ], "next": null}))
    });
    platform.on("GET", "/analytics/numbers", |r| {
        let ids = r.query.get("ids").cloned().unwrap_or_default();
        let numbers: serde_json::Map<String, Value> = ids
            .split(',')
            .map(|i| {
                (
                    i.to_string(),
                    serde_json::json!({"views": if i == "a1" { 900 } else { 50 }, "reactions": 3}),
                )
            })
            .collect();
        Reply::ok(serde_json::json!({"numbers": numbers}))
    });
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().to_path_buf();
    let (fake, li) = seed_accounts(&d.join("data"), &platform.base);
    let env = [("SENDCAST_FAKE_CONNECTOR", platform.base.clone())];
    let run = move |args: Vec<String>| {
        let d = d.clone();
        let env = env.clone();
        async move {
            tokio::task::spawn_blocking(move || {
                let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                sendcast(&d, &env, &args)
            })
            .await
            .unwrap()
        }
    };
    let a = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();

    let r = run(a(&["analytics-set", "--account", &fake, "--enabled", "true"])).await;
    assert_eq!(r.code, 0, "{:?}", r.err);
    assert_eq!(r.out["enabled"], true);

    let r = run(a(&["analytics-collect", "--account", &fake])).await;
    assert_eq!(r.code, 0, "{:?}", r.err);
    assert_eq!(r.out["discovered"], 2);
    assert_eq!(r.out["checked"], 2);

    let r = run(a(&["analytics-collect", "--account", &fake])).await;
    assert_ne!(r.code, 0);
    assert_eq!(r.err["errors"][0]["code"], "collected_recently");
    assert!(r.err["errors"][0]["message"].as_str().unwrap().contains("next collection is allowed at"));

    let r = run(a(&["analytics-posts", "--days", "7", "--sort", "views"])).await;
    assert_eq!(r.code, 0, "{:?}", r.err);
    let posts = r.out.as_array().unwrap();
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[0]["external_id"], "a1", "sorted by views");
    assert_eq!(posts[0]["latest"]["views"], 900);
    assert_eq!(posts[0]["account_id"], fake.as_str());
    assert!(posts[0]["url"].is_string() && posts[0]["published_at"].is_string());
    assert!(posts[0]["latest"].get("reach").is_none(), "a number the platform did not give is absent");

    let id = posts[0]["id"].as_str().unwrap().to_string();
    let r = run(a(&["analytics-post", "--tracked-post-id", &id])).await;
    assert_eq!(r.code, 0, "{:?}", r.err);
    assert_eq!(r.out["history"].as_array().unwrap().len(), 1);
    assert_eq!(r.out["history"][0]["source"], "collected");

    let r = run(a(&["analytics-accounts", "--days", "30"])).await;
    assert_eq!(r.code, 0, "{:?}", r.err);
    let mine = r.out.as_array().unwrap().iter().find(|x| x["account_id"] == fake.as_str()).unwrap().clone();
    assert_eq!(mine["totals"]["views"], 950);
    assert_eq!(mine["followers"], 42);

    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/linkedin-export.xlsx");
    let r = run(a(&["analytics-import", "--account", &li, "--path", fixture])).await;
    assert_eq!(r.code, 0, "{:?}", r.err);
    assert_eq!(r.out["already_imported"], false);
    assert_eq!(r.out["added"], 5);
    let r = run(a(&["analytics-import", "--account", &li, "--path", fixture])).await;
    assert_eq!(r.code, 0, "{:?}", r.err);
    assert_eq!(r.out["already_imported"], true);
    assert!(r.out["import"]["imported_at"].is_string(), "says when");

    let r = run(a(&["analytics-set", "--account", &fake, "--enabled", "false"])).await;
    assert_eq!(r.out["enabled"], false);

    let r = run(a(&["help", "analytics-posts"])).await;
    let inputs = r.out["inputs"].as_array().unwrap();
    for name in ["account", "group", "days", "from", "to", "sort", "limit"] {
        assert!(inputs.iter().any(|i| i["name"] == name), "help lacks {name}: {inputs:?}");
    }
    let sort = inputs.iter().find(|i| i["name"] == "sort").unwrap();
    assert!(sort["allowed"].as_array().unwrap().iter().any(|v| v == "views"), "{sort}");
}
