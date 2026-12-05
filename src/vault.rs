//! Encryption of stored secrets. A 32-byte key comes from `SENDCAST_SECRET_KEY` or from the
//! key file in the data directory, created at first start with owner-only permissions.
//! Every value is sealed with XChaCha20-Poly1305 and its own random nonce:
//! `version (1) | nonce (24) | ciphertext and tag`.

use std::io::Write;
use std::path::Path;

use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;

use crate::error::{Error, Result};

const VERSION: u8 = 1;
const NONCE_LEN: usize = 24;

#[derive(Clone)]
pub struct Vault {
    cipher: XChaCha20Poly1305,
    /// The key public media links are signed with, derived from the secret key.
    link_key: [u8; 32],
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Vault(..)")
    }
}

impl Vault {
    pub fn from_key(key: &[u8; 32]) -> Vault {
        Vault { cipher: XChaCha20Poly1305::new(key.into()), link_key: crate::links::derive_key(key) }
    }

    /// The key from the environment value when given, otherwise from `key_path`
    /// (created with owner-only permissions when missing).
    pub fn load(env_key: Option<&str>, key_path: &Path) -> Result<Vault> {
        if let Some(raw) = env_key {
            return Ok(Vault::from_key(&parse_key(raw)?));
        }
        if key_path.exists() {
            let raw = std::fs::read_to_string(key_path)?;
            return Ok(Vault::from_key(&parse_key(raw.trim())?));
        }
        let mut key = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut key);
        write_owner_only(key_path, base64::engine::general_purpose::STANDARD.encode(key).as_bytes())?;
        Ok(Vault::from_key(&key))
    }

    /// The key for signing public media links (`crate::links`).
    pub fn link_key(&self) -> [u8; 32] {
        self.link_key
    }

    pub fn seal(&self, plain: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0u8; NONCE_LEN];
        rand::thread_rng().fill_bytes(&mut nonce);
        let ct = self
            .cipher
            .encrypt(XNonce::from_slice(&nonce), plain)
            .map_err(|_| Error::internal("encryption failed"))?;
        let mut out = Vec::with_capacity(1 + NONCE_LEN + ct.len());
        out.push(VERSION);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        Ok(out)
    }

    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        if sealed.len() < 1 + NONCE_LEN + 16 || sealed[0] != VERSION {
            return Err(Error::internal("a stored secret is damaged or from an unknown version"));
        }
        let (nonce, ct) = sealed[1..].split_at(NONCE_LEN);
        self.cipher.decrypt(XNonce::from_slice(nonce), ct).map_err(|_| {
            Error::internal(
                "a stored secret cannot be decrypted: the secret key does not match this database",
            )
        })
    }

    pub fn seal_json(&self, v: &serde_json::Value) -> Result<Vec<u8>> {
        self.seal(&serde_json::to_vec(v)?)
    }

    pub fn open_json(&self, sealed: &[u8]) -> Result<serde_json::Value> {
        Ok(serde_json::from_slice(&self.open(sealed)?)?)
    }
}

/// Accepts 64 hex characters or base64 of 32 bytes.
pub fn parse_key(raw: &str) -> Result<[u8; 32]> {
    let raw = raw.trim();
    let bytes = if raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        hex::decode(raw).ok()
    } else {
        base64::engine::general_purpose::STANDARD.decode(raw).ok()
    };
    bytes.and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok()).ok_or_else(|| {
        Error::invalid(vec![crate::error::Problem::new("bad_secret_key", "The secret key is not 32 bytes")
            .at("SENDCAST_SECRET_KEY")
            .hint("Give 64 hex characters or base64 of 32 bytes, for example from `openssl rand -base64 32`.")])
    })
}

/// Create `path` readable and writable by its owner only, failing if it exists.
pub fn write_owner_only(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    f.write_all(data)?;
    f.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_with_fresh_nonce() {
        let v = Vault::from_key(&[7u8; 32]);
        let a = v.seal(b"token-123").unwrap();
        let b = v.seal(b"token-123").unwrap();
        assert_ne!(a, b, "each value has its own nonce");
        assert_eq!(v.open(&a).unwrap(), b"token-123");
        assert!(!a.windows(9).any(|w| w == b"token-123"));
    }

    #[test]
    fn wrong_key_fails() {
        let sealed = Vault::from_key(&[1u8; 32]).seal(b"secret").unwrap();
        let err = Vault::from_key(&[2u8; 32]).open(&sealed).unwrap_err();
        assert!(err.to_string().contains("does not match"));
    }

    #[test]
    fn tampered_value_fails() {
        let v = Vault::from_key(&[3u8; 32]);
        let mut sealed = v.seal(b"secret").unwrap();
        let last = sealed.len() - 1;
        sealed[last] ^= 0x01;
        assert!(v.open(&sealed).is_err());
    }

    #[test]
    fn key_file_created_owner_only_and_reused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.key");
        let a = Vault::load(None, &path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let sealed = a.seal(b"x").unwrap();
        let b = Vault::load(None, &path).unwrap();
        assert_eq!(b.open(&sealed).unwrap(), b"x");
    }

    #[test]
    fn key_from_environment() {
        let dir = tempfile::tempdir().unwrap();
        let hex_key = "11".repeat(32);
        let v = Vault::load(Some(&hex_key), &dir.path().join("unused.key")).unwrap();
        assert!(!dir.path().join("unused.key").exists());
        assert_eq!(v.open(&v.seal(b"y").unwrap()).unwrap(), b"y");
        assert!(parse_key("short").is_err());
    }
}
