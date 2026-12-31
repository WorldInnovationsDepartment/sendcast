//! Two-step sign-in: after the password, a 6-digit code from an authenticator app (TOTP,
//! RFC 6238: HMAC-SHA1, 30-second steps, as Google Authenticator and others expect).
//!
//! On by default (`SENDCAST_TWO_FACTOR`). The password alone makes a short session that opens
//! only the two-step screens (`second_factor = 0`); the code turns it into a full one. Sessions
//! from before two-step sign-in existed start at 0 as well, so an owner without an authenticator
//! must set one up before using the instance again. The secret is sealed in the vault; a code is
//! accepted once, one step either side of now. Wrong codes are counted apart from wrong passwords and
//! are not forgotten when the password is typed again. The full session gets a new token, so a
//! token known from before the code opens nothing.
//! `sendcast reset-two-factor` on the machine removes the authenticator when the phone is lost.

use base64::Engine;
use rand::RngCore;
use rusqlite::{OptionalExtension, params};
use sha1::{Digest, Sha1};

use crate::app::App;
use crate::core::auth::{self, SESSION_DAYS, random_token, sha256_hex};
use crate::error::{Error, ErrorKind, Problem, Result};

/// Seconds per code.
pub const STEP: i64 = 30;
/// How long a password-only session may wait for its code, in seconds.
pub const PASSWORD_SESSION_SECS: i64 = 10 * 60;
const SECRET_LEN: usize = 20;
const ISSUER: &str = "Sendcast";

const KEY_SECRET: &str = "owner_totp";
const KEY_LAST_STEP: &str = "owner_totp_last_step";

/// Whether the owner has an authenticator set up.
pub fn enrolled(app: &App) -> Result<bool> {
    Ok(app.setting(KEY_SECRET)?.is_some())
}

/// What the enrollment screen shows: the key to type and the address the QR code holds.
pub struct Enrollment {
    /// The secret in base32, in groups of four for typing.
    pub key: String,
    /// `otpauth://totp/...`: the QR code's content, and a link that opens an authenticator app.
    pub uri: String,
    /// The QR code of `uri` as an SVG document.
    pub qr_svg: String,
}

fn session_ended() -> Error {
    Error::new(
        ErrorKind::Unauthorized,
        Problem::new("not_authenticated", "This session has ended; sign in again"),
    )
}

/// The secret this session waits to confirm with a first code; made once and kept until it is
/// confirmed, so reloading the screen does not change the QR code already scanned. It belongs to
/// the session alone: another session that knows the password sees, and confirms, its own.
pub fn pending(app: &App, session: &str) -> Result<Enrollment> {
    let secret = match read_pending(app, session)? {
        Some(s) => s,
        None => {
            let mut s = vec![0u8; SECRET_LEN];
            rand::thread_rng().fill_bytes(&mut s);
            let sealed = app.vault.seal(&s)?;
            let n = app.store.write(|tx| {
                Ok(tx.execute(
                    "UPDATE sessions SET totp_pending = ?2 WHERE hash = ?1 AND totp_pending IS NULL",
                    params![sha256_hex(session), sealed],
                )?)
            })?;
            // Two loads at once: the one that came second shows the first one's secret.
            if n == 1 { s } else { read_pending(app, session)?.ok_or_else(session_ended)? }
        }
    };
    let account = app.config.public_url.split("://").nth(1).unwrap_or("sendcast").trim_end_matches('/');
    let uri = otpauth_uri(&secret, account);
    let b32 = base32(&secret);
    let key = b32
        .as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    Ok(Enrollment { key, qr_svg: qr_svg(&uri), uri })
}

/// Confirm the session's pending secret with the first code from the app: it becomes the
/// authenticator and every session ends. Returns the full session that replaces this one.
pub fn enroll(app: &App, session: &str, code: &str, device: Option<&str>) -> Result<String> {
    let Some(secret) = read_pending(app, session)? else {
        return Err(Error::new(
            ErrorKind::Conflict,
            Problem::new("no_pending_authenticator", "Open the set-up screen again to get a QR code"),
        ));
    };
    let step = accept(app, &secret, code, device)?;
    let sealed = encode(&app.vault.seal(&secret)?);
    let token = replace_session(app, session, |tx| {
        let taken: bool =
            tx.query_row("SELECT EXISTS (SELECT 1 FROM settings WHERE key = ?1)", [KEY_SECRET], |r| {
                r.get(0)
            })?;
        if taken {
            return Err(Error::new(
                ErrorKind::Conflict,
                Problem::new("authenticator_exists", "An authenticator is already set up; type its code"),
            ));
        }
        for (key, value) in [(KEY_SECRET, sealed.as_str()), (KEY_LAST_STEP, step.to_string().as_str())] {
            tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)", [key, value])?;
        }
        tx.execute("DELETE FROM sessions WHERE hash != ?1", [sha256_hex(session)])?;
        Ok(())
    })?;
    signed_in(app, device);
    Ok(token)
}

