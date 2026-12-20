//! The owner's password, sessions, the one-time setup link, API tokens and the sign-in throttle.
//! Passwords are hashed with Argon2id; sessions, setup links and API tokens are random and stored
//! only as SHA-256 hashes.

use std::time::{Duration, Instant};

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use rand::RngCore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::app::App;
use crate::core::time::to_rfc3339;
use crate::error::{Error, ErrorKind, Problem, Result};

pub const SESSION_DAYS: i64 = 30;
pub const MIN_PASSWORD: usize = 10;
/// Failed sign-ins allowed before each further attempt is delayed.
pub const FREE_FAILURES: u32 = 5;

pub fn random_token(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

pub fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// Argon2id sized to stay within the memory budget: 16 MiB, 3 passes.
fn argon() -> Argon2<'static> {
    Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(16 * 1024, 3, 1, None).expect("argon2 params"),
    )
}

pub fn hash_password(pw: &str) -> Result<String> {
    let salt = SaltString::generate(&mut rand::thread_rng());
    argon()
        .hash_password(pw.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| Error::internal(e.to_string()))
}

fn verify_password(pw: &str, hash: &str) -> bool {
    PasswordHash::new(hash).map(|h| argon().verify_password(pw.as_bytes(), &h).is_ok()).unwrap_or(false)
}

// ---------------------------------------------------------------------------------------------
// Setup

pub fn setup_done(app: &App) -> Result<bool> {
    Ok(app.setting("owner_password")?.is_some())
}

/// On start: when setup is not done, make a new one-time setup link and return it.
pub fn setup_link(app: &App) -> Result<Option<String>> {
    if setup_done(app)? {
        return Ok(None);
    }
    let token = random_token(24);
    app.set_setting("setup_token", &sha256_hex(&token))?;
    Ok(Some(format!("{}/setup?token={token}", app.config.public_url)))
}

pub fn setup_token_valid(app: &App, token: &str) -> Result<bool> {
    if setup_done(app)? || token.is_empty() {
        return Ok(false);
    }
    Ok(app.setting("setup_token")?.is_some_and(|h| h == sha256_hex(token)))
}

fn check_password(pw: &str) -> Result<()> {
    if pw.chars().count() < MIN_PASSWORD {
        return Err(Error::invalid(vec![
            Problem::new(
                "password_too_short",
                format!("The password needs at least {MIN_PASSWORD} characters"),
            )
            .at("password")
            .hint("A few random words make a long password that is easy to type."),
        ]));
    }
    Ok(())
}

/// Finish first-run setup: set the password and time zone, end the setup link, sign in.
/// Returns a new session token.
pub fn complete_setup(app: &App, token: &str, password: &str, time_zone: &str) -> Result<String> {
    if !setup_token_valid(app, token)? {
        return Err(Error::new(
            ErrorKind::Unauthorized,
            Problem::new("setup_link_invalid", "This setup link is not valid or was already used")
                .hint("Print a new setup link with `sendcast setup-link`, if setup is not finished."),
        ));
    }
    check_password(password)?;
    let tz: chrono_tz::Tz = time_zone.parse().map_err(|_| {
        Error::invalid(vec![
            Problem::new("bad_time_zone", format!("'{time_zone}' is not a time zone"))
                .at("time_zone")
                .hint("Use an IANA name such as Europe/Kyiv or America/New_York."),
        ])
    })?;
    let hash = hash_password(password)?;
    app.set_setting("owner_password", &hash)?;
    app.set_setting("time_zone", tz.name())?;
    app.store.write(|tx| {
        tx.execute("DELETE FROM settings WHERE key = 'setup_token'", [])?;
        Ok(())
    })?;
    password_session(app)
}

// ---------------------------------------------------------------------------------------------
// Sign-in

/// Failed sign-ins and when the next attempt is allowed.
#[derive(Debug, Default)]
pub struct Throttle {
    failures: u32,
    next_allowed: Option<Instant>,
}

impl Throttle {
    /// Seconds to wait before another attempt, if any.
    pub fn wait(&self) -> Option<u64> {
        self.next_allowed.and_then(|t| t.checked_duration_since(Instant::now())).map(|d| d.as_secs().max(1))
    }
    pub(crate) fn fail(&mut self) {
        self.failures += 1;
        if self.failures >= FREE_FAILURES {
            let secs = 1u64 << (self.failures - FREE_FAILURES).min(9); // 1 s, 2 s, 4 s ... 512 s
            self.next_allowed = Some(Instant::now() + Duration::from_secs(secs));
        }
    }
    pub(crate) fn reset(&mut self) {
        *self = Throttle::default();
    }
    /// The delay after the current failure count (for tests and messages).
    pub fn current_delay(&self) -> u64 {
        if self.failures < FREE_FAILURES { 0 } else { 1u64 << (self.failures - FREE_FAILURES).min(9) }
    }
}

