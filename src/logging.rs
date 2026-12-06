//! Logging with a filter that drops authorization headers and known secret fields from every
//! line before it is written.

use std::io::Write;
use std::sync::{Arc, Mutex};

use tracing_subscriber::fmt::MakeWriter;

/// Field names whose values never reach a log (matched without regard to case).
const SECRET_KEYS: &[&str] = &[
    "authorization",
    "access_token",
    "refresh_token",
    "client_secret",
    "code_verifier",
    "api_token",
    "password",
    "secret",
    "token",
    "cookie",
];
const SCHEMES: &[&str] = &["bearer", "basic", "token"];
const MASK: &str = "[redacted]";

/// Replace secret values in one log line.
pub fn redact(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        if let Some((key_len, value_start)) = match_secret_key(&lower, i) {
            out.push_str(&line[i..i + key_len]);
            out.push_str(&line[i + key_len..value_start]);
            let end = value_end(bytes, value_start);
            // "Bearer abc": keep the scheme, hide the credential that follows it.
            let word = &lower[value_start..end];
            if SCHEMES.contains(&word) {
                let mut j = end;
                while j < bytes.len() && bytes[j] == b' ' {
                    j += 1;
                }
                out.push_str(&line[value_start..j]);
                let cred_end = value_end(bytes, j);
                if cred_end > j {
                    out.push_str(MASK);
                }
                i = cred_end;
                continue;
            }
            if end > value_start {
                out.push_str(MASK);
            }
            i = end;
            continue;
        }
        if let Some(len) = match_scheme(&lower, i) {
            out.push_str(&line[i..i + len]);
            let end = value_end(bytes, i + len);
            out.push_str(MASK);
            i = end;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// A secret key at `i` that is a whole word followed by a separator; returns the key length and
/// where its value starts.
fn match_secret_key(lower: &str, i: usize) -> Option<(usize, usize)> {
    let bytes = lower.as_bytes();
    if i > 0 && is_word(bytes[i - 1]) {
        return None;
    }
    for key in SECRET_KEYS {
        if lower[i..].starts_with(key) {
            let after = i + key.len();
            if after < bytes.len() && is_word(bytes[after]) {
                continue;
            }
            let mut j = after;
            let mut saw_sep = false;
            while j < bytes.len() && matches!(bytes[j], b'"' | b'\'' | b':' | b'=' | b' ') {
                if matches!(bytes[j], b':' | b'=') {
                    saw_sep = true;
                }
                j += 1;
            }
            if saw_sep {
                return Some((key.len(), j));
            }
        }
    }
    None
}

/// "Bearer " anywhere, not as part of a word.
fn match_scheme(lower: &str, i: usize) -> Option<usize> {
    let bytes = lower.as_bytes();
    if i > 0 && is_word(bytes[i - 1]) {
        return None;
    }
    let rest = &lower[i..];
    if rest.starts_with("bearer ") && rest.len() > 7 && !matches!(rest.as_bytes()[7], b' ') {
        return Some(7);
    }
    None
}

fn value_end(bytes: &[u8], start: usize) -> usize {
    let mut j = start;
    while j < bytes.len() && !matches!(bytes[j], b' ' | b'"' | b'\'' | b',' | b'}' | b'&' | b';' | b'\n') {
        j += 1;
    }
    j
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// A writer that collects one event and writes it, redacted, on drop.
pub struct RedactingWriter<W: Write> {
    inner: Arc<Mutex<W>>,
    buf: Vec<u8>,
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<W: Write> Drop for RedactingWriter<W> {
    fn drop(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(&self.buf);
        let clean = redact(&text);
        if let Ok(mut w) = self.inner.lock() {
            let _ = w.write_all(clean.as_bytes());
            let _ = w.flush();
        }
    }
}

/// Makes [`RedactingWriter`]s over one shared output.
#[derive(Clone)]
pub struct Redacting<W: Write> {
    inner: Arc<Mutex<W>>,
}

impl<W: Write> Redacting<W> {
    pub fn new(w: W) -> Self {
        Redacting { inner: Arc::new(Mutex::new(w)) }
    }
}

impl<'a, W: Write + 'a> MakeWriter<'a> for Redacting<W> {
    type Writer = RedactingWriter<W>;
    fn make_writer(&'a self) -> Self::Writer {
        RedactingWriter { inner: self.inner.clone(), buf: Vec::new() }
    }
}

/// Install the global logger on standard error. `RUST_LOG`-style level from `SENDCAST_LOG`,
/// set in the environment or the settings file.
pub fn init() {
    let level = crate::config::with_settings_file(std::env::vars().collect())
        .ok()
        .and_then(|v| v.get("SENDCAST_LOG").cloned())
        .unwrap_or_else(|| "info".into());
    let level = level.parse::<tracing::Level>().unwrap_or(tracing::Level::INFO);
    let _ = tracing_subscriber::fmt()
        .with_max_level(level)
        .with_target(false)
        .with_writer(Redacting::new(std::io::stderr()))
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_headers_and_fields() {
        let cases = [
            ("authorization: Bearer abc.def", "authorization: Bearer [redacted]"),
            ("Authorization=Basic dXNlcjpw", "Authorization=Basic [redacted]"),
            (r#"{"access_token":"tok1","name":"Ann"}"#, r#"{"access_token":"[redacted]","name":"Ann"}"#),
            (
                "refresh_token=r1&client_secret=s2&x=1",
                "refresh_token=[redacted]&client_secret=[redacted]&x=1",
            ),
            ("sent Bearer xyz to api", "sent Bearer [redacted] to api"),
            ("tokens_used: 4", "tokens_used: 4"),
            ("password= hunter2 ok", "password= [redacted] ok"),
        ];
        for (input, want) in cases {
            assert_eq!(redact(input), want, "input: {input}");
        }
    }

    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);
    impl Write for Shared {
        fn write(&mut self, d: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(d);
            Ok(d.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn logged_request_does_not_contain_token() {
        let sink = Shared::default();
        let subscriber =
            tracing_subscriber::fmt().with_writer(Redacting::new(sink.clone())).with_ansi(false).finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                authorization = "Bearer sk-live-SECRET",
                url = "https://api.x.com/2/tweets",
                "request"
            );
            tracing::info!("body {}", r#"{"refresh_token":"rt-SECRET"}"#);
        });
        let out = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
        assert!(out.contains("https://api.x.com/2/tweets"));
        assert!(!out.contains("SECRET"), "log leaked a secret: {out}");
    }
}
