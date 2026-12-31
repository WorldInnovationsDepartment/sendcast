//! Connector errors carry one of four classes; the scheduler decides what to do from the class
//! alone (design decision 5).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorClass {
    /// Rate limit, server error, network error: retry later.
    Temporary,
    /// The platform rejected the request as invalid: fail at once.
    Invalid,
    /// The credentials no longer work: refresh once, then ask the person to reconnect.
    Credentials,
    /// Anything else, including a connector bug.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectorError {
    pub class: ErrorClass,
    pub message: String,
    /// What the person can do about it (a setup step, a guide link).
    pub hint: Option<String>,
    /// Seconds the platform asked us to wait.
    pub retry_after: Option<u64>,
    /// The request that makes something public left and its answer was lost: it may be public.
    #[serde(default)]
    pub maybe_sent: bool,
}

/// The hint of an analytics request the platform refused for a missing permission.
pub const RECONNECT_FOR_ANALYTICS: &str = "reconnect to collect analytics";

impl ConnectorError {
    /// The platform refused an analytics request because the login lacks a permission.
    pub fn analytics_permission(m: impl Into<String>) -> Self {
        Self::invalid(m).hint(RECONNECT_FOR_ANALYTICS)
    }
    pub fn is_analytics_permission(&self) -> bool {
        self.hint.as_deref() == Some(RECONNECT_FOR_ANALYTICS)
    }
    pub fn new(class: ErrorClass, message: impl Into<String>) -> Self {
        ConnectorError { class, message: message.into(), hint: None, retry_after: None, maybe_sent: false }
    }
    pub fn temporary(m: impl Into<String>) -> Self {
        Self::new(ErrorClass::Temporary, m)
    }
    pub fn invalid(m: impl Into<String>) -> Self {
        Self::new(ErrorClass::Invalid, m)
    }
    pub fn credentials(m: impl Into<String>) -> Self {
        Self::new(ErrorClass::Credentials, m)
    }
    pub fn unknown(m: impl Into<String>) -> Self {
        Self::new(ErrorClass::Unknown, m)
    }
    pub fn hint(mut self, h: impl Into<String>) -> Self {
        self.hint = Some(h.into());
        self
    }

    /// Classify an HTTP answer from a platform. `body` is a short excerpt of the answer.
    pub fn from_status(platform: &str, status: u16, body: &str, retry_after: Option<u64>) -> Self {
        let excerpt: String = body.chars().take(400).collect();
        let message = format!("{platform} answered {status}: {excerpt}");
        let class = match status {
            401 => ErrorClass::Credentials,
            408 | 425 | 429 => ErrorClass::Temporary,
            500..=599 => ErrorClass::Temporary,
            400..=499 => ErrorClass::Invalid,
            _ => ErrorClass::Unknown,
        };
        ConnectorError { class, message, hint: None, retry_after, maybe_sent: false }
    }

    /// Network failures (no answer at all) are temporary.
    pub fn from_reqwest(platform: &str, e: &reqwest::Error) -> Self {
        if e.is_redirect() {
            return ConnectorError::invalid(format!("{platform}: {}", plain(e)))
                .hint("If the server moved, connect the account again with its new address.");
        }
        let class = if e.is_decode() { ErrorClass::Unknown } else { ErrorClass::Temporary };
        ConnectorError::new(class, format!("{platform}: {}", plain(e)))
    }
}

impl std::fmt::Display for ConnectorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)?;
        if let Some(h) = &self.hint {
            write!(f, " ({h})")?;
        }
        Ok(())
    }
}

impl std::error::Error for ConnectorError {}

/// The most of an answer that is read: far more than any platform's JSON, and small enough that a
/// hostile server cannot use up the instance's memory.
pub const MAX_ANSWER: usize = 4 * 1024 * 1024;

/// An answer's body as text, of at most [`MAX_ANSWER`] bytes. Every connector reads answers
/// through this, never with `Response::text`.
pub async fn read_text(resp: reqwest::Response) -> Result<String, reqwest::Error> {
    read_text_up_to(resp, MAX_ANSWER).await
}

