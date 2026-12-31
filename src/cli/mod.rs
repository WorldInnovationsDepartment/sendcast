//! The CLI: every operation is a command that prints JSON. Flags come from the operation's input
//! schema (`--text`, `--accounts a --accounts b`, `--targets '<json>'`); a text value starting
//! with `@` is read from that file (`@-` from standard input); `--input '<json>'` or `--input @file.json` gives the whole input.
//!
//! With `SENDCAST_URL` set the CLI calls that instance's API with the token from
//! `SENDCAST_API_TOKEN` or a protected token file; otherwise it works on the local data directory
//! and starts no scheduler.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::app::App;
use crate::config::Config;
use crate::error::{Error, ErrorKind, Problem};
use crate::ops::{self, Op};

pub const TOKEN_FLAGS: &[&str] = &["--token", "--api-token", "--api_token", "--bearer"];

/// Inputs that hold a secret. They are accepted as arguments, but other users of the machine can
/// read a running program's arguments, so examples show a file instead.
const SECRET_INPUTS: &[(&str, &str)] =
    &[("set-platform-app", "client_secret"), ("connect-account", "fields"), ("set-alerts", "url")];

fn is_secret(op: &Op, field: &str) -> bool {
    SECRET_INPUTS.contains(&(op.name, field))
}

/// An argument as an error message may show it: long ones are cut, because one in the wrong place
/// can be a token or a password.
fn shown(arg: &str) -> String {
    if arg.chars().count() <= 16 && !arg.starts_with("sct_") {
        return arg.to_string();
    }
    format!("{}...", arg.chars().take(4).collect::<String>())
}

pub fn exit_code(kind: ErrorKind) -> u8 {
    match kind {
        ErrorKind::Invalid => 2,
        ErrorKind::Unauthorized => 3,
        ErrorKind::NotFound => 4,
        ErrorKind::Conflict => 5,
        ErrorKind::TooMany => 6,
        ErrorKind::Internal => 1,
    }
}

/// Print a result on standard output.
pub fn print_ok(v: &Value) -> ExitCode {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
    ExitCode::SUCCESS
}

/// Print errors on standard error and return the matching exit status.
pub fn print_err(e: &Error) -> ExitCode {
    eprintln!("{}", serde_json::to_string_pretty(&json!({ "errors": e.errors })).unwrap_or_default());
    ExitCode::from(exit_code(e.kind))
}

fn invalid(code: &str, path: Option<&str>, msg: String, hint: Option<String>) -> Error {
    let mut p = Problem::new(code, msg);
    if let Some(path) = path {
        p = p.at(path);
    }
    if let Some(h) = hint {
        p = p.hint(h);
    }
    Error::invalid(vec![p])
}

/// The list printed by `sendcast tools`.
pub fn tools() -> Value {
    let mut list: Vec<Value> = ops::registry()
        .iter()
        .map(|o| json!({"command": o.name, "area": o.area, "purpose": o.summary}))
        .collect();
    for (c, p) in [
        ("serve", "Start the instance: web screens, API and scheduler"),
        ("backup", "Write a consistent copy of the database: sendcast backup <file>"),
        ("token", "Manage API tokens on this machine: sendcast token create <name> | list | revoke <id>"),
        ("setup-link", "Print a fresh one-time link to finish first-run setup on this machine"),
        (
            "reset-two-factor",
            "Remove the authenticator of two-step sign-in and end every session, when the phone is lost",
        ),
        (
            "mcp",
            "Serve every command as an MCP tool over standard input and output, for Claude, Cursor and other MCP clients",
        ),
        ("tools", "List every command"),
        ("help", "Show one command's inputs, defaults, allowed values and an example"),
    ] {
        list.push(json!({"command": c, "area": "program", "purpose": p}));
    }
    Value::Array(list)
}

/// A command line that runs the operation's example.
pub fn example_command(op: &Op) -> String {
    let mut s = format!("sendcast {}", op.name);
    if let Some(obj) = op.example.as_object() {
        for (k, v) in obj {
            let flag = k.replace('_', "-");
            match v {
                _ if is_secret(op, k) => s.push_str(&format!(" --{flag} @{flag}.txt")),
                Value::String(t) => s.push_str(&format!(" --{flag} {}", shell_quote(t))),
                Value::Array(items) if items.iter().all(Value::is_string) => {
                    for i in items {
                        s.push_str(&format!(" --{flag} {}", shell_quote(i.as_str().unwrap_or(""))));
                    }
                }
                other => s.push_str(&format!(" --{flag} {}", shell_quote(&other.to_string()))),
            }
        }
    }
    s
}

