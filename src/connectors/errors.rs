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
        let class = if e.is_decode() { ErrorClass::Unknown } else { ErrorClass::Temporary };
        // reqwest's message may contain the address but never headers.
        ConnectorError::new(class, format!("{platform}: {e}"))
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
        let mut err = ConnectorError::from_reqwest(platform, &e.without_url());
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
    let text = resp.text().await.map_err(|e| lost(e, false))?;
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
    let text = resp.text().await.map_err(|e| ConnectorError::from_reqwest(platform, &e))?;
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
}