pub fn sign_in(app: &App, password: &str) -> Result<String> {
    {
        let t = app.throttle.lock().unwrap();
        if let Some(wait) = t.wait() {
            return Err(Error::new(
                ErrorKind::TooMany,
                Problem::new("too_many_attempts", format!("Too many wrong passwords; wait {wait} seconds")),
            ));
        }
    }
    let Some(hash) = app.setting("owner_password")? else {
        return Err(Error::new(
            ErrorKind::Unauthorized,
            Problem::new("setup_not_done", "Setup is not finished")
                .hint("Open the setup link printed when Sendcast started."),
        ));
    };
    if verify_password(password, &hash) {
        app.throttle.lock().unwrap().reset();
        return password_session(app);
    }
    app.throttle.lock().unwrap().fail();
    Err(Error::new(
        ErrorKind::Unauthorized,
        Problem::new("wrong_password", "The password is not right").at("password"),
    ))
}

/// A full session: it has passed every step of signing in.
pub fn new_session(app: &App) -> Result<String> {
    insert_session(app, true, SESSION_DAYS * 86_400)
}

/// The session the password alone makes. With two-step sign-in on, it lasts a few minutes and
/// opens only the two-step screens until `two_factor::verify` or `enroll` makes it full.
fn password_session(app: &App) -> Result<String> {
    if app.config.two_factor {
        insert_session(app, false, crate::core::two_factor::PASSWORD_SESSION_SECS)
    } else {
        insert_session(app, false, SESSION_DAYS * 86_400)
    }
}

fn insert_session(app: &App, second_factor: bool, secs: i64) -> Result<String> {
    let token = random_token(32);
    let now = app.now();
    app.store.write(|tx| {
        tx.execute("DELETE FROM sessions WHERE expires_at < ?1", [now])?;
        tx.execute(
            "INSERT INTO sessions (hash, created_at, expires_at, second_factor) VALUES (?1, ?2, ?3, ?4)",
            params![sha256_hex(&token), now, now + secs, second_factor],
        )?;
        Ok(())
    })?;
    Ok(token)
}

/// Where a session stands: `None` when it does not exist or has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStage {
    /// Opens everything.
    Full,
    /// Passed the password only (or is from before two-step sign-in): opens only the two-step screens.
    NeedsSecondStep,
}

pub fn session_stage(app: &App, token: &str) -> Result<Option<SessionStage>> {
    let now = app.now();
    let second: Option<bool> = app.store.read(|c| {
        Ok(c.query_row(
            "SELECT second_factor FROM sessions WHERE hash = ?1 AND expires_at > ?2",
            params![sha256_hex(token), now],
            |r| r.get(0),
        )
        .optional()?)
    })?;
    Ok(second.map(|s| {
        if s || !app.config.two_factor { SessionStage::Full } else { SessionStage::NeedsSecondStep }
    }))
}

/// Whether the session opens the instance: every page, and the API for the browser.
pub fn session_valid(app: &App, token: &str) -> Result<bool> {
    Ok(session_stage(app, token)? == Some(SessionStage::Full))
}

pub fn sign_out(app: &App, token: &str) -> Result<()> {
    app.store.write(|tx| {
        tx.execute("DELETE FROM sessions WHERE hash = ?1", [sha256_hex(token)])?;
        Ok(())
    })
}

pub fn change_password(app: &App, current: &str, new: &str) -> Result<()> {
    let hash = app.setting("owner_password")?.unwrap_or_default();
    if !verify_password(current, &hash) {
        return Err(Error::new(
            ErrorKind::Unauthorized,
            Problem::new("wrong_password", "The current password is not right").at("current"),
        ));
    }
    check_password(new).map_err(|e| e.at("new"))?;
    app.set_setting("owner_password", &hash_password(new)?)?;
    // Every other session ends.
    app.store.write(|tx| {
        tx.execute("DELETE FROM sessions", [])?;
        Ok(())
    })
}

// ---------------------------------------------------------------------------------------------
// API tokens

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ApiToken {
    pub id: String,
    pub name: String,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<String>,
    pub revoked: bool,
}

/// Create a token. The token itself is returned here once and never again.
pub fn create_token(app: &App, name: &str) -> Result<(ApiToken, String)> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::invalid(vec![
            Problem::new("missing_input", "A token needs a name, such as the agent that uses it").at("name"),
        ]));
    }
    let token = format!("sct_{}", random_token(32));
    let id = crate::new_id("tok");
    let now = app.now();
    app.store.write(|tx| {
        tx.execute(
            "INSERT INTO api_tokens (id, name, hash, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, name, sha256_hex(&token), now],
        )?;
        Ok(())
    })?;
    Ok((
        ApiToken { id, name: name.into(), created_at: to_rfc3339(now), last_used_at: None, revoked: false },
        token,
    ))
}