fn shell_quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@+=,".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

pub fn help(name: &str) -> Result<Value, Error> {
    let op = ops::find(name).ok_or_else(|| {
        Error::not_found("unknown_command", format!("There is no command '{name}'"))
            .with_hint("List commands with `sendcast tools`.")
    })?;
    let inputs: Vec<Value> = op
        .fields()
        .into_iter()
        .map(|f| {
            let mut v = serde_json::to_value(&f).unwrap_or_default();
            v["flag"] = json!(format!("--{}", f.name.replace('_', "-")));
            v
        })
        .collect();
    Ok(json!({
        "command": op.name,
        "purpose": op.summary,
        "notes": op.notes,
        "inputs": inputs,
        "example": example_command(op),
        "example_input": op.example,
        "output_schema": op.output,
    }))
}

/// Turn command-line flags into an operation's JSON input.
pub fn parse_flags(op: &Op, args: &[String]) -> Result<Value, Error> {
    let fields = op.fields();
    let mut input = Map::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if TOKEN_FLAGS.iter().any(|t| a == t || a.starts_with(&format!("{t}="))) {
            return Err(invalid(
                "token_in_argument",
                a.split('=').next(),
                "API tokens are not accepted as arguments, so they never land in shell history or an agent's transcript".into(),
                Some("Put the token in SENDCAST_API_TOKEN or in the file ~/.config/sendcast/token (mode 600).".into()),
            ));
        }
        let Some(raw) = a.strip_prefix("--") else {
            return Err(invalid(
                "bad_argument",
                None,
                format!("'{}' is not a --flag", shown(a)),
                Some(format!("See `sendcast help {}`.", op.name)),
            ));
        };
        let (key, inline) = match raw.split_once('=') {
            Some((k, v)) => (k.to_string(), Some(v.to_string())),
            None => (raw.to_string(), None),
        };
        let name = key.replace('-', "_");
        let value = match inline {
            Some(v) => Some(v),
            None => match args.get(i + 1) {
                Some(n) if !n.starts_with("--") => {
                    i += 1;
                    Some(n.clone())
                }
                _ => None,
            },
        };
        i += 1;
        if name == "input" {
            let text = read_maybe_file(value.as_deref().unwrap_or("{}"), "input")?;
            let v: Value = serde_json::from_str(&text).map_err(|e| {
                invalid("bad_json", Some("--input"), format!("--input is not JSON: {e}"), None)
            })?;
            let Value::Object(obj) = v else {
                return Err(invalid(
                    "bad_json",
                    Some("--input"),
                    "--input must be a JSON object".into(),
                    None,
                ));
            };
            for (k, v) in obj {
                input.insert(k, v);
            }
            continue;
        }
        let Some(field) = fields.iter().find(|f| f.name == name) else {
            let valid: Vec<String> =
                fields.iter().map(|f| format!("--{}", f.name.replace('_', "-"))).collect();
            return Err(invalid(
                "unknown_input",
                Some(&format!("--{key}")),
                format!("{} has no input --{key}", op.name),
                Some(format!(
                    "Valid flags: {}.",
                    if valid.is_empty() { "none".into() } else { valid.join(", ") }
                )),
            ));
        };
        let kind = field.kind.as_str();
        let parsed = match (kind, value) {
            ("boolean", None) => Value::Bool(true),
            (_, None) => {
                return Err(invalid(
                    "missing_value",
                    Some(&format!("--{key}")),
                    format!("--{key} needs a value"),
                    None,
                ));
            }
            ("string", Some(v)) => {
                let text = read_maybe_file(&v, &name)?;
                // Editors and `echo` end a file with a line break, which is no part of a secret.
                let secret = is_secret(op, &name);
                Value::String(if secret { text.trim_end().to_string() } else { text })
            }
            ("string[]", Some(v)) => {
                let entry = input.entry(name.clone()).or_insert_with(|| Value::Array(vec![]));
                if let Value::Array(arr) = entry {
                    if v.trim_start().starts_with('[') {
                        let list: Value = serde_json::from_str(&v).map_err(|e| {
                            invalid("bad_json", Some(&format!("--{key}")), e.to_string(), None)
                        })?;
                        arr.extend(list.as_array().cloned().unwrap_or_default());
                    } else {
                        arr.push(Value::String(v));
                    }
                }
                continue;
            }
            (_, Some(v)) => {
                let text = read_maybe_file(&v, &name)?;
                match serde_json::from_str::<Value>(&text) {
                    Ok(j) => j,
                    // A plain word for a string-like value (an enum, a "string|null").
                    Err(_) if kind.contains("string") || kind == "value" => Value::String(text),
                    // A plain id for a list of references: `--media med_123` is `{"id": "med_123"}`.
                    Err(_) if kind == "object[]" && !text.trim().is_empty() && !text.contains(['{', '[']) => {
                        serde_json::json!({ "id": text.trim() })
                    }
                    Err(e) => {
                        return Err(invalid(
                            "bad_input",
                            Some(&format!("--{key}")),
                            format!("--{key} expects {kind}: {e}"),
                            Some(format!("See `sendcast help {}`.", op.name)),
                        ));
                    }
                }
            }
        };
        // Repeating an array-of-objects flag appends.
        match (input.get_mut(&name), parsed) {
            (Some(Value::Array(existing)), Value::Array(more)) if kind.ends_with("[]") => {
                existing.extend(more)
            }
            (Some(Value::Array(existing)), item @ Value::Object(_)) if kind.ends_with("[]") => {
                existing.push(item)
            }
            (_, item @ Value::Object(_)) if kind.ends_with("[]") => {
                input.insert(name, Value::Array(vec![item]));
            }
            (_, v) => {
                input.insert(name, v);
            }
        }
    }
    Ok(Value::Object(input))
}

