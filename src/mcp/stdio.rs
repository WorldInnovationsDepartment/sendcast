//! MCP over standard input and output, for `sendcast mcp`: one JSON message per line each way.
//! Nothing else is written to standard output; logs go to standard error.

use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

use super::{AppExec, Exec, ExecFuture, disabled_error, handle, parse_error};
use crate::app::App;
use crate::cli::{Target, run_op, wake_local_instance};
use crate::error::Error;
use crate::ops::{self, Op};

/// Runs operations on the local data folder, waking a running instance after a change, as the
/// CLI does.
pub struct LocalExec(pub Arc<App>);

impl Exec for LocalExec {
    fn call<'a>(&'a self, op: &'static Op, input: Value) -> ExecFuture<'a> {
        Box::pin(async move {
            let out = AppExec(self.0.clone()).call(op, input).await;
            if op.writes && out.is_ok() {
                wake_local_instance(&self.0).await;
            }
            out
        })
    }
}

/// Runs operations on a remote instance through its API, streaming local files up.
pub struct RemoteExec(pub Target);

impl Exec for RemoteExec {
    fn call<'a>(&'a self, op: &'static Op, input: Value) -> ExecFuture<'a> {
        Box::pin(run_op(&self.0, op, input))
    }
}

/// The executor for where the environment points, after checking that MCP is on there.
pub async fn exec_for(target: Target) -> Result<Box<dyn Exec>, Error> {
    match target {
        Target::Local => {
            let config = crate::config::Config::from_env()
                .map_err(|e| Error::invalid(vec![crate::Problem::new("bad_config", e.message).at(e.var)]))?;
            let app = App::open(config)?;
            if !app.mcp_enabled() {
                return Err(disabled_error());
            }
            Ok(Box::new(LocalExec(app)))
        }
        remote @ Target::Remote { .. } => {
            let status = ops::find("status").expect("status is an operation");
            let s = run_op(&remote, status, json!({})).await?;
            // An instance older than the switch has no field: MCP counts as on.
            if s.get("mcp_enabled") == Some(&Value::Bool(false)) {
                return Err(disabled_error());
            }
            Ok(Box::new(RemoteExec(remote)))
        }
    }
}

/// Answer messages from `input` on `output` until `input` ends.
pub async fn serve<R, W>(exec: &dyn Exec, input: R, mut output: W) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut lines = input.lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(msg, exec).await,
            Err(e) => Some(parse_error(e)),
        };
        if let Some(a) = answer {
            let mut text = serde_json::to_string(&a).unwrap_or_default();
            text.push('\n');
            output.write_all(text.as_bytes()).await?;
            output.flush().await?;
        }
    }
    Ok(())
}
