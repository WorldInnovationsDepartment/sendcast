//! The owner's password, sessions, the one-time setup link, API tokens and the sign-in throttle.
//! Passwords are hashed with Argon2id; sessions, setup links and API tokens are random and stored
//! only as SHA-256 hashes.

use std::collections::HashMap;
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
    password_session(app, &hash)
}

// ---------------------------------------------------------------------------------------------
// Sign-in

/// Wrong attempts at one secret, and when the next attempt is allowed.
#[derive(Debug, Default)]
pub struct Attempts {
    failures: u32,
    next_allowed: Option<Instant>,
}

impl Attempts {
    /// Seconds to wait before another attempt, if any.
    fn wait(&self) -> Option<u64> {
        self.next_allowed.and_then(|t| t.checked_duration_since(Instant::now())).map(|d| d.as_secs().max(1))
    }
    fn fail(&mut self) {
        self.failures = self.failures.saturating_add(1);
        if self.failures >= FREE_FAILURES {
            self.next_allowed = Some(Instant::now() + Duration::from_secs(self.current_delay()));
        }
    }
    /// The delay after the current failure count: 1 s, 2 s, 4 s ... 512 s.
    pub fn current_delay(&self) -> u64 {
        if self.failures < FREE_FAILURES { 0 } else { 1u64 << (self.failures - FREE_FAILURES).min(9) }
    }
    /// Start an attempt. It counts as wrong from here on, before the slow check runs, so parallel
    /// attempts cannot all pass the same check; `Err` holds the seconds to wait.
    pub(crate) fn begin(&mut self) -> std::result::Result<(), u64> {
        if let Some(wait) = self.wait() {
            return Err(wait);
        }
        self.fail();
        Ok(())
    }
    /// The attempt was right: take back its own count, but forget no earlier wrong ones.
    pub(crate) fn undo(&mut self) {
        self.failures = self.failures.saturating_sub(1);
        self.next_allowed = None;
    }
    pub(crate) fn reset(&mut self) {
        *self = Attempts::default();
    }
    #[cfg(test)]
    pub(crate) fn skip_wait(&mut self) {
        self.next_allowed = None;
    }
}

/// The wrong passwords and codes of one kind of caller.
#[derive(Debug, Default)]
pub struct SignInAttempts {
    pub password: Attempts,
    /// Counted apart from the password: a right password says nothing about the codes tried.
    pub code: Attempts,
}

/// Failed sign-ins, kept in memory. Browsers that signed in before carry a device cookie and are
/// counted each on their own, so a stranger who types wrong passwords all day cannot keep the
/// owner's browser out. Everyone else shares one count.
#[derive(Debug, Default)]
pub struct Throttle {
    pub others: SignInAttempts,
    known: HashMap<String, SignInAttempts>,
    /// Wrong current passwords on the change-password form.
    pub change: Attempts,
}

impl Throttle {
    pub(crate) fn of(&mut self, device: Option<&str>) -> &mut SignInAttempts {
        match device {
            Some(d) => self.known.entry(d.to_string()).or_default(),
            None => &mut self.others,
        }
    }
}

fn too_many(what: &str, wait: u64) -> Error {
    Error::new(
        ErrorKind::TooMany,
        Problem::new("too_many_attempts", format!("Too many wrong {what}; wait {wait} seconds")),
    )
}

pub(crate) fn throttle(app: &App) -> std::sync::MutexGuard<'_, Throttle> {
    app.throttle.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn begin_code(app: &App, device: Option<&str>) -> Result<()> {
    throttle(app).of(device).code.begin().map_err(|w| too_many("attempts", w))
}

/// What a device cookie is signed over. The password hash is part of it, so a new password makes
/// every earlier device cookie worthless.
fn device_signature(app: &App, id: &str) -> Result<String> {
    let password = app.setting("owner_password")?.unwrap_or_default();
    let msg = format!("known device\n{id}\n{password}");
    Ok(hex::encode(crate::links::hmac_sha256(&app.vault.link_key(), msg.as_bytes())))
}

/// A cookie value for a browser that has just signed in fully. It opens nothing; it only gives
/// the browser its own count of wrong attempts.
pub fn new_device(app: &App) -> Result<String> {
    let id = random_token(16);
    let signature = device_signature(app, &id)?;
    Ok(format!("{id}.{signature}"))
}