/// `@path` reads the file, `@-` standard input; `@@text` is a literal value starting with `@`.
fn read_maybe_file(v: &str, field: &str) -> Result<String, Error> {
    if let Some(rest) = v.strip_prefix("@@") {
        return Ok(format!("@{rest}"));
    }
    match v.strip_prefix('@') {
        Some("-") => std::io::read_to_string(std::io::stdin()).map_err(|e| {
            invalid("file_unreadable", Some(field), format!("Cannot read standard input: {e}"), None)
        }),
        Some(path) if !path.is_empty() => std::fs::read_to_string(path).map_err(|e| {
            invalid(
                "file_unreadable",
                Some(field),
                format!("Cannot read {path}: {e}"),
                Some("Use @@ for a value that starts with @.".into()),
            )
        }),
        _ => Ok(v.to_string()),
    }
}

// ---------------------------------------------------------------------------------------------
// Where commands run

pub enum Target {
    Remote { url: String, token: String },
    Local,
}

pub fn token_file() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("SENDCAST_TOKEN_FILE") {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var("HOME").ok().map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("sendcast/token"))
}

/// Read a token file, refusing one other users can read.
pub fn read_token_file(path: &Path) -> Result<Option<String>, Error> {
    if !path.exists() {
        return Ok(None);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)?.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(invalid(
                "token_file_open",
                Some(&path.display().to_string()),
                format!("The token file {} can be read by other users (mode {mode:o})", path.display()),
                Some(format!("Run: chmod 600 {}", path.display())),
            ));
        }
    }
    Ok(Some(std::fs::read_to_string(path)?.trim().to_string()).filter(|t| !t.is_empty()))
}

pub fn target_from_env() -> Result<Target, Error> {
    let Some(url) = std::env::var("SENDCAST_URL").ok().filter(|u| !u.trim().is_empty()) else {
        return Ok(Target::Local);
    };
    let token = match std::env::var("SENDCAST_API_TOKEN").ok().filter(|t| !t.trim().is_empty()) {
        Some(t) => t.trim().to_string(),
        None => {
            match token_file().map(|p| read_token_file(&p)).transpose()?.flatten() {
                Some(t) => t,
                None => {
                    return Err(Error::new(
                    ErrorKind::Unauthorized,
                    Problem::new("token_missing", format!("SENDCAST_URL is {url} but no API token was found"))
                        .hint("Set SENDCAST_API_TOKEN, or put the token in ~/.config/sendcast/token with mode 600."),
                ));
                }
            }
        }
    };
    Ok(Target::Remote { url: url.trim_end_matches('/').to_string(), token })
}

