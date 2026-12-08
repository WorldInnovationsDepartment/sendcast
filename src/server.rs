//! Starting an instance: open the data directory, print the address (and the one-time setup link
//! on first start), warn when exposed without https, start the scheduler and serve.

use std::sync::Arc;

use axum::Router;
use axum::http::{HeaderValue, header};
use axum::response::IntoResponse;
use axum::routing::{get, post};

use crate::app::App;
use crate::config::Config;
use crate::error::Result;
use crate::scheduler::Scheduler;

pub const SECURITY_MD: &str = include_str!("../docs/security.md");

/// The warning printed when the instance listens beyond this machine without https.
pub fn exposure_warning(config: &Config) -> Option<String> {
    if config.listens_beyond_localhost() && !config.public_https() {
        Some(format!(
            "WARNING: Sendcast listens on {} without an https public address. Your password, session and API \
             tokens would cross the network unencrypted, and anyone who can reach this port can try to sign in. \
             Recommended: keep SENDCAST_LISTEN=127.0.0.1:8484 and publish the instance to your own devices with \
             Tailscale Serve, or put an https reverse proxy in front and set SENDCAST_PUBLIC_URL to its https \
             address. See docs/security.md.",
            config.listen
        ))
    } else {
        None
    }
}

/// Everything the instance serves.
pub fn router(app: Arc<App>) -> Router {
    let wake_app = app.clone();
    crate::api::router(app.clone())
        .merge(crate::mcp::http::router(app.clone()))
        .merge(crate::web::router(app))
        .route(
            "/wake",
            post(move || {
                let a = wake_app.clone();
                async move {
                    a.poke();
                    "ok"
                }
            }),
        )
        .route("/healthz", get(|| async { "ok" }))
        .route(
            "/security",
            get(|| async {
                ([(header::CONTENT_TYPE, "text/markdown; charset=utf-8")], SECURITY_MD).into_response()
            }),
        )
        .layer(axum::middleware::from_fn(security_headers))
}

async fn security_headers(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let mut resp = next.run(req).await;
    let h = resp.headers_mut();
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert("referrer-policy", HeaderValue::from_static("same-origin"));
    h.insert(
        "content-security-policy",
        HeaderValue::from_static(
            "default-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; style-src 'self'; script-src 'self'; frame-ancestors 'none'; form-action 'self'",
        ),
    );
    resp
}

pub async fn serve(config: Config) -> Result<()> {
    let app = App::open(config)?;
    // Made before listening, so once the port answers, a `sendcast setup-link` run by the
    // installer replaces this link rather than being replaced by it.
    let setup_link = crate::core::auth::setup_link(&app)?;
    let listener = tokio::net::TcpListener::bind(app.config.listen).await.map_err(|e| {
        crate::Error::internal(format!("cannot listen on {}: {e}", app.config.listen)).with_hint(
            "Another program uses this port; set SENDCAST_LISTEN to another one, for example 127.0.0.1:8485.",
        )
    })?;
    eprintln!("Sendcast {} is running at {}", env!("CARGO_PKG_VERSION"), app.config.public_url);
    eprintln!("Data directory: {}", app.config.data_dir.display());
    if let Some(link) = setup_link {
        eprintln!();
        eprintln!("First start. Open this one-time link to set your password:");
        eprintln!("  {link}");
        eprintln!();
    }
    if let Some(w) = exposure_warning(&app.config) {
        tracing::warn!("{w}");
        eprintln!("{w}");
    }
    tokio::spawn(Scheduler::new(app.clone()).run());
    axum::serve(listener, router(app)).with_graceful_shutdown(shutdown()).await?;
    Ok(())
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    eprintln!("Sendcast is stopping");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_only_when_exposed_without_https() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = Config::for_dir(dir.path());
        assert!(exposure_warning(&c).is_none(), "default start is local only");
        c.listen = "0.0.0.0:8484".parse().unwrap();
        c.public_url = "http://pi.local:8484".into();
        let w = exposure_warning(&c).unwrap();
        assert!(
            w.contains("without an https") && w.contains("Tailscale Serve") && w.contains("reverse proxy")
        );
        c.public_url = "https://pi.tail1234.ts.net".into();
        assert!(exposure_warning(&c).is_none());
    }

    #[tokio::test]
    async fn default_start_is_not_reachable_from_other_machines() {
        let dir = tempfile::tempdir().unwrap();
        let c = Config::for_dir(dir.path());
        assert!(c.listen.ip().is_loopback(), "the default address accepts this machine only");
    }
}