/// The device id of a cookie this instance signed.
pub fn known_device(app: &App, cookie: &str) -> Option<String> {
    let (id, signature) = cookie.split_once('.')?;
    let want = device_signature(app, id).ok()?;
    // Compared as hashes, so the time taken says nothing about how much of it was right.
    (sha256_hex(&want) == sha256_hex(signature)).then(|| id.to_string())
}

/// Check the password and make a session. `device` is the browser's `known_device`, if any.
pub fn sign_in(app: &App, password: &str, device: Option<&str>) -> Result<String> {
    let Some(hash) = app.setting("owner_password")? else {
        return Err(Error::new(
            ErrorKind::Unauthorized,
            Problem::new("setup_not_done", "Setup is not finished")
                .hint("Open the setup link printed when Sendcast started."),
        ));
    };
    throttle(app).of(device).password.begin().map_err(|w| too_many("passwords", w))?;
    if verify_password(password, &hash) {
        {
            let mut t = throttle(app);
            let mine = &mut t.of(device).password;
            // With two-step sign-in the password is only half of it: earlier wrong ones are
            // forgotten when the code is right too.
            if app.config.two_factor { mine.undo() } else { mine.reset() }
        }
        return password_session(app, &hash);
    }
    Err(wrong_password("The password is not right", "password"))
}

fn wrong_password(message: &str, field: &str) -> Error {
    Error::new(ErrorKind::Unauthorized, Problem::new("wrong_password", message).at(field))
}

/// A full session: it has passed every step of signing in.
#[cfg(test)]
pub fn new_session(app: &App) -> Result<String> {
    let token = random_token(32);
    app.store.write(|tx| insert_session(tx, app.now(), &token, true, SESSION_DAYS * 86_400))?;
    Ok(token)
}

/// The session the password alone makes. With two-step sign-in on, it lasts a few minutes and
/// opens only the two-step screens until `two_factor::verify` or `enroll` replaces it with a full
/// one. `checked` is the hash the password matched: when it was changed meanwhile, there is no
/// session.
fn password_session(app: &App, checked: &str) -> Result<String> {
    let secs = if app.config.two_factor {
        crate::core::two_factor::PASSWORD_SESSION_SECS
    } else {
        SESSION_DAYS * 86_400
    };
    let token = random_token(32);
    app.store.write(|tx| {
        let current: Option<String> = tx
            .query_row("SELECT value FROM settings WHERE key = 'owner_password'", [], |r| r.get(0))
            .optional()?;
        if current.as_deref() != Some(checked) {
            return Err(wrong_password(
                "The password was just changed; sign in with the new one",
                "password",
            ));
        }
        insert_session(tx, app.now(), &token, false, secs)
    })?;
    Ok(token)
}

