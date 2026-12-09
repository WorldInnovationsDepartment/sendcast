//! One-time upload links: an address that lets one file be uploaded without an API token, for an
//! agent on another machine that talks to the instance over MCP and cannot send a file through a
//! tool call. A link works once and for [`LIFETIME_SECS`]; only the SHA-256 of its token is stored.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::app::App;
use crate::core::auth::{random_token, sha256_hex};
use crate::core::time::to_rfc3339;
use crate::error::Result;

pub const LIFETIME_SECS: i64 = 15 * 60;

/// The path under the public address that links point at; the token and an optional file name
/// follow it.
pub const PATH: &str = "/api/v1/media/upload/link";

/// A new upload link, as `create-upload-link` returns it.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct UploadLink {
    /// Send the file's bytes here with PUT or POST. It ends with `/`, so `curl -T <file> <url>`
    /// adds the file's name, which becomes the media's name.
    pub url: String,
    /// When the link stops working; it also stops after one upload.
    pub expires_at: String,
    /// A ready command: replace `<file>` with the local file's path and run it. It prints the
    /// stored media as JSON; use its `id` in a post.
    pub command: String,
}

/// Make a link, with the alternative text the uploaded image gets.
pub fn create(app: &App, alt: Option<&str>) -> Result<UploadLink> {
    let now = app.now();
    let token = random_token(24);
    let expires = now + LIFETIME_SECS;
    let alt = alt.map(str::trim).filter(|a| !a.is_empty());
    app.store.write(|tx| {
        tx.execute("DELETE FROM upload_links WHERE expires_at < ?1", [now])?;
        tx.execute(
            "INSERT INTO upload_links (token_hash, alt, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
            params![sha256_hex(&token), alt, now, expires],
        )?;
        Ok(())
    })?;
    let url = format!("{}{PATH}/{token}/", app.config.public_url.trim_end_matches('/'));
    Ok(UploadLink {
        // `--globoff`: otherwise curl reads `[` and `{` in a file name as a pattern.
        command: format!("curl -sS --fail-with-body --globoff -T '<file>' '{url}'"),
        url,
        expires_at: to_rfc3339(expires),
    })
}

/// Spend a link. `None` when it is unknown, used or expired; otherwise its alternative text.
pub fn take(app: &App, token: &str) -> Result<Option<Option<String>>> {
    let now = app.now();
    app.store.write(|tx| {
        Ok(tx
            .query_row(
                "DELETE FROM upload_links WHERE token_hash = ?1 AND expires_at >= ?2 RETURNING alt",
                params![sha256_hex(token), now],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{manual_clock, test_app};

    fn token_of(url: &str) -> String {
        url.trim_end_matches('/').rsplit('/').next().unwrap().to_string()
    }

    #[tokio::test]
    async fn a_link_is_taken_once() {
        let (app, _d) = test_app().await;
        let link = create(&app, Some("  A cover ")).unwrap();
        assert!(link.url.starts_with(&format!("{}{PATH}/", app.config.public_url)), "{}", link.url);
        assert!(link.url.ends_with('/'), "{}", link.url);
        assert!(link.command.contains("-T '<file>'") && link.command.contains(&link.url), "{}", link.command);
        let token = token_of(&link.url);
        assert_eq!(take(&app, &token).unwrap(), Some(Some("A cover".to_string())));
        assert_eq!(take(&app, &token).unwrap(), None, "used");
    }

    #[tokio::test]
    async fn expired_and_unknown_links_are_refused() {
        let (app, _d) = test_app().await;
        let link = create(&app, None).unwrap();
        let token = token_of(&link.url);
        manual_clock(&app).advance(LIFETIME_SECS + 1);
        assert_eq!(take(&app, &token).unwrap(), None, "expired");
        assert_eq!(take(&app, "nope").unwrap(), None, "unknown");
        let fresh = create(&app, None).unwrap();
        assert_eq!(take(&app, &token_of(&fresh.url)).unwrap(), Some(None), "no alt");
        let rows: i64 = app
            .store
            .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM upload_links", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(rows, 0, "expired rows are purged when a link is made");
    }
}