/// Run one operation where the environment says.
pub async fn run_op(target: &Target, op: &Op, input: Value) -> Result<Value, Error> {
    match target {
        Target::Remote { url, token } => run_remote(url, token, op, input).await,
        Target::Local => {
            let config =
                Config::from_env().map_err(|e| invalid("bad_config", Some(e.var), e.message, None))?;
            let app = App::open(config)?;
            let out = op.call(app.clone(), input).await;
            if op.writes && out.is_ok() {
                wake_local_instance(&app).await;
            }
            out
        }
    }
}

/// A running instance on this data directory sleeps until its next known due time; tell it to look again.
pub(crate) async fn wake_local_instance(app: &Arc<App>) {
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(1)).build();
    if let Ok(c) = client {
        let _ = c.post(format!("http://{}/wake", app.config.listen)).send().await;
    }
}

fn http_error(status: u16, body: &str) -> Error {
    if let Ok(v) = serde_json::from_str::<Value>(body)
        && let Some(errs) =
            v.get("errors").and_then(|e| serde_json::from_value::<Vec<Problem>>(e.clone()).ok())
    {
        let kind = match status {
            401 | 403 => ErrorKind::Unauthorized,
            404 => ErrorKind::NotFound,
            409 => ErrorKind::Conflict,
            422 | 400 => ErrorKind::Invalid,
            429 => ErrorKind::TooMany,
            _ => ErrorKind::Internal,
        };
        return Error { kind, errors: errs };
    }
    Error::internal(format!("the instance answered {status}: {}", body.chars().take(300).collect::<String>()))
}

async fn run_remote(url: &str, token: &str, op: &Op, input: Value) -> Result<Value, Error> {
    let http = crate::connectors::http_client();
    let unreachable = |e: reqwest::Error| {
        Error::internal(format!("Cannot reach {url}: {e}"))
            .with_hint("Check SENDCAST_URL and that the instance is running.")
    };
    // A local file staged on a remote instance is streamed up.
    if op.name == "stage-media"
        && let Some(path) = input.get("path").and_then(Value::as_str)
    {
        let path = PathBuf::from(path);
        let reader = crate::media::ChunkReader::open(&path, 1024 * 1024).await.map_err(|e| {
            invalid("file_unreadable", Some("path"), format!("Cannot read {}: {e}", path.display()), None)
        })?;
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut req = http
            .post(format!("{url}/api/v1/media/upload"))
            .query(&[("name", name.as_str())])
            .bearer_auth(token)
            .header("content-length", reader.size)
            .body(reqwest::Body::wrap_stream(reader.into_stream()));
        if let Some(alt) = input.get("alt").and_then(Value::as_str) {
            req = req.query(&[("alt", alt)]);
        }
        let resp = req.send().await.map_err(unreachable)?;
        let status = resp.status().as_u16();
        let text = resp.text().await.map_err(unreachable)?;
        return if status == 200 { Ok(serde_json::from_str(&text)?) } else { Err(http_error(status, &text)) };
    }
    // An analytics export on this machine is streamed up the same way.
    if op.name == "analytics-import"
        && let (Some(path), Some(account)) =
            (input.get("path").and_then(Value::as_str), input.get("account").and_then(Value::as_str))
    {
        let path = PathBuf::from(path);
        let reader = crate::media::ChunkReader::open(&path, 1024 * 1024).await.map_err(|e| {
            invalid("file_unreadable", Some("path"), format!("Cannot read {}: {e}", path.display()), None)
        })?;
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let resp = http
            .post(format!("{url}/api/v1/analytics/import"))
            .query(&[("account", account), ("name", name.as_str())])
            .bearer_auth(token)
            .header("content-length", reader.size)
            .body(reqwest::Body::wrap_stream(reader.into_stream()))
            .send()
            .await
            .map_err(unreachable)?;
        let status = resp.status().as_u16();
        let text = resp.text().await.map_err(unreachable)?;
        return if status == 200 { Ok(serde_json::from_str(&text)?) } else { Err(http_error(status, &text)) };
    }
    let resp = http
        .post(format!("{url}/api/v1/{}", op.name))
        .bearer_auth(token)
        .json(&input)
        .send()
        .await
        .map_err(unreachable)?;
    let status = resp.status().as_u16();
    let text = resp.text().await.map_err(unreachable)?;
    if status == 200 { Ok(serde_json::from_str(&text)?) } else { Err(http_error(status, &text)) }
}

