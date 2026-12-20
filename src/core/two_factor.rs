//! Two-step sign-in: after the password, a 6-digit code from an authenticator app (TOTP,
//! RFC 6238: HMAC-SHA1, 30-second steps, as Google Authenticator and others expect).
//!
//! On by default (`SENDCAST_TWO_FACTOR`). The password alone makes a short session that opens
//! only the two-step screens (`second_factor = 0`); the code turns it into a full one. Sessions
//! from before two-step sign-in existed start at 0 as well, so an owner without an authenticator
//! must set one up before using the instance again. The secret is sealed in the vault; a code is
//! accepted once, one step either side of now, and wrong codes share the password throttle.
//! `sendcast reset-two-factor` on the machine removes the authenticator when the phone is lost.

use base64::Engine;
use rand::RngCore;
use rusqlite::params;
use sha1::{Digest, Sha1};

use crate::app::App;
use crate::core::auth::{SESSION_DAYS, sha256_hex};
use crate::error::{Error, ErrorKind, Problem, Result};

/// Seconds per code.
pub const STEP: i64 = 30;
/// How long a password-only session may wait for its code, in seconds.
pub const PASSWORD_SESSION_SECS: i64 = 10 * 60;
const SECRET_LEN: usize = 20;
const ISSUER: &str = "Sendcast";

const KEY_SECRET: &str = "owner_totp";
const KEY_PENDING: &str = "owner_totp_pending";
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

/// The secret waiting to be confirmed with a first code; made once and kept until it is
/// confirmed, so reloading the screen does not change the QR code already scanned.
pub fn pending(app: &App) -> Result<Enrollment> {
    let secret = match read_sealed(app, KEY_PENDING)? {
        Some(s) => s,
        None => {
            let mut s = vec![0u8; SECRET_LEN];
            rand::thread_rng().fill_bytes(&mut s);
            write_sealed(app, KEY_PENDING, &s)?;
            s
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

/// Confirm the pending secret with the first code from the app: it becomes the authenticator,
/// this session becomes a full one, and every other session ends.
pub fn enroll(app: &App, session: &str, code: &str) -> Result<()> {
    throttled(app)?;
    let Some(secret) = read_sealed(app, KEY_PENDING)? else {
        return Err(Error::new(
            ErrorKind::Conflict,
            Problem::new("no_pending_authenticator", "Open the set-up screen again to get a QR code"),
        ));
    };
    let step = accept(app, &secret, code)?;
    write_sealed(app, KEY_SECRET, &secret)?;
    app.set_setting(KEY_LAST_STEP, &step.to_string())?;
    app.store.write(|tx| {
        tx.execute("DELETE FROM settings WHERE key = ?1", [KEY_PENDING])?;
        Ok(())
    })?;
    upgrade(app, session, true)
}

/// Check the code of a password-only session and make it a full one.
pub fn verify(app: &App, session: &str, code: &str) -> Result<()> {
    throttled(app)?;
    let Some(secret) = read_sealed(app, KEY_SECRET)? else {
        return Err(Error::new(
            ErrorKind::Conflict,
            Problem::new("no_authenticator", "No authenticator is set up yet"),
        ));
    };
    let step = accept(app, &secret, code)?;
    app.set_setting(KEY_LAST_STEP, &step.to_string())?;
    upgrade(app, session, false)
}

/// Remove the authenticator and end every session; the next sign-in sets up a new one.
pub fn reset(app: &App) -> Result<bool> {
    let had = enrolled(app)?;
    app.store.write(|tx| {
        tx.execute(
            "DELETE FROM settings WHERE key IN (?1, ?2, ?3)",
            [KEY_SECRET, KEY_PENDING, KEY_LAST_STEP],
        )?;
        tx.execute("DELETE FROM sessions", [])?;
        Ok(())
    })?;
    Ok(had)
}

fn throttled(app: &App) -> Result<()> {
    if let Some(wait) = app.throttle.lock().unwrap().wait() {
        return Err(Error::new(
            ErrorKind::TooMany,
            Problem::new("too_many_attempts", format!("Too many wrong attempts; wait {wait} seconds")),
        ));
    }
    Ok(())
}

/// The step the code matches, one step either side of now, and newer than the last code used.
fn accept(app: &App, secret: &[u8], code: &str) -> Result<i64> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let now = app.now().div_euclid(STEP);
    let last: i64 = app.setting(KEY_LAST_STEP)?.and_then(|v| v.parse().ok()).unwrap_or(i64::MIN);
    let ok = code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit());
    let found = ok
        .then(|| (now - 1..=now + 1).find(|&s| s > last && format!("{:06}", totp(secret, s as u64)) == code))
        .flatten();
    match found {
        Some(step) => {
            app.throttle.lock().unwrap().reset();
            Ok(step)
        }
        None => {
            app.throttle.lock().unwrap().fail();
            Err(Error::new(
                ErrorKind::Unauthorized,
                Problem::new("wrong_code", "The code is not right").at("code").hint(
                    "Type the 6 digits your authenticator app shows now for Sendcast; each code works once.",
                ),
            ))
        }
    }
}

/// Make the session a full one for the usual length, and with `only`, end all other sessions.
fn upgrade(app: &App, session: &str, only: bool) -> Result<()> {
    let now = app.now();
    let hash = sha256_hex(session);
    app.store.write(|tx| {
        if only {
            tx.execute("DELETE FROM sessions WHERE hash != ?1", [&hash])?;
        }
        tx.execute(
            "UPDATE sessions SET second_factor = 1, expires_at = ?2 WHERE hash = ?1",
            params![hash, now + SESSION_DAYS * 86_400],
        )?;
        Ok(())
    })
}

fn read_sealed(app: &App, key: &str) -> Result<Option<Vec<u8>>> {
    let Some(v) = app.setting(key)? else { return Ok(None) };
    let sealed = base64::engine::general_purpose::STANDARD
        .decode(v)
        .map_err(|_| Error::internal("a stored two-step secret is damaged"))?;
    Ok(Some(app.vault.open(&sealed)?))
}

fn write_sealed(app: &App, key: &str, secret: &[u8]) -> Result<()> {
    let sealed = app.vault.seal(secret)?;
    app.set_setting(key, &base64::engine::general_purpose::STANDARD.encode(sealed))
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

/// The code an authenticator app shows now: for the pending secret, or the set-up one.
#[cfg(test)]
pub(crate) fn code_now(app: &App, pending: bool) -> String {
    let secret = read_sealed(app, if pending { KEY_PENDING } else { KEY_SECRET }).unwrap().unwrap();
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