/// Check the code of a password-only session. Returns the full session that replaces it.
pub fn verify(app: &App, session: &str, code: &str, device: Option<&str>) -> Result<String> {
    let Some(secret) = read_sealed(app, KEY_SECRET)? else {
        return Err(Error::new(
            ErrorKind::Conflict,
            Problem::new("no_authenticator", "No authenticator is set up yet"),
        ));
    };
    let step = accept(app, &secret, code, device)?;
    let token = replace_session(app, session, |tx| {
        // Checked again here, so two requests at once cannot both use the code.
        let last: Option<String> = tx
            .query_row("SELECT value FROM settings WHERE key = ?1", [KEY_LAST_STEP], |r| r.get(0))
            .optional()?;
        if last.and_then(|v| v.parse::<i64>().ok()).is_some_and(|l| step <= l) {
            return Err(wrong_code());
        }
        tx.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            [KEY_LAST_STEP, step.to_string().as_str()],
        )?;
        Ok(())
    })?;
    signed_in(app, device);
    Ok(token)
}

/// Both steps were right: earlier wrong passwords and codes of this kind of caller are forgotten.
fn signed_in(app: &App, device: Option<&str>) {
    let mut t = auth::throttle(app);
    let mine = t.of(device);
    mine.password.reset();
    mine.code.reset();
}

/// Remove the authenticator and end every session; the next sign-in sets up a new one.
pub fn reset(app: &App) -> Result<bool> {
    let had = enrolled(app)?;
    app.store.write(|tx| {
        tx.execute("DELETE FROM settings WHERE key IN (?1, ?2)", [KEY_SECRET, KEY_LAST_STEP])?;
        tx.execute("DELETE FROM sessions", [])?;
        Ok(())
    })?;
    Ok(had)
}

fn wrong_code() -> Error {
    Error::new(
        ErrorKind::Unauthorized,
        Problem::new("wrong_code", "The code is not right")
            .at("code")
            .hint("Type the 6 digits your authenticator app shows now for Sendcast; each code works once."),
    )
}

/// The step the code matches, one step either side of now, and newer than the last code used.
/// Counted as wrong until the session is replaced.
fn accept(app: &App, secret: &[u8], code: &str, device: Option<&str>) -> Result<i64> {
    auth::begin_code(app, device)?;
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let now = app.now().div_euclid(STEP);
    let last: i64 = app.setting(KEY_LAST_STEP)?.and_then(|v| v.parse().ok()).unwrap_or(i64::MIN);
    let ok = code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit());
    ok.then(|| (now - 1..=now + 1).find(|&s| s > last && format!("{:06}", totp(secret, s as u64)) == code))
        .flatten()
        .ok_or_else(wrong_code)
}

/// End the password-only session and make a full one with a new token, in one transaction with
/// `also`. A session that ended meanwhile gives none.
fn replace_session(
    app: &App,
    session: &str,
    also: impl FnOnce(&rusqlite::Transaction) -> Result<()>,
) -> Result<String> {
    let now = app.now();
    let token = random_token(32);
    app.store.write(|tx| {
        also(tx)?;
        let n = tx.execute(
            "DELETE FROM sessions WHERE hash = ?1 AND expires_at > ?2",
            params![sha256_hex(session), now],
        )?;
        if n == 0 {
            return Err(session_ended());
        }
        auth::insert_session(tx, now, &token, true, SESSION_DAYS * 86_400)
    })?;
    Ok(token)
}

fn read_pending(app: &App, session: &str) -> Result<Option<Vec<u8>>> {
    let sealed: Option<Option<Vec<u8>>> = app.store.read(|c| {
        Ok(c.query_row("SELECT totp_pending FROM sessions WHERE hash = ?1", [sha256_hex(session)], |r| {
            r.get(0)
        })
        .optional()?)
    })?;
    sealed.flatten().map(|s| app.vault.open(&s)).transpose()
}

