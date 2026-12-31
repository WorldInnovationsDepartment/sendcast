//! MCP over Streamable HTTP at `POST /mcp`, answering every request with a JSON body (no event
//! stream, no sessions). Only an API token is accepted, never a browser session, and a request
//! from another site's page is refused. `GET` and `DELETE` answer 405: there is no stream to open
//! and no session to end.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use serde_json::{Value, json};

use super::{Exec, ExecFuture, PROTOCOL_VERSIONS, disabled_error, handle, parse_error};
use crate::api::ApiError;
use crate::app::App;
use crate::core::auth;
use crate::core::upload_links;
use crate::error::{Error, ErrorKind, Problem};
use crate::ops::Op;

pub const ROUTE: &str = "/mcp";

pub fn router(app: Arc<App>) -> Router {
    Router::new().route(ROUTE, post(serve)).with_state(app)
}

fn refused(status: StatusCode, problem: Problem) -> Response {
    (status, axum::Json(json!({"errors": [problem]}))).into_response()
}

/// An API token, and nothing else, signs a request in. Returns the token's id.
fn check_token(app: &App, headers: &HeaderMap) -> Result<String, Error> {
    let Some(v) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) else {
        return Err(Error::new(
            ErrorKind::Unauthorized,
            Problem::new("not_authenticated", "Send an API token to use the MCP server").hint(
                "Send `Authorization: Bearer <token>`; create a token in Settings or with `sendcast token create <name>`.",
            ),
        ));
    };
    let token = v.strip_prefix("Bearer ").unwrap_or("").trim();
    match auth::check_token(app, token)? {
        Some(id) => Ok(id),
        None => Err(Error::new(
            ErrorKind::Unauthorized,
            Problem::new("token_invalid", "The API token is not valid or was revoked").hint(
                "Create a new token in Settings, or with `sendcast token create <name>` on the instance.",
            ),
        )),
    }
}

/// Runs a request's operations. The token and the MCP switch are looked at again before each one,
/// so a long batch stops when the token is revoked or MCP is turned off.
struct TokenExec {
    app: Arc<App>,
    headers: HeaderMap,
}

impl Exec for TokenExec {
    fn call<'a>(&'a self, op: &'static Op, input: Value) -> ExecFuture<'a> {
        Box::pin(async move {
            let token = check_token(&self.app, &self.headers)?;
            if !self.app.mcp_enabled() {
                return Err(disabled_error());
            }
            upload_links::called_with(Some(token), op.call(self.app.clone(), input)).await
        })
    }
}

async fn serve(State(app): State<Arc<App>>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    if let Err(e) = check_token(&app, &parts.headers) {
        return ApiError(e).into_response();
    }
    if !app.mcp_enabled() {
        return ApiError(disabled_error()).into_response();
    }
    // Against DNS rebinding: a browser page never gets an answer unless it is the instance's own,
    // by its configured public address. The request's Host is not trusted for this.
    if let Some(origin) = parts.headers.get(header::ORIGIN)
        && origin.to_str().ok().map(|o| o.trim_end_matches('/')) != Some(app.config.public_url.as_str())
    {
        return refused(
            StatusCode::FORBIDDEN,
            Problem::new("cross_site_request", "This request came from another site's page and was refused"),
        );
    }
    if let Some(v) = parts.headers.get("mcp-protocol-version").and_then(|v| v.to_str().ok())
        && !PROTOCOL_VERSIONS.contains(&v)
    {
        return refused(
            StatusCode::BAD_REQUEST,
            Problem::new(
                "unsupported_protocol_version",
                format!("MCP protocol version '{v}' is not supported"),
            )
            .hint(format!("Use one of: {}.", PROTOCOL_VERSIONS.join(", "))),
        );
    }
    let bytes = match axum::body::to_bytes(body, 4 * 1024 * 1024).await {
        Ok(b) => b,
        Err(_) => {
            return refused(
                StatusCode::PAYLOAD_TOO_LARGE,
                Problem::new("body_too_large", "The request body is over 4 MB")
                    .hint("Upload media with POST /api/v1/media/upload and use its id."),
            );
        }
    };
    let msg: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(e) => return (StatusCode::BAD_REQUEST, axum::Json(parse_error(e))).into_response(),
    };
    match handle(msg, &TokenExec { app, headers: parts.headers }).await {
        Some(answer) => axum::Json(answer).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}
