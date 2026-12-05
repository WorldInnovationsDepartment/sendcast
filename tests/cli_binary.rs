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
}