pub(crate) fn insert_session(
    tx: &rusqlite::Transaction,
    now: i64,
    token: &str,
    second_factor: bool,
    secs: i64,
) -> Result<()> {
    tx.execute("DELETE FROM sessions WHERE expires_at < ?1", [now])?;
    tx.execute(
        "INSERT INTO sessions (hash, created_at, expires_at, second_factor) VALUES (?1, ?2, ?3, ?4)",
        params![sha256_hex(token), now, now + secs, second_factor],
    )?;
    Ok(())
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

/// Change the password from a signed-in browser. Every session ends; the returned one replaces
/// `session` and has passed exactly the steps that one had.
pub fn change_password(app: &App, session: &str, current: &str, new: &str) -> Result<String> {
    check_password(new).map_err(|e| e.at("new"))?;
    throttle(app).change.begin().map_err(|w| too_many("passwords", w))?;
    let hash = app.setting("owner_password")?.unwrap_or_default();
    if !verify_password(current, &hash) {
        return Err(wrong_password("The current password is not right", "current"));
    }
    throttle(app).change.reset();
    let new_hash = hash_password(new)?;
    let token = random_token(32);
    let now = app.now();
    app.store.write(|tx| {
        let second_factor: Option<bool> = tx
            .query_row(
                "SELECT second_factor FROM sessions WHERE hash = ?1 AND expires_at > ?2",
                params![sha256_hex(session), now],
                |r| r.get(0),
            )
            .optional()?;
        let Some(second_factor) = second_factor else {
            return Err(Error::new(
                ErrorKind::Unauthorized,
                Problem::new("not_authenticated", "This session has ended; sign in again"),
            ));
        };
        let n = tx.execute(
            "UPDATE settings SET value = ?1 WHERE key = 'owner_password' AND value = ?2",
            params![new_hash, hash],
        )?;
        if n == 0 {
            return Err(wrong_password("The password was changed meanwhile", "current"));
        }
        tx.execute("DELETE FROM sessions", [])?;
        insert_session(tx, now, &token, second_factor, SESSION_DAYS * 86_400)
    })?;
    Ok(token)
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
            throttle(&app).others.password.skip_wait();
            let e = sign_in(&app, "wrong password!", None).unwrap_err();
            assert_eq!(e.errors[0].code, "wrong_password");
            delays.push(throttle(&app).others.password.current_delay());
        }
        assert_eq!(delays, vec![0, 0, 0, 0, 1, 2, 4, 8, 16, 32]);
        let e = sign_in(&app, "correct horse battery", None).unwrap_err();
        assert_eq!(e.errors[0].code, "too_many_attempts", "the eleventh attempt must wait");
    }

    async fn set_up(app: &App) -> String {
        let link = setup_link(app).unwrap().unwrap();
        complete_setup(app, link.split("token=").nth(1).unwrap(), "correct horse battery", "UTC").unwrap()
    }

    #[tokio::test]
    async fn a_stranger_cannot_lock_out_a_known_browser() {
        let (app, _d) = test_app().await;
        set_up(&app).await;
        let device = new_device(&app).unwrap();
        for _ in 0..FREE_FAILURES {
            let _ = sign_in(&app, "wrong password!", None);
        }
        assert_eq!(
            sign_in(&app, "correct horse battery", None).unwrap_err().errors[0].code,
            "too_many_attempts"
        );
        let known = known_device(&app, &device).expect("signed by this instance");
        sign_in(&app, "correct horse battery", Some(&known)).unwrap();
        // A made-up or altered cookie is a stranger's.
        assert_eq!(known_device(&app, &format!("x{device}")), None);
        assert_eq!(known_device(&app, "abc.def"), None);
        // A known browser gets no endless guesses either.
        for _ in 0..FREE_FAILURES {
            let _ = sign_in(&app, "wrong password!", Some(&known));
        }
        assert_eq!(
            sign_in(&app, "correct horse battery", Some(&known)).unwrap_err().errors[0].code,
            "too_many_attempts"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn parallel_wrong_passwords_get_one_guess_per_wait() {
        let (app, _d) = test_app().await;
        set_up(&app).await;
        let tries: Vec<_> = (0..16)
            .map(|_| {
                let app = app.clone();
                std::thread::spawn(move || sign_in(&app, "wrong password!", None).unwrap_err())
            })
            .collect();
        let checked = tries
            .into_iter()
            .map(|t| t.join().unwrap())
            .filter(|e| e.errors[0].code == "wrong_password")
            .count();
        assert!(checked <= FREE_FAILURES as usize + 1, "{checked} passwords were checked");
    }

    #[tokio::test]
    async fn changing_the_password_is_throttled_and_keeps_the_sessions_steps() {
        let (app, _d) = test_app().await;
        let s = set_up(&app).await;
        let device = new_device(&app).unwrap();
        let old_hash = app.setting("owner_password").unwrap().unwrap();
        let new = change_password(&app, &s, "correct horse battery", "another long password").unwrap();
        assert!(!session_valid(&app, &s).unwrap(), "the old session ended");
        assert!(session_valid(&app, &new).unwrap());
        let second: bool = app
            .store
            .read(|c| Ok(c.query_row("SELECT second_factor FROM sessions", [], |r| r.get(0))?))
            .unwrap();
        assert!(!second, "a password-only session does not become a two-step one");
        assert_eq!(known_device(&app, &device), None, "a new password ends known devices");
        // A sign-in that matched the old hash just before the change gets no session.
        assert!(password_session(&app, &old_hash).is_err());
        for _ in 0..FREE_FAILURES {
            let e = change_password(&app, &new, "a wrong password", "yet another password").unwrap_err();
            assert_eq!(e.errors[0].code, "wrong_password");
        }
        let e = change_password(&app, &new, "another long password", "yet another password").unwrap_err();
        assert_eq!(e.errors[0].code, "too_many_attempts");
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