/// `sendcast token create <name> | list | revoke <id>`, on the local data directory only.
pub fn token_command(args: &[String]) -> Result<Value, Error> {
    let config = Config::from_env().map_err(|e| invalid("bad_config", Some(e.var), e.message, None))?;
    let app = App::open(config)?;
    match args.first().map(String::as_str) {
        Some("create") => {
            let name = args.get(1).cloned().unwrap_or_default();
            let (t, secret) = crate::core::auth::create_token(&app, &name)?;
            Ok(json!({"token": secret, "id": t.id, "name": t.name,
                "note": "Shown once. Store it in SENDCAST_API_TOKEN or ~/.config/sendcast/token (mode 600)."}))
        }
        Some("list") => Ok(serde_json::to_value(crate::core::auth::list_tokens(&app)?)?),
        Some("revoke") => Ok(serde_json::to_value(crate::core::auth::revoke_token(
            &app,
            args.get(1).map(String::as_str).unwrap_or(""),
        )?)?),
        _ => Err(invalid(
            "bad_argument",
            None,
            "Use: sendcast token create <name> | list | revoke <id>".into(),
            None,
        )),
    }
}

const USAGE: &str = "usage: sendcast serve | tools | help [command] | <command> [--flag value ...] | token create <name>|list|revoke <id> | backup <file> | setup-link | reset-two-factor | mcp | --version";

/// `sendcast mcp`: an MCP server on standard input and output, on the instance named by
/// `SENDCAST_URL` or on the local data directory. It takes no arguments.
pub async fn mcp_command(args: &[String]) -> Result<(), Error> {
    if let Some(a) = args.first() {
        if TOKEN_FLAGS.iter().any(|t| a == t || a.starts_with(&format!("{t}="))) {
            return Err(invalid(
                "token_in_argument",
                a.split('=').next(),
                "API tokens are not accepted as arguments, so they never land in a client's config or an agent's transcript".into(),
                Some("Put the token in SENDCAST_API_TOKEN or in the file ~/.config/sendcast/token (mode 600).".into()),
            ));
        }
        // Not echoed: a client config may have a raw token in its argument list.
        return Err(invalid(
            "bad_argument",
            None,
            "sendcast mcp takes no arguments".into(),
            Some("Point it at an instance with SENDCAST_URL; see docs/mcp.md.".into()),
        ));
    }
    let exec = crate::mcp::stdio::exec_for(target_from_env()?).await?;
    let input = tokio::io::BufReader::new(tokio::io::stdin());
    crate::mcp::stdio::serve(exec, input, tokio::io::stdout())
        .await
        .map_err(|e| Error::internal(format!("standard input or output failed: {e}")))
}

/// `sendcast setup-link`: a fresh one-time setup link for the local data directory. The
/// earlier link stops working. Creates nothing where there is no instance.
pub fn setup_link_command() -> Result<Value, Error> {
    let config = Config::from_env().map_err(|e| invalid("bad_config", Some(e.var), e.message, None))?;
    let app = App::open_existing(config)?;
    match crate::core::auth::setup_link(&app)? {
        Some(link) => Ok(json!({
            "setup_link": link,
            "note": "Open it to choose your password. It works once, and any earlier setup link no longer does."
        })),
        None => Err(Error::conflict(
            Problem::new("setup_done", "Setup is already done, so there is no setup link")
                .hint("Sign in with your password at the instance's address."),
        )),
    }
}

/// `sendcast reset-two-factor`: remove the authenticator and end every session, for an owner who
/// lost the phone. Runs on the machine only, like `setup-link`; the next sign-in sets up a new one.
pub fn reset_two_factor_command() -> Result<Value, Error> {
    let config = Config::from_env().map_err(|e| invalid("bad_config", Some(e.var), e.message, None))?;
    let app = App::open_existing(config)?;
    let had = crate::core::two_factor::reset(&app)?;
    Ok(json!({
        "removed": had,
        "note": "Every session ended. Sign in with your password and scan the new QR code to set up two-step sign-in again."
    }))
}

