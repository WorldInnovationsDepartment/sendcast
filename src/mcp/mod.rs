//! The MCP server: every operation of the registry offered as an MCP tool. This module handles
//! one JSON-RPC message at a time and knows nothing about transports; `http` serves it at
//! `POST /mcp` on the instance and `stdio` serves it to `sendcast mcp`. Running a tool is left
//! to an [`Exec`], so the command can run operations in-process or against a remote instance.
//!
//! Offered: `initialize`, `ping`, `tools/list`, `tools/call`. No resources, prompts, sessions or
//! server-sent events.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::app::App;
use crate::error::{Error, Problem};
use crate::ops::{self, Op};

pub mod http;
pub mod stdio;

#[cfg(test)]
mod tests;

/// Protocol versions this server speaks, newest first.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// Most messages one batch may hold.
pub const MAX_BATCH: usize = 50;

pub type ExecFuture<'a> = Pin<Box<dyn Future<Output = Result<Value, Error>> + Send + 'a>>;

/// Runs one operation for a tool call.
pub trait Exec: Send + Sync {
    fn call<'a>(&'a self, op: &'static Op, input: Value) -> ExecFuture<'a>;
}

/// Runs operations in this process on an open instance.
pub struct AppExec(pub Arc<App>);

impl Exec for AppExec {
    fn call<'a>(&'a self, op: &'static Op, input: Value) -> ExecFuture<'a> {
        Box::pin(op.call(self.0.clone(), input))
    }
}

/// The error given when the MCP server is turned off.
pub fn disabled_error() -> Error {
    Error::conflict(
        Problem::new("mcp_disabled", "The MCP server of this instance is turned off")
            .hint("Turn it on in Settings, or run `sendcast set-mcp-server --enabled true`."),
    )
}

/// The protocol version to answer with: the client's when we speak it, else our newest.
pub fn negotiate(requested: Option<&str>) -> &'static str {
    requested
        .and_then(|r| PROTOCOL_VERSIONS.iter().find(|v| **v == r).copied())
        .unwrap_or(PROTOCOL_VERSIONS[0])
}

/// The operations offered as tools: all of them but the switch that turns MCP off.
pub fn tool_ops() -> impl Iterator<Item = &'static Op> {
    ops::registry().iter().filter(|o| o.name != ops::SET_MCP_SERVER)
}

/// An operation as an MCP tool definition.
pub fn tool(op: &Op) -> Value {
    let description =
        if op.notes.is_empty() { op.summary.to_string() } else { format!("{}. {}", op.summary, op.notes) };
    json!({
        "name": op.name,
        "description": description,
        "inputSchema": op.input,
        "annotations": {"readOnlyHint": !op.writes},
    })
}

const INSTRUCTIONS: &str = "Sendcast schedules and publishes one post to several accounts. Typical flow: \
list-accounts and list-groups for ids, list-connectors for each platform's limits and options, \
stage-media for files, validate-post to check, then schedule-post (times need a UTC offset, for \
example 2027-01-10T08:00:00+02:00) or publish-now. stage-media reads a path on the machine running \
Sendcast; for a file on your own computer, call create-upload-link and run the command it returns. \
Every failed call returns errors with a code, the path of the wrong input and a hint naming the tool \
that fixes it.";

/// A JSON-RPC error response.
pub fn rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

/// The answer to text that is not JSON.
pub fn parse_error(detail: impl std::fmt::Display) -> Value {
    rpc_error(Value::Null, -32700, format!("Parse error: {detail}"))
}

fn ok(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// Handle one JSON-RPC message or a batch of them (protocol 2025-03-26 has batches). Returns
/// the response, or `None` when nothing needs an answer: a notification, a response sent by the
/// client, or a batch of only those.
pub async fn handle(msg: Value, exec: &dyn Exec) -> Option<Value> {
    let Value::Array(items) = msg else { return handle_one(msg, exec).await };
    if items.is_empty() {
        return Some(rpc_error(Value::Null, -32600, "A batch must not be empty"));
    }
    if items.len() > MAX_BATCH {
        return Some(rpc_error(
            Value::Null,
            -32600,
            format!("A batch may hold {MAX_BATCH} messages at most"),
        ));
    }
    let mut answers = Vec::new();
    for item in items {
        if let Some(a) = handle_one(item, exec).await {
            answers.push(a);
        }
    }
    (!answers.is_empty()).then_some(Value::Array(answers))
}

async fn handle_one(msg: Value, exec: &dyn Exec) -> Option<Value> {
    let Value::Object(obj) = msg else {
        return Some(rpc_error(Value::Null, -32600, "A message must be a JSON object"));
    };
    let id = obj.get("id").cloned();
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        // A response to a request we never send, or garbage with an id.
        if obj.contains_key("result") || obj.contains_key("error") {
            return None;
        }
        return Some(rpc_error(id.unwrap_or(Value::Null), -32600, "The message has no method"));
    };
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(rpc_error(id.unwrap_or(Value::Null), -32600, "jsonrpc must be \"2.0\""));
    }
    // Notifications (initialized, cancelled) need no answer.
    let id = id?;
    let params = obj.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => ok(
            id,
            json!({
                "protocolVersion": negotiate(params.get("protocolVersion").and_then(Value::as_str)),
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "sendcast", "title": "Sendcast", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS,
            }),
        ),
        "ping" => ok(id, json!({})),
        "tools/list" => ok(id, json!({"tools": tool_ops().map(tool).collect::<Vec<_>>()})),
        "tools/call" => call_tool(id, &params, exec).await,
        other => rpc_error(id, -32601, format!("Method not found: {other}")),
    })
}

async fn call_tool(id: Value, params: &Value, exec: &dyn Exec) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let Some(op) = tool_ops().find(|o| o.name == name) else {
        return rpc_error(id, -32602, format!("Unknown tool: '{name}'. List the tools with tools/list."));
    };
    let input = match params.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(v @ Value::Object(_)) => v.clone(),
        Some(_) => return rpc_error(id, -32602, "Tool arguments must be a JSON object"),
    };
    let result = match exec.call(op, input).await {
        Ok(v) => {
            let mut r = json!({
                "content": [{"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()}],
                "isError": false,
            });
            if v.is_object() {
                r["structuredContent"] = v;
            }
            r
        }
        Err(e) => json!({
            "content": [{"type": "text", "text": serde_json::to_string_pretty(&json!({"errors": e.errors})).unwrap_or_default()}],
            "isError": true,
        }),
    };
    ok(id, result)
}
