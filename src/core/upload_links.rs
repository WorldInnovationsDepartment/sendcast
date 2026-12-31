//! Upload links: an address that lets files be uploaded without an API token, for an agent on
//! another machine that talks to the instance over MCP and cannot send a file through a tool call.
//! A link works for the number of files it was made for (one unless asked) and for
//! [`LIFETIME_SECS`], and no longer than the API token it was made with; only the SHA-256 of its token is stored.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::app::App;
use crate::core::auth::{random_token, sha256_hex};
use crate::core::time::to_rfc3339;
use crate::error::{Error, Problem, Result};

pub const LIFETIME_SECS: i64 = 15 * 60;
/// Most files one link takes.
pub const MAX_FILES: u32 = 100;

/// The path under the public address that links point at; the token and an optional file name
/// follow it.
pub const PATH: &str = "/api/v1/media/upload/link";

/// A new upload link, as `create-upload-link` returns it.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct UploadLink {
    /// Send the file's bytes here with PUT or POST. It ends with `/`, so `curl -T <file> <url>`
    /// adds the file's name, which becomes the media's name.
    pub url: String,
    /// When the link stops working; it also stops after `files` uploads.
    pub expires_at: String,
    /// How many files it takes.
    pub files: u32,
    /// A ready command: replace `<file>` with the local file's path and run it. It prints the
    /// stored media as JSON; use its `id` in a post.
    pub command: String,
}

tokio::task_local! {
    /// The id of the API token the running operation was called with, for `create`.
    static MADE_WITH: String;
}

/// Run an operation called with an API token, so a link it makes ends with that token.
pub async fn called_with<F: Future>(token_id: Option<String>, f: F) -> F::Output {
    match token_id {
        Some(id) => MADE_WITH.scope(id, f).await,
        None => f.await,
    }
}

/// Make a link for `files` uploads, with the alternative text an uploaded image gets.
pub fn create(app: &App, alt: Option<&str>, files: u32) -> Result<UploadLink> {
    if files == 0 || files > MAX_FILES {
        return Err(Error::invalid(vec![
            Problem::new("bad_input", format!("A link takes 1 to {MAX_FILES} files")).at("files"),
        ]));
    }
    if files > 1 && alt.is_some_and(|a| !a.trim().is_empty()) {
        return Err(Error::invalid(vec![
            Problem::new("alt_for_many", "One alternative text cannot describe several files")
                .at("alt")
                .hint("Leave `alt` out and set each image's text with `sendcast set-media-alt`."),
        ]));
    }
    let now = app.now();
    let token = random_token(24);
    let expires = now + LIFETIME_SECS;
    let alt = alt.map(str::trim).filter(|a| !a.is_empty());
    let made_with = MADE_WITH.try_with(Clone::clone).ok();
    app.store.write(|tx| {
        tx.execute("DELETE FROM upload_links WHERE expires_at < ?1", [now])?;
        tx.execute(
            "INSERT INTO upload_links (token_hash, alt, created_at, expires_at, uses_left, token_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![sha256_hex(&token), alt, now, expires, files, made_with],
        )?;
        Ok(())
    })?;
    let url = format!("{}{PATH}/{token}/", app.config.public_url.trim_end_matches('/'));
    Ok(UploadLink {
        // `--globoff`: otherwise curl reads `[` and `{` in a file name as a pattern.
        command: format!("curl -sS --fail-with-body --globoff -T '<file>' '{url}'"),
        url,
        expires_at: to_rfc3339(expires),
        files,
    })
}

/// Spend one use of a link. `None` when it is unknown, used up, expired or made with an API token
/// that is revoked; otherwise its alternative text.
pub fn take(app: &App, token: &str) -> Result<Option<Option<String>>> {
    let now = app.now();
    let hash = sha256_hex(token);
    app.store.write(|tx| {
        let alt = tx
            .query_row(
                "UPDATE upload_links SET uses_left = uses_left - 1
                 WHERE token_hash = ?1 AND expires_at >= ?2 AND uses_left > 0
                   AND (token_id IS NULL
                        OR token_id IN (SELECT id FROM api_tokens WHERE revoked_at IS NULL))
                 RETURNING alt",
                params![hash, now],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?;
        tx.execute("DELETE FROM upload_links WHERE token_hash = ?1 AND uses_left <= 0", [&hash])?;
        Ok(alt)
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
        let link = create(&app, Some("  A cover "), 1).unwrap();
        assert!(link.url.starts_with(&format!("{}{PATH}/", app.config.public_url)), "{}", link.url);
        assert!(link.url.ends_with('/'), "{}", link.url);
        assert!(link.command.contains("-T '<file>'") && link.command.contains(&link.url), "{}", link.command);
        let token = token_of(&link.url);
        assert_eq!(take(&app, &token).unwrap(), Some(Some("A cover".to_string())));
        assert_eq!(take(&app, &token).unwrap(), None, "used");
    }

    #[tokio::test]
    async fn a_link_ends_with_the_token_that_made_it() {
        let (app, _d) = test_app().await;
        let (t, _) = crate::core::auth::create_token(&app, "agent").unwrap();
        let link = called_with(Some(t.id.clone()), async { create(&app, None, 2) }).await.unwrap();
        let token = token_of(&link.url);
        assert_eq!(take(&app, &token).unwrap(), Some(None));
        crate::core::auth::revoke_token(&app, &t.id).unwrap();
        assert_eq!(take(&app, &token).unwrap(), None);
    }

    #[tokio::test]
    async fn expired_and_unknown_links_are_refused() {
        let (app, _d) = test_app().await;
        let link = create(&app, None, 1).unwrap();
        let token = token_of(&link.url);
        manual_clock(&app).advance(LIFETIME_SECS + 1);
        assert_eq!(take(&app, &token).unwrap(), None, "expired");
        assert_eq!(take(&app, "nope").unwrap(), None, "unknown");
        let fresh = create(&app, None, 1).unwrap();
        assert_eq!(take(&app, &token_of(&fresh.url)).unwrap(), Some(None), "no alt");
        let rows: i64 = app
            .store
            .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM upload_links", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(rows, 0, "expired rows are purged when a link is made");
    }

    #[tokio::test]
    async fn a_link_for_three_files_works_three_times() {
        let (app, _d) = test_app().await;
        let link = create(&app, None, 3).unwrap();
        let token = token_of(&link.url);
        for _ in 0..3 {
            assert_eq!(take(&app, &token).unwrap(), Some(None));
        }
        assert_eq!(take(&app, &token).unwrap(), None, "used up");
        assert_eq!(create(&app, None, 0).unwrap_err().errors[0].path.as_deref(), Some("files"));
        assert_eq!(create(&app, None, 101).unwrap_err().errors[0].path.as_deref(), Some("files"));
        assert_eq!(create(&app, Some("A cover"), 2).unwrap_err().errors[0].code, "alt_for_many");
    }
}
