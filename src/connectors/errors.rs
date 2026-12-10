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
        ConnectorError { class, message: message.into(), hint: None, retry_after: None }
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
        ConnectorError { class, message, hint: None, retry_after }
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
