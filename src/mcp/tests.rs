use serde_json::{Value, json};

use super::*;
use crate::testing::{connect_fake, test_app};

fn req(id: i64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

#[tokio::test]
async fn initialize_agrees_on_each_supported_version_and_falls_back_to_the_newest() {
    let (app, _d) = test_app().await;
    let exec = AppExec(app);
    for v in PROTOCOL_VERSIONS {
        let r = handle(req(1, "initialize", json!({"protocolVersion": v, "capabilities": {}})), &exec)
            .await
            .unwrap();
        assert_eq!(r["result"]["protocolVersion"], *v);
        assert_eq!(r["result"]["serverInfo"]["name"], "sendcast");
        assert_eq!(r["result"]["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
        assert!(r["result"]["capabilities"]["tools"].is_object());
    }
    let r = handle(req(2, "initialize", json!({"protocolVersion": "1999-01-01"})), &exec).await.unwrap();
    assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
}

#[tokio::test]
async fn ping_notifications_and_unknown_methods() {
    let (app, _d) = test_app().await;
    let exec = AppExec(app);
    let r = handle(req(7, "ping", Value::Null), &exec).await.unwrap();
    assert_eq!(r, json!({"jsonrpc": "2.0", "id": 7, "result": {}}));
    let n = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert!(handle(n, &exec).await.is_none(), "a notification gets no answer");
    let r = handle(req(8, "resources/list", json!({})), &exec).await.unwrap();
    assert_eq!(r["error"]["code"], -32601);
    assert_eq!(r["id"], 8);
    let r = handle(json!([req(9, "ping", json!({}))]), &exec).await.unwrap();
    assert_eq!(r, json!([{"jsonrpc": "2.0", "id": 9, "result": {}}]), "a batch is answered");
    let r = handle(json!("ping"), &exec).await.unwrap();
    assert_eq!(r["error"]["code"], -32600, "a message is an object");
    let r = handle(json!({"id": 3, "method": "ping"}), &exec).await.unwrap();
    assert_eq!(r["error"]["code"], -32600, "jsonrpc is required");
}

#[tokio::test]
async fn tools_are_the_operations_but_the_switch() {
    let (app, _d) = test_app().await;
    let r = handle(req(1, "tools/list", json!({})), &AppExec(app)).await.unwrap();
    let tools = r["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    let expected: Vec<&str> =
        crate::ops::registry().iter().map(|o| o.name).filter(|n| *n != "set-mcp-server").collect();
    assert_eq!(names, expected);
    for t in tools {
        let op = crate::ops::find(t["name"].as_str().unwrap()).unwrap();
        assert_eq!(t["inputSchema"], op.input);
        assert_eq!(t["inputSchema"]["type"], "object");
        assert!(t["description"].as_str().unwrap().starts_with(op.summary));
    }
    let hint =
        |n: &str| tools.iter().find(|t| t["name"] == n).unwrap()["annotations"]["readOnlyHint"].clone();
    assert_eq!(hint("list-accounts"), true);
    assert_eq!(hint("schedule-post"), false);
}

#[tokio::test]
async fn a_call_returns_the_result_or_the_structured_errors() {
    let (app, _d) = test_app().await;
    let acc = connect_fake(&app, "a").await;
    let exec = AppExec(app.clone());

    let r =
        handle(req(1, "tools/call", json!({"name": "list-accounts", "arguments": {}})), &exec).await.unwrap();
    assert_eq!(r["result"]["isError"], false);
    let text: Value = serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let direct = crate::ops::call(app.clone(), "list-accounts", json!({})).await.unwrap();
    assert_eq!(text, direct);
    assert!(text.as_array().unwrap().iter().any(|a| a["id"] == acc.as_str()));

    // An object result also comes as structured content; no arguments means none.
    let r = handle(req(2, "tools/call", json!({"name": "status"})), &exec).await.unwrap();
    assert_eq!(r["result"]["structuredContent"]["mcp_enabled"], true);

    let r = handle(
        req(
            3,
            "tools/call",
            json!({"name": "validate-post", "arguments": {"text": "hi", "accounts": ["acc_nope"]}}),
        ),
        &exec,
    )
    .await
    .unwrap();
    assert_eq!(r["result"]["isError"], true);
    let errs: Value = serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(errs["errors"][0]["code"], "unknown_account");
    assert!(errs["errors"][0]["hint"].as_str().unwrap().contains("list-accounts"));
}

#[tokio::test]
async fn unknown_tools_and_the_switch_are_protocol_errors() {
    let (app, _d) = test_app().await;
    let exec = AppExec(app.clone());
    for name in ["no-such-tool", "set-mcp-server"] {
        let r = handle(req(1, "tools/call", json!({"name": name, "arguments": {"enabled": false}})), &exec)
            .await
            .unwrap();
        assert_eq!(r["error"]["code"], -32602, "{name}");
        assert!(r["error"]["message"].as_str().unwrap().contains(name));
    }
    assert!(app.mcp_enabled(), "the switch was not reachable");
}

// ---- over HTTP

async fn serve_instance(app: std::sync::Arc<crate::app::App>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = crate::server::router(app);
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    base
}

#[tokio::test]
async fn http_needs_a_token_answers_json_and_202_for_notifications() {
    let (app, _d) = test_app().await;
    let base = serve_instance(app.clone()).await;
    let (_, token) = crate::core::auth::create_token(&app, "claude").unwrap();
    let http = reqwest::Client::new();
    let url = format!("{base}/mcp");

    let r = http.post(&url).bearer_auth(&token).json(&req(1, "tools/list", json!({}))).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.headers()["content-type"].to_str().unwrap().starts_with("application/json"));
    let body: Value = r.json().await.unwrap();
    assert!(body["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "schedule-post"));

    let n = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let r = http.post(&url).bearer_auth(&token).json(&n).send().await.unwrap();
    assert_eq!(r.status(), 202);
    assert!(r.bytes().await.unwrap().is_empty());

    // No token: 401 with a hint on getting one.
    let r = http.post(&url).json(&req(1, "ping", json!({}))).send().await.unwrap();
    assert_eq!(r.status(), 401);
    let body: Value = r.json().await.unwrap();
    assert!(body["errors"][0]["hint"].as_str().unwrap().contains("token"));
    let r = http.post(&url).bearer_auth("sct_wrong").json(&req(1, "ping", json!({}))).send().await.unwrap();
    assert_eq!(r.status(), 401);

    // A signed-in browser session is not enough, even from the instance's own page.
    let session = crate::core::auth::new_session(&app).unwrap();
    let r = http
        .post(&url)
        .header("cookie", format!("{}={session}", crate::api::SESSION_COOKIE))
        .header("origin", &base)
        .json(&req(1, "ping", json!({})))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    // Another site's page is refused even with a token.
    let r = http
        .post(&url)
        .bearer_auth(&token)
        .header("origin", "https://evil.example")
        .json(&req(1, "ping", json!({})))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    // Protocol version header, broken JSON, and no event stream.
    let r = http
        .post(&url)
        .bearer_auth(&token)
        .header("mcp-protocol-version", "1999-01-01")
        .json(&req(1, "ping", json!({})))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    let r = http
        .post(&url)
        .bearer_auth(&token)
        .header("mcp-protocol-version", "2025-06-18")
        .json(&req(1, "ping", json!({})))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let r = http.post(&url).bearer_auth(&token).body("{nope").send().await.unwrap();
    assert_eq!(r.status(), 400);
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["error"]["code"], -32700);
    let r = http.get(&url).bearer_auth(&token).send().await.unwrap();
    assert_eq!(r.status(), 405);
}

#[tokio::test]
async fn http_refuses_while_switched_off_and_works_again_when_on() {
    let (app, _d) = test_app().await;
    let base = serve_instance(app.clone()).await;
    let (_, token) = crate::core::auth::create_token(&app, "claude").unwrap();
    let http = reqwest::Client::new();
    let ping = || http.post(format!("{base}/mcp")).bearer_auth(&token).json(&req(1, "ping", json!({})));

    crate::ops::call(app.clone(), "set-mcp-server", json!({"enabled": false})).await.unwrap();
    let r = ping().send().await.unwrap();
    assert_eq!(r.status(), 409);
    let body: Value = r.json().await.unwrap();
    assert_eq!(body["errors"][0]["code"], "mcp_disabled");
    assert!(body["errors"][0]["hint"].as_str().unwrap().contains("set-mcp-server --enabled true"));
    // Without a token, the switch is not even revealed.
    let r = http.post(format!("{base}/mcp")).json(&req(1, "ping", json!({}))).send().await.unwrap();
    assert_eq!(r.status(), 401);

    crate::ops::call(app.clone(), "set-mcp-server", json!({"enabled": true})).await.unwrap();
    assert_eq!(ping().send().await.unwrap().status(), 200);
}

// ---- over standard input and output

/// Feed lines to the stdio loop and parse every line it writes. Answers come out as they are
/// ready, so they are sorted by id; the parse error (id null) comes last.
async fn drive(exec: std::sync::Arc<dyn Exec>, messages: &[Value]) -> Vec<Value> {
    let mut input = String::new();
    for m in messages {
        input.push_str(&m.to_string());
        input.push('\n');
    }
    input.push_str("not json\n\n");
    let mut out = Vec::new();
    stdio::serve(exec, tokio::io::BufReader::new(input.as_bytes()), &mut out).await.unwrap();
    let mut lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).expect("every line on standard output is JSON"))
        .collect();
    lines.sort_by_key(|l| l["id"].as_i64().unwrap_or(i64::MAX));
    lines
}

#[tokio::test]
async fn stdio_answers_line_by_line_on_the_local_data_folder() {
    let (app, _d) = test_app().await;
    let out = drive(
        std::sync::Arc::new(stdio::LocalExec(app.clone())),
        &[
            req(1, "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}})),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            req(2, "tools/list", json!({})),
            req(3, "tools/call", json!({"name": "create-group", "arguments": {"name": "Music"}})),
        ],
    )
    .await;
    assert_eq!(out.len(), 4, "the notification has no answer, broken JSON has one: {out:?}");
    assert_eq!(out[0]["id"], 1);
    assert_eq!(out[1]["id"], 2);
    assert_eq!(out[2]["result"]["isError"], false);
    assert_eq!(out[3]["error"]["code"], -32700);
    assert_eq!(crate::core::groups::list(&app).unwrap()[0].name, "Music");
}

#[tokio::test]
async fn stdio_against_an_instance_stages_a_local_file_and_schedules_with_it() {
    let (app, _d) = test_app().await;
    let acc = connect_fake(&app, "a").await;
    let base = serve_instance(app.clone()).await;
    let (_, token) = crate::core::auth::create_token(&app, "claude").unwrap();
    let target = crate::cli::Target::Remote { url: base, token };
    let exec = stdio::exec_for(target).await.unwrap();

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cover.png");
    std::fs::write(&file, crate::media::tests::sample_png(4, 3)).unwrap();
    let out = drive(
        exec.clone(),
        &[req(
            1,
            "tools/call",
            json!({"name": "stage-media", "arguments": {"path": file, "alt": "A cover"}}),
        )],
    )
    .await;
    let media_id = out[0]["result"]["structuredContent"]["id"].as_str().expect("staged").to_string();
    assert!(app.media.get(&app.store, &media_id).is_ok(), "the file reached the instance");

    let at = crate::core::time::to_rfc3339(app.clock.now() + 3600);
    let out = drive(
        exec.clone(),
        &[req(
            2,
            "tools/call",
            json!({"name": "schedule-post", "arguments": {"text": "Out now", "accounts": [acc], "media": [{"id": media_id}], "at": at}}),
        )],
    )
    .await;
    let post = &out[0]["result"]["structuredContent"]["post"];
    assert_eq!(post["text"], "Out now");
    assert_eq!(post["media"][0]["id"], media_id.as_str());
}

#[tokio::test]
async fn stdio_refuses_to_start_while_switched_off() {
    let (app, _d) = test_app().await;
    let base = serve_instance(app.clone()).await;
    let (_, token) = crate::core::auth::create_token(&app, "claude").unwrap();
    app.set_mcp_enabled(false).unwrap();
    let target = crate::cli::Target::Remote { url: base.clone(), token: token.clone() };
    let e = stdio::exec_for(target).await.err().expect("refused");
    assert_eq!(e.errors[0].code, "mcp_disabled");
    app.set_mcp_enabled(true).unwrap();
    assert!(stdio::exec_for(crate::cli::Target::Remote { url: base, token }).await.is_ok());
}

// ---- review fixes: batches, arguments, origin, a running session, a slow call

#[tokio::test]
async fn a_batch_gets_one_answer_per_request_and_none_for_notifications_only() {
    let (app, _d) = test_app().await;
    let exec = AppExec(app.clone());
    let batch = json!([
        req(1, "ping", json!({})),
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        req(2, "tools/call", json!({"name": "status", "arguments": {}})),
    ]);
    let r = handle(batch, &exec).await.unwrap();
    let r = r.as_array().unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!(r[0]["id"], 1);
    assert_eq!(r[1]["result"]["isError"], false);
    assert!(
        handle(json!([{"jsonrpc": "2.0", "method": "notifications/initialized"}]), &exec).await.is_none()
    );
    assert_eq!(handle(json!([]), &exec).await.unwrap()["error"]["code"], -32600);
}

#[tokio::test]
async fn tool_arguments_must_be_an_object() {
    let (app, _d) = test_app().await;
    let exec = AppExec(app.clone());
    let before = app.setting("time_zone").unwrap();
    for args in [json!(["Pacific/Auckland"]), json!("Pacific/Auckland"), json!(3)] {
        let r = handle(req(1, "tools/call", json!({"name": "set-time-zone", "arguments": args})), &exec)
            .await
            .unwrap();
        assert_eq!(r["error"]["code"], -32602, "{args}");
    }
    assert_eq!(app.setting("time_zone").unwrap(), before, "nothing changed");
}

#[tokio::test]
async fn http_trusts_only_the_public_address_as_origin() {
    let (app, _d) = test_app().await;
    let base = serve_instance(app.clone()).await;
    let (_, token) = crate::core::auth::create_token(&app, "claude").unwrap();
    let http = reqwest::Client::new();
    let ping = |origin: &str| {
        http.post(format!("{base}/mcp"))
            .bearer_auth(&token)
            .header("origin", origin.to_string())
            .json(&req(1, "ping", json!({})))
            .send()
    };
    // The Origin matches the Host it was sent to, but not the configured address: refused.
    assert_ne!(base, app.config.public_url);
    assert_eq!(ping(&base).await.unwrap().status(), 403);
    assert_eq!(ping(&app.config.public_url).await.unwrap().status(), 200);
}

#[tokio::test]
async fn turning_mcp_off_reaches_a_running_stdio_session() {
    let (app, _d) = test_app().await;
    let exec: std::sync::Arc<dyn Exec> = std::sync::Arc::new(stdio::LocalExec(app.clone()));
    let status = crate::ops::find("status").unwrap();
    assert!(exec.call(status, json!({})).await.is_ok());
    app.set_mcp_enabled(false).unwrap();
    let e = exec.call(status, json!({})).await.expect_err("refused once off");
    assert_eq!(e.errors[0].code, "mcp_disabled");

    // Against an instance too.
    app.set_mcp_enabled(true).unwrap();
    let base = serve_instance(app.clone()).await;
    let (_, token) = crate::core::auth::create_token(&app, "claude").unwrap();
    let exec = stdio::exec_for(crate::cli::Target::Remote { url: base, token }).await.unwrap();
    app.set_mcp_enabled(false).unwrap();
    let e = exec.call(status, json!({})).await.expect_err("refused once off");
    assert_eq!(e.errors[0].code, "mcp_disabled");
}

/// An executor whose calls take until they are released.
struct Slow(std::sync::Arc<tokio::sync::Notify>);

impl Exec for Slow {
    fn call<'a>(&'a self, _op: &'static Op, _input: Value) -> ExecFuture<'a> {
        Box::pin(async move {
            self.0.notified().await;
            Ok(json!({"done": true}))
        })
    }
}

#[tokio::test]
async fn stdio_answers_a_ping_while_a_tool_call_is_still_running() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let release = std::sync::Arc::new(tokio::sync::Notify::new());
    let exec: std::sync::Arc<dyn Exec> = std::sync::Arc::new(Slow(release.clone()));
    let (mut to_server, server_in) = tokio::io::duplex(4096);
    let (server_out, from_server) = tokio::io::duplex(4096);
    let server = tokio::spawn(stdio::serve(exec, tokio::io::BufReader::new(server_in), server_out));
    let mut answers = tokio::io::BufReader::new(from_server).lines();

    let call = req(1, "tools/call", json!({"name": "stage-media", "arguments": {}}));
    to_server.write_all(format!("{call}\n{}\n", req(2, "ping", json!({}))).as_bytes()).await.unwrap();
    let first: Value = serde_json::from_str(&answers.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(first["id"], 2, "the ping is answered while the call runs");

    release.notify_one();
    let second: Value = serde_json::from_str(&answers.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(second["id"], 1);
    assert_eq!(second["result"]["structuredContent"]["done"], true);
    drop(to_server);
    server.await.unwrap().unwrap();
}

// ---- files from the client's own machine

#[tokio::test]
async fn instructions_and_a_missing_path_point_at_upload_links() {
    let (app, _d) = test_app().await;
    let exec = AppExec(app);
    let r =
        handle(req(1, "initialize", json!({"protocolVersion": PROTOCOL_VERSIONS[0]})), &exec).await.unwrap();
    assert!(r["result"]["instructions"].as_str().unwrap().contains("create-upload-link"));
    let call = json!({"name": "stage-media", "arguments": {"path": "/Users/someone/Downloads/cover.png"}});
    let r = handle(req(2, "tools/call", call), &exec).await.unwrap();
    assert_eq!(r["result"]["isError"], true);
    let errors: Value = serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(errors["errors"][0]["code"], "file_unreadable");
    let hint = errors["errors"][0]["hint"].as_str().unwrap();
    assert!(hint.contains("machine running Sendcast") && hint.contains("create-upload-link"), "{hint}");
}

#[tokio::test]
async fn http_client_uploads_a_local_file_through_a_link_and_schedules_with_it() {
    let (app, _d) = test_app().await;
    let acc = connect_fake(&app, "a").await;
    let base = serve_instance(app.clone()).await;
    let (_, token) = crate::core::auth::create_token(&app, "claude").unwrap();
    let http = reqwest::Client::new();
    let mcp = |id: i64, name: &str, arguments: Value| {
        http.post(format!("{base}/mcp"))
            .bearer_auth(&token)
            .json(&req(id, "tools/call", json!({"name": name, "arguments": arguments})))
            .send()
    };
    let r: Value =
        mcp(1, "create-upload-link", json!({"alt": "A cover"})).await.unwrap().json().await.unwrap();
    let link = &r["result"]["structuredContent"];
    assert!(link["command"].as_str().unwrap().contains("curl"));
    // The client's own machine: no token, only the link.
    let url = link["url"].as_str().unwrap().replacen(&app.config.public_url, &base, 1);
    let rec: Value = http
        .put(format!("{url}cover.png"))
        .body(crate::media::tests::sample_png(4, 3))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let media_id = rec["id"].as_str().expect("stored").to_string();
    assert_eq!(rec["alt"], "A cover");

    let at = crate::core::time::to_rfc3339(app.clock.now() + 3600);
    let r: Value = mcp(
        2,
        "schedule-post",
        json!({"text": "Out now", "accounts": [acc], "media": [{"id": media_id}], "at": at}),
    )
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(r["result"]["structuredContent"]["post"]["media"][0]["id"], media_id.as_str());
}