fn encode(sealed: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(sealed)
}

fn read_sealed(app: &App, key: &str) -> Result<Option<Vec<u8>>> {
    let Some(v) = app.setting(key)? else { return Ok(None) };
    let sealed = base64::engine::general_purpose::STANDARD
        .decode(v)
        .map_err(|_| Error::internal("a stored two-step secret is damaged"))?;
    Ok(Some(app.vault.open(&sealed)?))
}

// ---------------------------------------------------------------------------------------------
// TOTP, base32 and the QR code

/// The 6-digit code for a 30-second step (RFC 6238 with HMAC-SHA1, RFC 4226 truncation).
pub fn totp(secret: &[u8], step: u64) -> u32 {
    let mac = hmac_sha1(secret, &step.to_be_bytes());
    let off = (mac[19] & 0x0f) as usize;
    let bin = u32::from_be_bytes([mac[off] & 0x7f, mac[off + 1], mac[off + 2], mac[off + 3]]);
    bin % 1_000_000
}

fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..20].copy_from_slice(&Sha1::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha1::new();
    inner.update(k.map(|b| b ^ 0x36));
    inner.update(msg);
    let mut outer = Sha1::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// RFC 4648 base32 without padding, the form authenticator apps take.
pub fn base32(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::new();
    let (mut buf, mut bits) = (0u32, 0u32);
    for &b in bytes {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(ALPHABET[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

fn otpauth_uri(secret: &[u8], account: &str) -> String {
    let enc = |s: &str| {
        s.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect::<String>()
    };
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits=6&period=30",
        enc(ISSUER),
        enc(account),
        base32(secret),
        enc(ISSUER)
    )
}

/// The QR code as an SVG: black modules on white with the standard 4-module border, whatever
/// the page's colour scheme, so every camera reads it.
fn qr_svg(text: &str) -> String {
    use qrcodegen::{QrCode, QrCodeEcc};
    let Ok(qr) = QrCode::encode_text(text, QrCodeEcc::Medium) else { return String::new() };
    let n = qr.size();
    let mut path = String::new();
    for y in 0..n {
        for x in 0..n {
            if qr.get_module(x, y) {
                path.push_str(&format!("M{},{}h1v1h-1z", x + 4, y + 4));
            }
        }
    }
    let side = n + 8;
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {side} {side}" width="220" height="220" shape-rendering="crispEdges" role="img" aria-label="QR code for your authenticator app"><rect width="{side}" height="{side}" fill="#ffffff"/><path d="{path}" fill="#000000"/></svg>"##
    )
}

/// The code an authenticator app shows now for a session's pending secret.
#[cfg(test)]
pub(crate) fn pending_code(app: &App, session: &str) -> String {
    let secret = read_pending(app, session).unwrap().unwrap();
    format!("{:06}", totp(&secret, app.now().div_euclid(STEP) as u64))
}

/// The code the set-up authenticator app shows now.
#[cfg(test)]
pub(crate) fn code_now(app: &App) -> String {
    let secret = read_sealed(app, KEY_SECRET).unwrap().unwrap();
    format!("{:06}", totp(&secret, app.now().div_euclid(STEP) as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_match_rfc_6238() {
        // RFC 6238 appendix B, SHA-1, last 6 of the 8-digit values.
        let secret = b"12345678901234567890";
        for (time, code) in
            [(59u64, 287_082), (1_111_111_109, 81_804), (1_234_567_890, 5_924), (2_000_000_000, 279_037)]
        {
            assert_eq!(totp(secret, time / 30), code, "time {time}");
        }
    }

    #[test]
    fn base32_matches_rfc_4648() {
        for (plain, enc) in
            [("", ""), ("f", "MY"), ("fo", "MZXQ"), ("foo", "MZXW6"), ("foobar", "MZXW6YTBOI")]
        {
            assert_eq!(base32(plain.as_bytes()), enc);
        }
    }

    #[test]
    fn the_uri_names_the_instance_and_the_qr_code_is_drawn() {
        let uri = otpauth_uri(b"12345678901234567890", "sendcast.example.com");
        assert_eq!(
            uri,
            "otpauth://totp/Sendcast:sendcast.example.com?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Sendcast&algorithm=SHA1&digits=6&period=30"
        );
        let svg = qr_svg(&uri);
        assert!(svg.starts_with("<svg") && svg.contains("<path d=\"M"));
    }
}
