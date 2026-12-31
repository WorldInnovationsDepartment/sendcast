//! What the Google connectors share (design decisions 2 and 6): one Google Cloud project for
//! YouTube and Google Business Profile (app family `google`), the browser login with offline
//! access and PKCE, renewal with the refresh token, Google's error bodies, and the resumable
//! upload that saves the last byte Google confirmed. Shared setup page: `docs/connectors/google.md`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;

/// The app family both Google connectors store their keys under.
pub const FAMILY: &str = "google";
/// Google's login address and token address.
pub const ACCOUNTS: &str = "https://accounts.google.com";
pub const OAUTH: &str = "https://oauth2.googleapis.com";
/// The shared setup page.
pub const SETUP_GUIDE: &str = "docs/connectors/google.md";
/// Where a Google project is created and its OAuth client made.
pub const CONSOLE: &str = "https://console.cloud.google.com/apis/credentials";

/// What the account shows when Google refuses to renew access. Projects whose consent screen is
/// left in "Testing" get refresh tokens that end seven days after the login.
pub const TESTING_MODE_NOTE: &str = "Google projects left in testing mode lose access seven days after connecting: publish the app on the OAuth consent screen (Audience → Publish app), then reconnect";

/// The login and renewal against Google's OAuth 2.0 endpoints.
#[derive(Debug, Clone)]
pub struct GoogleOauth {
    accounts: String,
    oauth: String,
}

impl Default for GoogleOauth {
    fn default() -> Self {
        GoogleOauth::new(ACCOUNTS, OAUTH)
    }
}

impl GoogleOauth {
    /// Endpoints on stand-ins instead of Google (tests).
    pub fn new(accounts: &str, oauth: &str) -> GoogleOauth {
        GoogleOauth {
            accounts: accounts.trim_end_matches('/').into(),
            oauth: oauth.trim_end_matches('/').into(),
        }
    }

    /// The consent address: offline access (a refresh token), the consent screen every time (so
    /// Google issues a refresh token again on a reconnect), and PKCE.
    pub fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        challenge: &str,
        scopes: &[&str],
    ) -> Result<String, ConnectorError> {
        let scope = scopes.join(" ");
        let url = reqwest::Url::parse_with_params(
            &format!("{}/o/oauth2/v2/auth", self.accounts),
            &[
                ("response_type", "code"),
                ("client_id", app.client_id.as_str()),
                ("redirect_uri", redirect_uri),
                ("scope", scope.as_str()),
                ("state", state),
                ("access_type", "offline"),
                ("prompt", "consent"),
                ("include_granted_scopes", "true"),
                ("code_challenge", challenge),
                ("code_challenge_method", "S256"),
            ],
        )
        .map_err(|e| ConnectorError::unknown(e.to_string()))?;
        Ok(url.to_string())
    }

    /// Exchange the login code for tokens and check that every scope in `needed` was granted
    /// (Google lets the person untick permissions on the consent screen).
    #[allow(clippy::too_many_arguments)]
    pub async fn exchange(
        &self,
        platform: &str,
        http: &reqwest::Client,
        app: &AppKeys,
        redirect_uri: &str,
        code: &str,
        verifier: &str,
        needed: &[&str],
    ) -> Result<Value, ConnectorError> {
        let token = send(
            platform,
            http.post(format!("{}/token", self.oauth)).form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect_uri),
                ("client_id", &app.client_id),
                ("client_secret", &app.client_secret),
                ("code_verifier", verifier),
            ]),
        )
        .await?;
        if !token["access_token"].is_string() {
            return Err(ConnectorError::unknown(format!(
                "{platform}: Google's token answer had no access token"
            )));
        }
        let granted: Vec<&str> = token["scope"].as_str().unwrap_or_default().split(' ').collect();
        let missing: Vec<&str> = needed.iter().copied().filter(|s| !granted.contains(s)).collect();
        if token["scope"].is_string() && !missing.is_empty() {
            return Err(ConnectorError::invalid(format!(
                "{platform}: Google did not grant {}",
                missing.join(", ")
            ))
            .hint("Connect again and leave every permission ticked on Google's consent screen."));
        }
        Ok(token)
    }

    /// Renew access with the refresh token. `Ok(None)` when no refresh token is stored. A refusal
    /// (`invalid_grant`: expired, revoked, or the seven-day limit of a project in testing mode) is
    /// a credentials error whose message names the testing-mode limit, so the account shows
    /// "reconnect" with the likely reason.
    pub async fn refresh(
        &self,
        platform: &str,
        http: &reqwest::Client,
        app: Option<&AppKeys>,
        secret: &Value,
    ) -> Result<Option<Renewed>, ConnectorError> {
        let Some(rt) = secret["refresh_token"].as_str().filter(|s| !s.is_empty()) else { return Ok(None) };
        let app = app.ok_or_else(|| {
            ConnectorError::credentials(format!("{platform}: the Google project's keys are missing"))
        })?;
        let token = send(
            platform,
            http.post(format!("{}/token", self.oauth)).form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", rt),
                ("client_id", &app.client_id),
                ("client_secret", &app.client_secret),
            ]),
        )
        .await
        .map_err(|e| {
            if e.class == ErrorClass::Temporary || e.class == ErrorClass::Unknown {
                return e;
            }
            ConnectorError::credentials(format!(
                "Google refused to renew access ({}). {TESTING_MODE_NOTE}.",
                e.message
            ))
            .hint(format!("See {}", guide_url(SETUP_GUIDE)))
        })?;
        let mut renewed = secret.clone();
        renewed["access_token"] = token["access_token"].clone();
        // Google answers a refresh without a new refresh token; the old one stays valid.
        if let Some(new_rt) = token["refresh_token"].as_str() {
            renewed["refresh_token"] = json!(new_rt);
        }
        if let Some(scope) = token["scope"].as_str() {
            renewed["scope"] = json!(scope);
        }
        Ok(Some(Renewed { has_refresh: true, expires_in: token["expires_in"].as_i64(), secret: renewed }))
    }
}