/// The whole command line: `serve`, `backup`, `token`, `tools`, `help`, or an operation.
pub async fn main(args: Vec<String>) -> ExitCode {
    let first = args.first().map(String::as_str);
    let rest = args.get(1..).unwrap_or_default();
    let result = match first {
        None => Err(invalid(
            "missing_command",
            None,
            USAGE.into(),
            Some("List the commands with `sendcast tools`.".into()),
        )),
        Some("--version" | "-V" | "version") => Ok(json!({"version": env!("CARGO_PKG_VERSION")})),
        Some("serve") => {
            return match Config::from_env() {
                Ok(c) => match crate::server::serve(c).await {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => print_err(&e),
                },
                Err(e) => print_err(&invalid("bad_config", Some(e.var), e.message, None)),
            };
        }
        Some("backup") => backup(rest),
        Some("token") => token_command(rest),
        Some("setup-link") => setup_link_command(),
        Some("reset-two-factor") => reset_two_factor_command(),
        Some("mcp") => {
            return match mcp_command(rest).await {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => print_err(&e),
            };
        }
        Some("tools") => Ok(tools()),
        Some("help" | "--help" | "-h") => match rest.first() {
            Some(name) => help(name),
            None => Ok(json!({"usage": USAGE, "commands": tools()})),
        },
        Some(name) => match ops::find(name) {
            None => {
                Err(Error::not_found("unknown_command", format!("There is no command '{}'", shown(name)))
                    .with_hint("List the commands with `sendcast tools`."))
            }
            Some(op) if rest.iter().any(|a| a == "--help") => help(op.name),
            Some(op) => match (parse_flags(op, rest), target_from_env()) {
                (Ok(input), Ok(target)) => run_op(&target, op, input).await,
                (Err(e), _) | (_, Err(e)) => Err(e),
            },
        },
    };
    match result {
        Ok(v) => print_ok(&v),
        Err(e) => print_err(&e),
    }
}