/// The same with another limit. A longer body is not kept: a short note, which is not JSON, takes
/// its place, so the caller reports an answer it cannot use.
pub async fn read_text_up_to(mut resp: reqwest::Response, max: usize) -> Result<String, reqwest::Error> {
    let too_long = || format!("(an answer over {} MB, which Sendcast does not read)", max / (1024 * 1024));
    if resp.content_length().is_some_and(|n| n > max as u64) {
        return Ok(too_long());
    }
    let mut body: Vec<u8> = vec![];
    while let Some(chunk) = resp.chunk().await? {
        if body.len() + chunk.len() > max {
            return Ok(too_long());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// A network error in words, without the address: a path or query may hold a secret (an upload
/// address, a webhook), and these words are stored, logged and sent in alerts.
pub fn plain(e: &reqwest::Error) -> String {
    let mut text = e.to_string();
    if let Some(u) = e.url() {
        text = text.replace(&format!(" for url ({u})"), "").replace(u.as_str(), "the address");
    }
    if e.is_redirect()
        && let Some(why) = std::error::Error::source(e)
    {
        text = format!("{text}: {why}");
    }
    text
}

/// Words from another server as one line of at most `max` characters: line breaks, control and
/// text-direction characters become spaces, so they cannot forge a log or message line.
pub fn one_line(s: &str, max: usize) -> String {
    let clean = |c: char| {
        let hidden = c.is_control()
            || matches!(c, '\u{2028}' | '\u{2029}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if hidden { ' ' } else { c }
    };
    let mut out: String = s.chars().take(max).map(clean).collect();
    if s.chars().nth(max).is_some() {
        out.push('…');
    }
    out
}

/// What an entered server said about a refusal: its own explanation when the answer has the
/// platform's shape. Anything else is not quoted, because the address may point at a server that
/// is not the platform and whose pages are not the caller's to read.
pub fn said(explanation: Option<&str>) -> String {
    match explanation.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.chars().take(400).collect(),
        None => "it gave no reason the connector can read".into(),
    }
}

/// A platform's answer to a request that makes something public, read in full.
pub struct Answer {
    pub status: u16,
    pub headers: reqwest::header::HeaderMap,
    pub text: String,
}

impl Answer {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    pub fn retry_after(&self) -> Option<u64> {
        self.headers.get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok())
    }
    pub fn json(&self, platform: &str) -> Result<serde_json::Value, ConnectorError> {
        if self.text.trim().is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_str(&self.text)
            .map_err(|_| ConnectorError::unknown(format!("{platform} sent an answer that is not JSON")))
    }
    /// The classified error of an answer that is not a success.
    pub fn error(&self, platform: &str) -> ConnectorError {
        ConnectorError::from_status(platform, self.status, &self.text, self.retry_after())
    }
}

/// Send a request that makes something public (a comment). Only a failure before the request
/// left is an ordinary network error; once it left, a lost answer is `maybe_sent`, so the caller
/// never sends it again blindly. Any answer, success or not, is returned whole.
pub async fn send_creating(platform: &str, req: reqwest::RequestBuilder) -> Result<Answer, ConnectorError> {
    let lost = |e: reqwest::Error, before: bool| {
        let mut err = ConnectorError::from_reqwest(platform, &e);
        if !before {
            err.class = ErrorClass::Unknown;
            err.maybe_sent = true;
            err.hint =
                Some(format!("The answer was lost; {platform} may have posted it. Check before retrying."));
        }
        err
    };
    let resp = req.send().await.map_err(|e| {
        let before = e.is_connect() || e.is_builder();
        lost(e, before)
    })?;
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let text = read_text(resp).await.map_err(|e| lost(e, false))?;
    Ok(Answer { status, headers, text })
}

/// Send a request and turn every non-success answer into a classified error. Returns the JSON body.
pub async fn send_json(
    platform: &str,
    req: reqwest::RequestBuilder,
) -> Result<serde_json::Value, ConnectorError> {
    let resp = req.send().await.map_err(|e| ConnectorError::from_reqwest(platform, &e))?;
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let text = read_text(resp).await.map_err(|e| ConnectorError::from_reqwest(platform, &e))?;
    if !(200..300).contains(&status) {
        return Err(ConnectorError::from_status(platform, status, &text, retry_after));
    }
    if text.trim().is_empty() {
        return Ok(serde_json::Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|_| ConnectorError::unknown(format!("{platform} sent an answer that is not JSON")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_statuses() {
        assert_eq!(ConnectorError::from_status("X", 429, "", Some(5)).class, ErrorClass::Temporary);
        assert_eq!(ConnectorError::from_status("X", 503, "", None).class, ErrorClass::Temporary);
        assert_eq!(ConnectorError::from_status("X", 401, "", None).class, ErrorClass::Credentials);
        assert_eq!(ConnectorError::from_status("X", 400, "bad", None).class, ErrorClass::Invalid);
        assert_eq!(ConnectorError::from_status("X", 403, "", None).class, ErrorClass::Invalid);
    }

    #[tokio::test]
    async fn answers_are_read_up_to_a_limit() {
        use crate::testing::{Reply, Standin};
        let s = Standin::start().await;
        s.on("GET", "/small", |_| Reply::ok(serde_json::json!({"ok": true})));
        s.on("GET", "/big", |_| Reply::bytes(200, "application/json", vec![b'1'; MAX_ANSWER + 1]));
        let http = crate::connectors::http_client();
        let r = http.get(format!("{}/small", s.base)).send().await.unwrap();
        assert_eq!(read_text(r).await.unwrap(), "{\"ok\":true}");
        let e = send_json("X", http.get(format!("{}/big", s.base))).await.unwrap_err();
        assert_eq!(e.class, ErrorClass::Unknown);
        // Without a length in the headers, the count stops it.
        let stream = futures_util::stream::iter((0..10).map(|_| Ok::<_, std::io::Error>(vec![b'x'; 1000])));
        let r: reqwest::Response = axum::http::Response::new(reqwest::Body::wrap_stream(stream)).into();
        assert!(read_text_up_to(r, 5000).await.unwrap().starts_with("(an answer over"));
    }

    #[tokio::test]
    async fn network_errors_do_not_carry_the_address() {
        let http = crate::connectors::http_client();
        let e = http.get("http://127.0.0.1:9/up/secret-path?sig=secret").send().await.unwrap_err();
        assert!(!plain(&e).contains("secret") && !plain(&e).contains("127.0.0.1"), "{}", plain(&e));
        assert!(!ConnectorError::from_reqwest("X", &e).message.contains("secret"));
    }

    #[test]
    fn words_from_elsewhere_stay_on_one_short_line() {
        assert_eq!(one_line("a\nb\r\u{1b}[31m\u{2028}c\u{202e}", 50), "a b  [31m c ");
        assert_eq!(one_line("abcdef", 3), "abc…");
    }
}