/// The secret saved for a Google account: the tokens only.
pub fn secret_of(token: &Value) -> Value {
    let mut s = json!({"access_token": token["access_token"]});
    if let Some(rt) = token["refresh_token"].as_str() {
        s["refresh_token"] = json!(rt);
    }
    if let Some(scope) = token["scope"].as_str() {
        s["scope"] = json!(scope);
    }
    s
}

// ---------------------------------------------------------------------------------------------
// Errors

/// Google's error answer: `{"error": {"code", "message", "status", "errors": [{"reason"}]}}` for
/// APIs, `{"error": "invalid_grant", "error_description": "…"}` for OAuth. Returns
/// `(message, reason or status)`.
pub fn parse_error(body: &str) -> (String, String) {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let e = &v["error"];
    if let Some(code) = e.as_str() {
        let desc = v["error_description"].as_str().unwrap_or_default();
        let msg = if desc.is_empty() { code.to_string() } else { format!("{code}: {desc}") };
        return (msg, code.to_string());
    }
    let message = e["message"].as_str().map(String::from).unwrap_or_else(|| body.chars().take(400).collect());
    let reason = e["errors"][0]["reason"]
        .as_str()
        .or_else(|| e["details"][0]["reason"].as_str())
        .or_else(|| e["status"].as_str())
        .unwrap_or_default()
        .to_string();
    (message, reason)
}