fn backup(args: &[String]) -> Result<Value, Error> {
    let Some(dest) = args.first() else {
        return Err(invalid(
            "missing_input",
            Some("dest"),
            "Give the file to write the backup to".into(),
            Some("sendcast backup ./sendcast-backup.db".into()),
        ));
    };
    let config = Config::from_env().map_err(|e| invalid("bad_config", Some(e.var), e.message, None))?;
    crate::store::Store::open(&config.db_path())?.backup_to(&PathBuf::from(dest))?;
    Ok(json!({"backup": dest}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn flags_become_input() {
        let op = ops::find("schedule-post").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().join("post.md");
        std::fs::write(&text, "Long text\nfrom a file").unwrap();
        let v = parse_flags(
            op,
            &args(&[
                "--text",
                &format!("@{}", text.display()),
                "--accounts",
                "acc_1",
                "--accounts",
                "acc_2",
                "--groups",
                "Music",
                "--at",
                "2027-01-10T08:00:00+02:00",
                "--targets",
                r#"{"account":"acc_1","parts":[{"text":"own"}]}"#,
            ]),
        )
        .unwrap();
        assert_eq!(v["text"], "Long text\nfrom a file");
        assert_eq!(v["accounts"], json!(["acc_1", "acc_2"]));
        assert_eq!(v["groups"], json!(["Music"]));
        assert_eq!(v["targets"][0]["parts"][0]["text"], "own");
    }

    #[test]
    fn token_as_argument_is_refused() {
        let op = ops::find("list-accounts").unwrap();
        let e = parse_flags(op, &args(&["--token", "sct_abc"])).unwrap_err();
        assert_eq!(e.errors[0].code, "token_in_argument");
        assert!(e.errors[0].hint.as_ref().unwrap().contains("SENDCAST_API_TOKEN"));
    }

    #[test]
    fn errors_do_not_repeat_secrets() {
        let op = ops::find("list-accounts").unwrap();
        for given in [&["--token=sct_abcdef123456"][..], &["sct_abcdef123456"], &["a-very-long-app-password"]]
        {
            let e = parse_flags(op, &args(given)).unwrap_err();
            let text = serde_json::to_string(&e.errors).unwrap();
            assert!(!text.contains("abcdef") && !text.contains("app-password"), "{text}");
        }
    }

    #[test]
    fn secrets_come_from_files_in_examples_and_lose_the_line_break() {
        for (name, field) in SECRET_INPUTS {
            let op = ops::find(name).unwrap();
            assert!(op.fields().iter().any(|f| f.name == *field), "{name} has no {field}");
            let ex = example_command(op);
            if op.example.get(field).is_some() {
                let flag = field.replace('_', "-");
                assert!(ex.contains(&format!("--{flag} @{flag}.txt")), "{ex}");
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s");
        std::fs::write(&file, "hush\n").unwrap();
        let v = parse_flags(
            ops::find("set-platform-app").unwrap(),
            &args(&["--client-secret", &format!("@{}", file.display())]),
        )
        .unwrap();
        assert_eq!(v["client_secret"], "hush");
    }

    #[test]
    fn unknown_flag_lists_valid_ones() {
        let op = ops::find("create-group").unwrap();
        let e = parse_flags(op, &args(&["--nmae", "x"])).unwrap_err();
        assert!(e.errors[0].hint.as_ref().unwrap().contains("--name"));
    }

    #[test]
    fn help_has_inputs_defaults_allowed_values_and_example() {
        let h = help("list-posts").unwrap();
        let state = h["inputs"].as_array().unwrap().iter().find(|i| i["name"] == "state").unwrap();
        assert!(
            state["allowed"].as_array().is_some_and(|a| a.contains(&json!("needs_attention"))),
            "{state}"
        );
        let h = help("schedule-post").unwrap();
        let ex = h["example"].as_str().unwrap();
        assert!(
            ex.starts_with("sendcast schedule-post ") && ex.contains(" --text ") && ex.contains(" --at "),
            "{ex}"
        );
        let at = h["inputs"].as_array().unwrap().iter().find(|i| i["name"] == "at").unwrap();
        assert_eq!(at["flag"], "--at");
        assert!(at["description"].as_str().unwrap().contains("offset"));
    }

    #[test]
    fn tools_lists_every_operation_with_a_purpose() {
        let t = tools();
        for op in ops::registry() {
            assert!(
                t.as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["command"] == op.name && !e["purpose"].as_str().unwrap().is_empty())
            );
        }
    }

    #[tokio::test]
    async fn remote_mode_streams_a_file_and_schedules_with_it() {
        let (app, _d) = crate::testing::test_app().await;
        let acc = crate::testing::connect_fake(&app, "a").await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = crate::server::router(app.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let (_, token) = crate::core::auth::create_token(&app, "agent").unwrap();
        let remote = Target::Remote { url: url.clone(), token };

        // The file exists only on this side; it is streamed up to the instance.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cover.png");
        std::fs::write(&file, crate::media::tests::sample_png(4, 3)).unwrap();
        let op = ops::find("stage-media").unwrap();
        let input = parse_flags(op, &args(&["--path", file.to_str().unwrap(), "--alt", "A cover"])).unwrap();
        let staged = run_op(&remote, op, input).await.unwrap();
        let media_id = staged["id"].as_str().unwrap().to_string();
        assert_eq!(staged["alt"], "A cover");
        assert!(app.media.get(&app.store, &media_id).is_ok());

        // Attach it and schedule; the text comes from a file.
        let text = dir.path().join("post.md");
        std::fs::write(&text, "From a file").unwrap();
        let op = ops::find("schedule-post").unwrap();
        let at = crate::core::time::to_rfc3339(app.clock.now() + 3600);
        let input = parse_flags(
            op,
            &args(&[
                "--text",
                &format!("@{}", text.display()),
                "--accounts",
                &acc,
                "--media",
                &format!("{{\"id\":\"{media_id}\"}}"),
                "--at",
                &at,
            ]),
        )
        .unwrap();
        let saved = run_op(&remote, op, input).await.unwrap();
        assert_eq!(saved["post"]["text"], "From a file");
        assert_eq!(saved["post"]["media"][0]["id"], media_id.as_str());

        // A failure comes back as the same structured error.
        let e = run_op(&remote, ops::find("get-post").unwrap(), json!({"post_id": "post_nope"}))
            .await
            .unwrap_err();
        assert_eq!(e.kind, ErrorKind::NotFound);
        // A wrong token is refused.
        let bad = Target::Remote { url, token: "sct_wrong".into() };
        let e = run_op(&bad, ops::find("status").unwrap(), json!({})).await.unwrap_err();
        assert_eq!(e.kind, ErrorKind::Unauthorized);
    }

    #[test]
    fn a_readable_token_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("token");
        std::fs::write(&f, "sct_abc\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        let e = read_token_file(&f).unwrap_err();
        assert!(e.errors[0].hint.as_ref().unwrap().contains("chmod 600"));
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_token_file(&f).unwrap().as_deref(), Some("sct_abc"));
    }
}
