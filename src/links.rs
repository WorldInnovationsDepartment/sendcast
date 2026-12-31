//! Signed public links to stored media, for platforms that fetch files themselves instead of
//! taking an upload (Instagram, Threads, TikTok photo posts, Google Business Profile).
//!
//! A link is `{public address}/public/media/{expires}/{signature}/{id}.{ext}`: it names one file,
//! stops working at `expires` (Unix seconds), and its signature is an HMAC-SHA256 of the id and
//! the expiry under a key derived from the instance's secret key, so links cannot be made for
//! other files or extended. Links exist only when the public address uses https, because the
//! platforms refuse plain http addresses.

use sha2::{Digest, Sha256};

use crate::connectors::{ConnectorError, MediaFile};

/// How long a link stays valid: long enough for a platform that fetches later (TikTok pulls the
/// photos while it processes the post) and for retries within the same day.
pub const LIFETIME_SECS: i64 = 2 * 24 * 3600;

/// The route the links point at.
pub const ROUTE: &str = "/public/media/{expires}/{signature}/{file}";

/// Makes and checks signed media links for one instance.
#[derive(Clone, Default)]
pub struct MediaLinks {
    /// The public address, without a trailing slash; absent when it is not https.
    base: Option<String>,
    key: [u8; 32],
}

impl std::fmt::Debug for MediaLinks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaLinks").field("base", &self.base).finish_non_exhaustive()
    }
}

impl MediaLinks {
    /// Links under the instance's public address, or none when it is not https.
    pub fn new(public_url: &str, key: [u8; 32]) -> MediaLinks {
        let base = public_url.starts_with("https://").then(|| public_url.trim_end_matches('/').to_string());
        MediaLinks { base, key }
    }

    /// Links under any address, http included: for tests against a local stand-in.
    pub fn for_tests(base: &str) -> MediaLinks {
        MediaLinks { base: Some(base.trim_end_matches('/').to_string()), key: [7; 32] }
    }

    /// Whether this instance can give platforms a public link.
    pub fn available(&self) -> bool {
        self.base.is_some()
    }

    /// A link to `file` valid for [`LIFETIME_SECS`] from now.
    pub fn url(&self, file: &MediaFile) -> Result<String, ConnectorError> {
        self.url_at(file, crate::now())
    }

    pub fn url_at(&self, file: &MediaFile, now: i64) -> Result<String, ConnectorError> {
        let base = self.base.as_ref().ok_or_else(|| {
            ConnectorError::invalid(NEEDS_HTTPS)
                .hint("Set SENDCAST_PUBLIC_URL to the https address of this instance.")
        })?;
        let expires = now + LIFETIME_SECS;
        Ok(format!(
            "{base}/public/media/{expires}/{}/{}.{}",
            self.signature(&file.id, expires),
            file.id,
            extension(&file.mime)
        ))
    }

    fn signature(&self, id: &str, expires: i64) -> String {
        hex::encode(hmac_sha256(&self.key, format!("{id}\n{expires}").as_bytes()))
    }

    /// The media id a link names, when its signature is right and it has not expired.
    pub fn check(&self, expires: &str, signature: &str, file: &str, now: i64) -> Option<String> {
        let expires: i64 = expires.parse().ok()?;
        if expires < now {
            return None;
        }
        let id = file.split_once('.').map_or(file, |(id, _)| id);
        let want = self.signature(id, expires);
        (want.len() == signature.len() && same(want.as_bytes(), signature.as_bytes())).then(|| id.to_string())
    }
}

/// The message when a platform needs a public link and the instance has none.
pub const NEEDS_HTTPS: &str =
    "This platform fetches media from Sendcast's public address, which must be an https address it can reach";

/// The file extension platforms expect for a media type.
pub fn extension(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/heic" => "heic",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "video/webm" => "webm",
        "application/pdf" => "pdf",
        _ => "bin",
    }
}

/// The key links are signed with, derived from the instance's secret key so it needs no file of
/// its own and changes when the secret key does.
pub fn derive_key(secret_key: &[u8; 32]) -> [u8; 32] {
    hmac_sha256(secret_key, b"sendcast public media links v1")
}

pub(crate) fn hmac_sha256(key: &[u8; 32], msg: &[u8]) -> [u8; 32] {
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for (i, k) in key.iter().enumerate() {
        ipad[i] ^= k;
        opad[i] ^= k;
    }
    let inner = Sha256::new().chain_update(ipad).chain_update(msg).finalize();
    Sha256::new().chain_update(opad).chain_update(inner).finalize().into()
}

/// Compares in time that does not depend on where the inputs differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::MediaKind;

    fn file() -> MediaFile {
        MediaFile {
            id: "m1".into(),
            name: "cat.jpg".into(),
            kind: MediaKind::Image,
            mime: "image/jpeg".into(),
            size: 10,
            width: None,
            height: None,
            duration_ms: None,
            alt: None,
            path: None,
        }
    }

    #[test]
    fn hmac_matches_rfc_4231_case_1() {
        // RFC 4231 test case 1: a 20-byte key of 0x0b (zero-padded, as HMAC pads it anyway).
        let mut key = [0u8; 32];
        key[..20].copy_from_slice(&[0x0b; 20]);
        assert_eq!(
            hex::encode(hmac_sha256(&key, b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }

    #[test]
    fn a_link_names_one_file_and_expires() {
        let l = MediaLinks::new("https://pi.example.net/", [1; 32]);
        let url = l.url_at(&file(), 1_000).unwrap();
        let rest = url.strip_prefix("https://pi.example.net/public/media/").unwrap();
        let parts: Vec<&str> = rest.split('/').collect();
        assert_eq!(parts[0], (1_000 + LIFETIME_SECS).to_string());
        assert_eq!(parts[2], "m1.jpg");
        assert_eq!(l.check(parts[0], parts[1], parts[2], 2_000).as_deref(), Some("m1"));
        assert_eq!(l.check(parts[0], parts[1], parts[2], 1_000 + LIFETIME_SECS + 1), None, "expired");
        assert_eq!(l.check(parts[0], parts[1], "m2.jpg", 2_000), None, "another file");
        let later = (1_000 + LIFETIME_SECS * 10).to_string();
        assert_eq!(l.check(&later, parts[1], parts[2], 2_000), None, "extended");
        let other = MediaLinks::new("https://pi.example.net", [2; 32]);
        assert_eq!(other.check(parts[0], parts[1], parts[2], 2_000), None, "another instance's key");
    }

    #[test]
    fn no_links_without_https() {
        let l = MediaLinks::new("http://127.0.0.1:8484", [1; 32]);
        assert!(!l.available());
        let e = l.url(&file()).unwrap_err();
        assert!(e.message.contains("https"), "{e:?}");
        assert!(MediaLinks::default().url(&file()).is_err());
    }
}