/// Classify a Google answer, keeping Google's own message.
pub fn classify(platform: &str, status: u16, body: &str, retry_after: Option<u64>) -> ConnectorError {
    let (message, reason) = parse_error(body);
    let text = if reason.is_empty() {
        format!("{platform} answered {status}: {message}")
    } else {
        format!("{platform} answered {status} ({reason}): {message}")
    };
    let mut e = ConnectorError::from_status(platform, status, body, retry_after);
    e.message = text;
    match reason.as_str() {
        "invalid_grant" | "unauthorized_client" => e.class = ErrorClass::Credentials,
        "insufficientPermissions" | "ACCESS_TOKEN_SCOPE_INSUFFICIENT" | "authError" => {
            e.class = ErrorClass::Credentials;
            e.hint = Some("Reconnect and leave every permission ticked on Google's consent screen.".into());
        }
        "rateLimitExceeded" | "userRateLimitExceeded" | "backendError" => e.class = ErrorClass::Temporary,
        "quotaExceeded"
        | "dailyLimitExceeded"
        | "uploadLimitExceeded"
        | "defaultVideoInsertPerDayPerProject" => {
            // The quota renews at midnight Pacific time: retrying within minutes changes nothing.
            e.class = ErrorClass::Invalid;
            e.hint = Some(
                "The Google project's daily quota is used up; it renews at midnight Pacific time. Publish again after that."
                    .into(),
            );
        }
        _ => {}
    }
    e
}

/// Send a request and return the JSON body; Google's error answers are classified by
/// [`classify`]. No answer at all is temporary, as in `send_json`.
pub async fn send(platform: &str, req: reqwest::RequestBuilder) -> Result<Value, ConnectorError> {
    let resp = req.send().await.map_err(|e| ConnectorError::from_reqwest(platform, &e))?;
    read(platform, resp).await
}

/// Read an answer already received.
pub async fn read(platform: &str, resp: reqwest::Response) -> Result<Value, ConnectorError> {
    let status = resp.status().as_u16();
    let retry_after = retry_after(&resp);
    let text = crate::connectors::errors::read_text(resp)
        .await
        .map_err(|e| ConnectorError::from_reqwest(platform, &e))?;
    if !(200..300).contains(&status) {
        return Err(classify(platform, status, &text, retry_after));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|_| ConnectorError::unknown(format!("{platform} sent an answer that is not JSON")))
}

fn retry_after(resp: &reqwest::Response) -> Option<u64> {
    resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok())
}

// ---------------------------------------------------------------------------------------------
// Resumable upload

/// Google asks for pieces in multiples of 256 KiB (except the last).
pub const PIECE_UNIT: u64 = 256 * 1024;
/// Part of a piece read from disk at a time.
const READ_CHUNK: usize = 256 * 1024;

/// A resumable upload session, saved in a target's progress. The session address carries no
/// token: requests to it still send the `Authorization` header.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// The session address from the `Location` header of the start request.
    pub url: String,
    /// The file's size in bytes.
    pub size: u64,
    /// Bytes Google confirmed (the `Range` header of its last `308`), so the next piece starts here.
    #[serde(default)]
    pub confirmed: u64,
}

/// What the session says.
#[derive(Debug, Clone, PartialEq)]
pub enum Probe {
    /// Bytes still missing: continue from this offset.
    Missing { confirmed: u64 },
    /// The upload finished: the created resource.
    Done(Value),
    /// The session is gone (`404`, `410`): start a new one from the first byte.
    Expired,
}

/// A network error without the request's address (a session address is a capability).
fn net_error(platform: &str, e: reqwest::Error) -> ConnectorError {
    ConnectorError::from_reqwest(platform, &e.without_url())
}

/// The confirmed byte count from a `Range: bytes=0-N` header; no header means nothing was kept.
pub fn confirmed_from(range: Option<&str>) -> u64 {
    range
        .and_then(|r| r.trim().strip_prefix("bytes=").unwrap_or(r).split('-').nth(1).map(str::to_string))
        .and_then(|end| end.trim().parse::<u64>().ok())
        .map(|end| end + 1)
        .unwrap_or(0)
}

