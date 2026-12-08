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
/// CLI does. The switch is read before every call, so turning MCP off reaches a running session.
pub struct LocalExec(pub Arc<App>);

impl Exec for LocalExec {
    fn call<'a>(&'a self, op: &'static Op, input: Value) -> ExecFuture<'a> {
        Box::pin(async move {
            if !self.0.mcp_enabled() {
                return Err(disabled_error());
            }
            let out = AppExec(self.0.clone()).call(op, input).await;
            if op.writes && out.is_ok() {
                wake_local_instance(&self.0).await;
            }
            out
        })
    }
}

/// Runs operations on a remote instance through its API, streaming local files up. The
/// instance's switch is read before every call.
pub struct RemoteExec(pub Target);

impl Exec for RemoteExec {
    fn call<'a>(&'a self, op: &'static Op, input: Value) -> ExecFuture<'a> {
        Box::pin(async move {
            remote_enabled(&self.0).await?;
            run_op(&self.0, op, input).await
        })
    }
}

/// Whether MCP is on at a remote instance. An instance older than the switch has no field: MCP
/// counts as on.
async fn remote_enabled(target: &Target) -> Result<(), Error> {
    let status = ops::find("status").expect("status is an operation");
    let s = run_op(target, status, json!({})).await?;
    if s.get("mcp_enabled") == Some(&Value::Bool(false)) {
        return Err(disabled_error());
    }
    Ok(())
}

/// The executor for where the environment points, after checking that MCP is on there.
pub async fn exec_for(target: Target) -> Result<Arc<dyn Exec>, Error> {
    match target {
        Target::Local => {
            let config = crate::config::Config::from_env()
                .map_err(|e| Error::invalid(vec![crate::Problem::new("bad_config", e.message).at(e.var)]))?;
            let app = App::open(config)?;
            if !app.mcp_enabled() {
                return Err(disabled_error());
            }
            Ok(Arc::new(LocalExec(app)))
        }
        remote @ Target::Remote { .. } => {
            remote_enabled(&remote).await?;
            Ok(Arc::new(RemoteExec(remote)))
        }
    }
}

/// Answer messages from `input` on `output` until `input` ends. Each message is handled in its
/// own task, so a `ping` is answered while a slow tool call (a large upload) is still running;
/// answers go out as they are ready, one line each, through a single writer.
pub async fn serve<R, W>(exec: Arc<dyn Exec>, input: R, mut output: W) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let reader = async move {
        let mut lines = input.lines();
        let mut tasks = tokio::task::JoinSet::new();
        while let Some(line) = lines.next_line().await? {
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(&line) {
                Ok(msg) => {
                    let (exec, tx) = (exec.clone(), tx.clone());
                    tasks.spawn(async move {
                        if let Some(a) = handle(msg, exec.as_ref()).await {
                            let _ = tx.send(a);
                        }
                    });
                }
                Err(e) => {
                    let _ = tx.send(parse_error(e));
                }
            }
        }
        // Input ended: finish the calls in flight before the writer stops.
        while tasks.join_next().await.is_some() {}
        Ok::<(), std::io::Error>(())
    };
    let writer = async move {
        while let Some(a) = rx.recv().await {
            let mut text = serde_json::to_string(&a).unwrap_or_default();
            text.push('\n');
            output.write_all(text.as_bytes()).await?;
            output.flush().await?;
        }
        Ok::<(), std::io::Error>(())
    };
    tokio::try_join!(reader, writer).map(|_| ())
}