pub fn list_tokens(app: &App) -> Result<Vec<ApiToken>> {
    app.store.read(|c| {
        let mut st = c.prepare(
            "SELECT id, name, created_at, last_used_at, revoked_at FROM api_tokens ORDER BY created_at DESC",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok(ApiToken {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    created_at: to_rfc3339(r.get(2)?),
                    last_used_at: r.get::<_, Option<i64>>(3)?.map(to_rfc3339),
                    revoked: r.get::<_, Option<i64>>(4)?.is_some(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    })
}

pub fn revoke_token(app: &App, id: &str) -> Result<ApiToken> {
    let now = app.now();
    let n = app.store.write(|tx| {
        Ok(tx.execute(
            "UPDATE api_tokens SET revoked_at = COALESCE(revoked_at, ?2) WHERE id = ?1",
            params![id, now],
        )?)
    })?;
    if n == 0 {
        return Err(Error::not_found("unknown_token", format!("No API token has the id '{id}'")));
    }
    Ok(list_tokens(app)?.into_iter().find(|t| t.id == id).expect("just updated"))
}

/// The token's id when it is valid and not revoked.
pub fn check_token(app: &App, token: &str) -> Result<Option<String>> {
    let now = app.now();
    let id: Option<String> = app.store.read(|c| {
        Ok(c.query_row(
            "SELECT id FROM api_tokens WHERE hash = ?1 AND revoked_at IS NULL",
            [sha256_hex(token)],
            |r| r.get(0),
        )
        .optional()?)
    })?;
    if let Some(id) = &id {
        app.store.write(|tx| {
            tx.execute("UPDATE api_tokens SET last_used_at = ?2 WHERE id = ?1", params![id, now])?;
            Ok(())
        })?;
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::test_app;

    #[tokio::test]
    async fn setup_link_works_once() {
        let (app, _d) = test_app().await;
        let link = setup_link(&app).unwrap().unwrap();
        let token = link.split("token=").nth(1).unwrap();
        assert!(!setup_token_valid(&app, "").unwrap(), "no link, no setup");
        assert!(!setup_token_valid(&app, "guess").unwrap());
        let session = complete_setup(&app, token, "correct horse battery", "Europe/Kyiv").unwrap();
        assert!(session_valid(&app, &session).unwrap());
        assert_eq!(app.time_zone(), chrono_tz::Europe::Kyiv);
        assert!(
            complete_setup(&app, token, "another long password", "UTC").is_err(),
            "the link stops working"
        );
        assert!(setup_link(&app).unwrap().is_none(), "second start prints no link");
    }

    #[tokio::test]
    async fn wrong_passwords_are_delayed_more_each_time() {
        let (app, _d) = test_app().await;
        let link = setup_link(&app).unwrap().unwrap();
        complete_setup(&app, link.split("token=").nth(1).unwrap(), "correct horse battery", "UTC").unwrap();
        let mut delays = vec![];
        for _ in 0..10 {
            // Clear the wait so the test does not sleep; the delay itself is what grows.
            app.throttle.lock().unwrap().next_allowed = None;
            let e = sign_in(&app, "wrong password!").unwrap_err();
            assert_eq!(e.errors[0].code, "wrong_password");
            delays.push(app.throttle.lock().unwrap().current_delay());
        }
        assert_eq!(delays, vec![0, 0, 0, 0, 1, 2, 4, 8, 16, 32]);
        let e = sign_in(&app, "correct horse battery").unwrap_err();
        assert_eq!(e.errors[0].code, "too_many_attempts", "the eleventh attempt must wait");
    }

    #[tokio::test]
    async fn sign_out_ends_the_session() {
        let (app, _d) = test_app().await;
        let link = setup_link(&app).unwrap().unwrap();
        let s = complete_setup(&app, link.split("token=").nth(1).unwrap(), "correct horse battery", "UTC")
            .unwrap();
        sign_out(&app, &s).unwrap();
        assert!(!session_valid(&app, &s).unwrap());
    }

    #[tokio::test]
    async fn tokens_are_hashed_and_revocable() {
        let (app, _d) = test_app().await;
        let (t, secret) = create_token(&app, "hermes").unwrap();
        assert!(secret.starts_with("sct_"));
        assert_eq!(check_token(&app, &secret).unwrap(), Some(t.id.clone()));
        let stored: String =
            app.store.read(|c| Ok(c.query_row("SELECT hash FROM api_tokens", [], |r| r.get(0))?)).unwrap();
        assert_ne!(stored, secret);
        assert!(!serde_json::to_string(&list_tokens(&app).unwrap()).unwrap().contains(&secret));
        revoke_token(&app, &t.id).unwrap();
        assert_eq!(check_token(&app, &secret).unwrap(), None);
    }
}