/// Start a session: `POST` the resource's metadata with the file's size and type. Returns the
/// session address. Nothing exists on the platform until the last byte arrives.
pub async fn start_session(
    platform: &str,
    http: &reqwest::Client,
    url: &str,
    auth: &str,
    metadata: &Value,
    size: u64,
    mime: &str,
) -> Result<String, ConnectorError> {
    let resp = http
        .post(url)
        .header("authorization", auth)
        .header("x-upload-content-length", size)
        .header("x-upload-content-type", mime)
        .json(metadata)
        .send()
        .await
        .map_err(|e| ConnectorError::from_reqwest(platform, &e))?;
    let status = resp.status().as_u16();
    let location = resp.headers().get("location").and_then(|v| v.to_str().ok()).map(String::from);
    if !(200..300).contains(&status) {
        let ra = retry_after(&resp);
        let body = crate::connectors::errors::read_text(resp).await.unwrap_or_default();
        return Err(classify(platform, status, &body, ra));
    }
    location.ok_or_else(|| ConnectorError::unknown(format!("{platform} gave no upload session address")))
}

/// Ask the session how many bytes it holds (`PUT` with `Content-Range: bytes */size`).
pub async fn probe(
    platform: &str,
    http: &reqwest::Client,
    auth: &str,
    session: &Session,
) -> Result<Probe, ConnectorError> {
    let resp = http
        .put(&session.url)
        .header("authorization", auth)
        .header("content-range", format!("bytes */{}", session.size))
        .header("content-length", 0)
        .body(Vec::new())
        .send()
        .await
        .map_err(|e| net_error(platform, e))?;
    answer(platform, resp).await
}

async fn answer(platform: &str, resp: reqwest::Response) -> Result<Probe, ConnectorError> {
    let status = resp.status().as_u16();
    match status {
        308 => {
            let range = resp.headers().get("range").and_then(|v| v.to_str().ok());
            Ok(Probe::Missing { confirmed: confirmed_from(range) })
        }
        200 | 201 => read(platform, resp).await.map(Probe::Done),
        404 | 410 => Ok(Probe::Expired),
        _ => {
            let ra = retry_after(&resp);
            let body = crate::connectors::errors::read_text(resp).await.unwrap_or_default();
            let mut e = classify(platform, status, &body, ra);
            // Any 5xx leaves the session resumable: a retry asks it where to continue.
            if status >= 500 {
                e.class = ErrorClass::Temporary;
            }
            Err(e)
        }
    }
}

/// Send the file from `session.confirmed` in pieces of `piece` bytes (a multiple of
/// [`PIECE_UNIT`]), calling `confirmed` after each piece Google acknowledges so the caller saves
/// the offset. Returns the created resource, or [`Probe::Expired`]'s error when the session is gone.
///
/// A piece whose answer is lost is temporary, not unknown: the session can always be asked what
/// it holds ([`probe`]), and Google creates the resource only once, when the last byte arrives.
pub async fn send_pieces(
    platform: &str,
    http: &reqwest::Client,
    auth: &str,
    session: &mut Session,
    file: &MediaFile,
    piece: u64,
    mut confirmed: impl FnMut(&Session) -> Result<(), ConnectorError>,
) -> Result<Probe, ConnectorError> {
    let piece = (piece / PIECE_UNIT).max(1) * PIECE_UNIT;
    loop {
        if session.confirmed >= session.size {
            // Every byte is held but no resource came back: ask the session.
            return probe(platform, http, auth, session).await;
        }
        let start = session.confirmed;
        let len = piece.min(session.size - start);
        let end = start + len - 1;
        let reader = file.range_reader(READ_CHUNK, start, len).await?;
        let resp = http
            .put(&session.url)
            .header("authorization", auth)
            .header("content-type", &file.mime)
            .header("content-length", len)
            .header("content-range", format!("bytes {start}-{end}/{}", session.size))
            .body(reqwest::Body::wrap_stream(reader.into_stream()))
            .send()
            .await
            .map_err(|e| net_error(platform, e))?;
        match answer(platform, resp).await? {
            Probe::Missing { confirmed: n } if n > start => {
                session.confirmed = n.min(session.size);
                confirmed(session)?;
            }
            Probe::Missing { .. } => {
                // Google kept nothing of this piece; a retry asks the session where to continue.
                return Err(ConnectorError::temporary(format!(
                    "{platform} did not keep the piece from byte {start}; the upload continues on retry"
                )));
            }
            other => return Ok(other),
        }
    }
}

#[cfg(test)]
mod tests;
