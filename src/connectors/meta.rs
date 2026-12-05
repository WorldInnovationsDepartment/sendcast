//! The shared Meta client (design decision 6) used by the Facebook Page, both Instagram and the
//! Threads connectors: the pinned API versions, the long-lived token exchange and its renewal,
//! Meta's error bodies turned into error classes, media container states and the resumable upload
//! to `rupload.facebook.com`. Setup page: `docs/connectors/meta.md`.

use serde_json::{Value, json};

use super::*;
use crate::error::Problem;

/// The Facebook and Instagram Graph API version every Meta connector calls (checked 2026-12-06).
pub const GRAPH_VERSION: &str = "v27.0";
/// The Threads API version.
pub const THREADS_VERSION: &str = "v1.0";
/// The app family of the connectors that use the Meta app's own App ID and App Secret (Facebook
/// Login): Facebook Page and Instagram through a Facebook Page. Instagram Login and Threads use the
/// separate Instagram and Threads app ids that the same Meta app shows, so they keep their own.
pub const FAMILY: &str = "meta";
/// Long-lived Instagram Login and Threads tokens last 60 days. Sendcast tells the scheduler they
/// expire this much earlier, so it renews them when they are about 50 days old.
pub const RENEW_EARLY_SECS: i64 = 10 * 86_400;
/// Part of a file read at a time while it is sent.
const READ_CHUNK: usize = 1024 * 1024;
/// Wait asked for when Meta reports a rate limit without saying how long.
const RATE_LIMIT_WAIT_SECS: u64 = 15 * 60;
/// The account setting naming the public address of Sendcast's media folder.
pub const MEDIA_ADDRESS: &str = "media_address";

/// The renewal time Sendcast records for a 60-day token: ten days before Meta's expiry.
pub fn renew_by(expires_in: Option<i64>) -> Option<i64> {
    expires_in.map(|s| if s > 2 * RENEW_EARLY_SECS { s - RENEW_EARLY_SECS } else { s })
}

/// Send a request that only reads, or that the platform refuses as a whole when it fails.
pub async fn send(platform: &str, req: reqwest::RequestBuilder) -> Result<Value, ConnectorError> {
    send_inner(platform, req, false).await
}

/// Send a request that makes something public (a post, a publish, a comment). When the answer is
/// lost or Meta reports an unexplained server error, the post may exist: the error is `Unknown`.
pub async fn send_creating(platform: &str, req: reqwest::RequestBuilder) -> Result<Value, ConnectorError> {
    send_inner(platform, req, true).await
}

async fn send_inner(
    platform: &str,
    req: reqwest::RequestBuilder,
    creating: bool,
) -> Result<Value, ConnectorError> {
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) => return Err(network(platform, e, creating)),
    };
    let status = resp.status().as_u16();
    let usage = resp
        .headers()
        .get("x-business-use-case-usage")
        .or_else(|| resp.headers().get("x-app-usage"))
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .or_else(|| usage.as_deref().and_then(regain_secs));
    let text = match resp.text().await {
        Ok(t) => t,
        Err(e) => return Err(network(platform, e, creating)),
    };
    if !(200..300).contains(&status) {
        let mut e = classify(platform, status, &text, retry_after);
        if creating && e.class == ErrorClass::Temporary && !is_rate_limit(&text) {
            e.class = ErrorClass::Unknown;
            e.hint = Some(format!(
                "{platform} may have published it anyway. Check the account before publishing again."
            ));
        }
        return Err(e);
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|_| ConnectorError::unknown(format!("{platform} sent an answer that is not JSON")))
}

/// A request that got no answer. Addresses are dropped from the message: some carry tokens.
fn network(platform: &str, e: reqwest::Error, creating: bool) -> ConnectorError {
    let refused_before_sending = e.is_connect() || e.is_builder();
    let e = e.without_url();
    let mut err = ConnectorError::from_reqwest(platform, &e);
    if creating && !refused_before_sending {
        err.class = ErrorClass::Unknown;
        err.hint = Some(format!(
            "The answer was lost; {platform} may have published it. Check the account before publishing again."
        ));
    }
    err
}

/// Minutes until access is regained, from Meta's usage headers, in seconds.
fn regain_secs(header: &str) -> Option<u64> {
    let v: Value = serde_json::from_str(header).ok()?;
    let mut best: Option<u64> = None;
    let mut visit = |o: &Value| {
        if let Some(m) = o.get("estimated_time_to_regain_access").and_then(Value::as_u64)
            && m > 0
        {
            best = Some(best.unwrap_or(0).max(m * 60));
        }
    };
    match &v {
        Value::Object(map) => {
            visit(&v);
            for entries in map.values() {
                for e in entries.as_array().into_iter().flatten() {
                    visit(e);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(&mut visit),
        _ => {}
    }
    best
}

fn error_codes(body: &str) -> (i64, i64) {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let e = &v["error"];
    (e["code"].as_i64().unwrap_or(0), e["error_subcode"].as_i64().unwrap_or(0))
}

fn is_rate_limit(body: &str) -> bool {
    let (code, sub) = error_codes(body);
    matches!(code, 4 | 17 | 32 | 613 | 80001..=80014) || matches!(sub, 2207042 | 2207051)
}

/// Turn Meta's answer into a classified error carrying Meta's own message.
///
/// 1. Code 190 (invalid or expired token) and 102 (session) are `Credentials`.
/// 2. Codes 4, 17, 32, 613 and 80001 to 80014 are rate limits: `Temporary` with a wait.
/// 3. Code 10 and 200 to 299 are missing permissions: `Invalid`, with a hint to reconnect.
/// 4. Codes 1 and 2, or `is_transient`, are `Temporary`.
/// 5. Everything else follows the HTTP status.
pub fn classify(platform: &str, status: u16, body: &str, retry_after: Option<u64>) -> ConnectorError {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let e = &v["error"];
    if !e.is_object() {
        return ConnectorError::from_status(platform, status, body, retry_after);
    }
    let (code, sub) = error_codes(body);
    let mut message = e["message"].as_str().unwrap_or("no reason given").to_string();
    for k in ["error_user_title", "error_user_msg"] {
        if let Some(extra) = e[k].as_str().filter(|s| !s.is_empty() && !message.contains(*s)) {
            message = format!("{message}: {extra}");
        }
    }
    let mut ids = format!("code {code}");
    if sub != 0 {
        ids.push_str(&format!(", subcode {sub}"));
    }
    let text = format!("{platform} answered {status}: {message} ({ids})");
    let transient = e["is_transient"].as_bool().unwrap_or(false);
    if code == 190 || code == 102 {
        ConnectorError::credentials(text)
            .hint("Meta no longer accepts this account's access. Reconnect it in Sendcast.")
    } else if is_rate_limit(body) {
        let mut x = ConnectorError::temporary(text);
        x.retry_after = Some(retry_after.unwrap_or(RATE_LIMIT_WAIT_SECS));
        x
    } else if code == 10 || (200..300).contains(&code) {
        ConnectorError::invalid(text).hint(
            "The Meta app lacks a permission this needs, or it was declined at login. Reconnect the account and allow every permission Sendcast asks for.",
        )
    } else if code == 368 && sub == 1390008 {
        // "Temporarily blocked for policies violations": Meta says to wait and retry.
        let mut x = ConnectorError::temporary(text);
        x.retry_after = Some(retry_after.unwrap_or(3600));
        x
    } else if code == 1 || code == 2 || transient {
        let mut x = ConnectorError::temporary(text);
        x.retry_after = retry_after;
        x
    } else {
        let mut x = ConnectorError::from_status(platform, status, "", retry_after);
        x.message = text;
        x
    }
}

/// Turn a refused renewal into a `Credentials` error carrying Meta's reason.
pub fn renewal_refused(mut e: ConnectorError) -> ConnectorError {
    if e.class == ErrorClass::Invalid {
        e.class = ErrorClass::Credentials;
    }
    if e.class == ErrorClass::Credentials {
        e.message = format!("renewing access was refused: {}", e.message);
    }
    e
}

/// Renew a long-lived Instagram Login (`ig_refresh_token`) or Threads (`th_refresh_token`) token.
/// Meta returns a new 60-day token; the scheduler is told to renew it again ten days early.
pub async fn refresh_long_lived(
    platform: &str,
    http: &reqwest::Client,
    url: &str,
    grant_type: &str,
    secret: &Value,
) -> Result<Option<Renewed>, ConnectorError> {
    let Some(token) = secret["access_token"].as_str() else { return Ok(None) };
    let r = send(platform, http.get(url).query(&[("grant_type", grant_type), ("access_token", token)]))
        .await
        .map_err(renewal_refused)?;
    let access = r["access_token"].as_str().filter(|t| !t.is_empty()).ok_or_else(|| {
        ConnectorError::credentials(format!("{platform} renewed nothing: no access token came back"))
    })?;
    let mut secret = secret.clone();
    secret["access_token"] = json!(access);
    Ok(Some(Renewed { secret, expires_in: renew_by(r["expires_in"].as_i64()), has_refresh: true }))
}

/// Where a media container, a Threads container or a Facebook video stands.
#[derive(Debug, Clone, PartialEq)]
pub enum Container {
    /// Processed and ready to publish.
    Ready,
    /// Still processing: ask again later.
    Working,
    /// Already published.
    Published,
    /// Processing failed or the container expired, with Meta's reason.
    Failed(String),
}

/// Read a status answer: Instagram (`status_code`, `status`), Threads (`status`,
/// `error_message`) or a Facebook video (`status.video_status` and its phases).
pub fn container_state(v: &Value) -> Container {
    if let Some(st) = v.get("status").filter(|s| s.is_object()) {
        let phase_error = ["uploading_phase", "processing_phase", "publishing_phase"].iter().find_map(|p| {
            let ph = &st[*p];
            (ph["status"].as_str() == Some("error")).then(|| {
                ph["error"]["message"]
                    .as_str()
                    .or(ph["errors"][0]["message"].as_str())
                    .unwrap_or("no reason given")
                    .to_string()
            })
        });
        if let Some(why) = phase_error {
            return Container::Failed(why);
        }
        return match st["video_status"].as_str() {
            Some("error" | "upload_failed" | "expired") => Container::Failed(format!(
                "the video's status is {}",
                st["video_status"].as_str().unwrap_or_default()
            )),
            _ if st["publishing_phase"]["status"].as_str() == Some("complete")
                || st["publishing_phase"]["status"].as_str() == Some("completed")
                || st["publishing_phase"]["publish_status"].as_str() == Some("published") =>
            {
                Container::Published
            }
            Some("ready") if st.get("publishing_phase").is_none() => Container::Ready,
            _ => Container::Working,
        };
    }
    let code = v["status_code"].as_str().or(v["status"].as_str()).unwrap_or("IN_PROGRESS");
    match code {
        "FINISHED" => Container::Ready,
        "PUBLISHED" => Container::Published,
        "ERROR" | "EXPIRED" => {
            let why = v["error_message"].as_str().or(v["status"].as_str().filter(|s| *s != code)).unwrap_or(
                if code == "EXPIRED" {
                    "the container expired before it was published"
                } else {
                    "no reason given"
                },
            );
            Container::Failed(why.to_string())
        }
        _ => Container::Working,
    }
}

/// Send a whole file to a resumable upload address (`rupload.facebook.com`) in one streamed
/// request, with the `offset` and `file_size` headers Meta asks for.
pub async fn rupload(
    platform: &str,
    http: &reqwest::Client,
    url: &str,
    token: &str,
    f: &MediaFile,
) -> Result<Value, ConnectorError> {
    let reader = f.reader(READ_CHUNK).await?;
    send(
        platform,
        http.post(url)
            .header("authorization", format!("OAuth {token}"))
            .header("offset", "0")
            .header("file_size", f.size.to_string())
            .header("content-type", "application/octet-stream")
            .header("content-length", f.size.to_string())
            .body(reqwest::Body::wrap_stream(reader.into_stream())),
    )
    .await
}

/// The public address Meta fetches a file from, for platforms that only take media by address
/// (Instagram Login, Threads, and images on Instagram through a Facebook Page): the account's
/// media address followed by the file's name in Sendcast's media folder.
pub fn media_url(settings: &Value, f: &MediaFile) -> Option<String> {
    let base = settings[MEDIA_ADDRESS].as_str().map(str::trim).filter(|s| !s.is_empty())?;
    let name = f.path.as_ref()?.file_name()?.to_str()?;
    Some(format!("{}/{name}", base.trim_end_matches('/')))
}

/// The account setting for the media address.
pub fn media_address_field(platform: &str) -> Field {
    Field::new(
        MEDIA_ADDRESS,
        "Public media address",
        FieldKind::Url,
        false,
        &format!(
            "An https address where Sendcast's media folder is served to the internet, such as https://files.example.com/sendcast-media. {platform} fetches images and video from there; see the guide."
        ),
    )
}

/// Check the media address when the settings are saved.
pub fn check_media_address(settings: &Value) -> Vec<Problem> {
    match settings[MEDIA_ADDRESS].as_str().map(str::trim) {
        None | Some("") => vec![],
        Some(a) if a.starts_with("https://") && reqwest::Url::parse(a).is_ok() => vec![],
        Some(_) => vec![
            Problem::new("bad_media_address", "The public media address must be an https address")
                .at(MEDIA_ADDRESS),
        ],
    }
}

/// A validation problem for each file that needs a media address when the account has none.
pub fn media_address_problems(
    platform: &str,
    guide: &str,
    settings: &Value,
    content: &TargetContent,
    needs: impl Fn(&MediaFile) -> bool,
) -> Vec<Problem> {
    let has = settings[MEDIA_ADDRESS].as_str().is_some_and(|s| !s.trim().is_empty());
    if has {
        return vec![];
    }
    let mut out = vec![];
    for (i, p) in content.parts.iter().enumerate() {
        for (j, m) in p.media.iter().enumerate() {
            if needs(m) {
                out.push(
                    Problem::new(
                        "media_address_missing",
                        format!("{platform} fetches {} from a public address, and this account has no public media address", m.name),
                    )
                    .at(format!("parts[{i}].media[{j}]"))
                    .hint(format!("Serve Sendcast's media folder over https and enter its address in the account's settings. Guide: {guide}")),
                );
            }
        }
    }
    out
}

/// Follow the cursor of a Graph list (`paging.cursors.after`) while a next page exists.
pub async fn all_pages(
    platform: &str,
    http: &reqwest::Client,
    url: &str,
    token: &str,
    fields: &str,
) -> Result<Vec<Value>, ConnectorError> {
    let mut out = vec![];
    let mut after: Option<String> = None;
    for _ in 0..20 {
        let mut q = vec![("fields", fields.to_string()), ("limit", "100".to_string())];
        if let Some(a) = &after {
            q.push(("after", a.clone()));
        }
        let page = send(platform, http.get(url).bearer_auth(token).query(&q)).await?;
        out.extend(page["data"].as_array().cloned().unwrap_or_default());
        match (page["paging"]["next"].as_str(), page["paging"]["cursors"]["after"].as_str()) {
            (Some(_), Some(a)) => after = Some(a.to_string()),
            _ => break,
        }
    }
    Ok(out)
}

/// Exchange a Facebook Login code for a user token, then for a long-lived (about 60 days) one.
pub async fn facebook_user_token(
    platform: &str,
    http: &reqwest::Client,
    graph: &str,
    app: &AppKeys,
    redirect_uri: &str,
    code: &str,
) -> Result<String, ConnectorError> {
    let url = format!("{graph}/{GRAPH_VERSION}/oauth/access_token");
    let short = send(
        platform,
        http.get(&url).query(&[
            ("client_id", app.client_id.as_str()),
            ("client_secret", app.client_secret.as_str()),
            ("redirect_uri", redirect_uri),
            ("code", code),
        ]),
    )
    .await?;
    let short = short["access_token"]
        .as_str()
        .ok_or_else(|| ConnectorError::unknown(format!("{platform}'s answer had no access token")))?;
    let long = send(
        platform,
        http.get(&url).query(&[
            ("grant_type", "fb_exchange_token"),
            ("client_id", app.client_id.as_str()),
            ("client_secret", app.client_secret.as_str()),
            ("fb_exchange_token", short),
        ]),
    )
    .await?;
    long["access_token"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| ConnectorError::unknown(format!("{platform}'s answer had no long-lived access token")))
}

/// The Facebook Login dialog address. Facebook's manual login flow documents no PKCE, so the
/// challenge is not sent; the state still protects the redirect.
pub fn facebook_dialog(
    www: &str,
    app: &AppKeys,
    redirect_uri: &str,
    state: &str,
    scopes: &str,
) -> Result<String, ConnectorError> {
    reqwest::Url::parse_with_params(
        &format!("{www}/{GRAPH_VERSION}/dialog/oauth"),
        &[
            ("client_id", app.client_id.as_str()),
            ("redirect_uri", redirect_uri),
            ("state", state),
            ("response_type", "code"),
            ("scope", scopes),
        ],
    )
    .map(|u| u.to_string())
    .map_err(|e| ConnectorError::unknown(e.to_string()))
}

/// What to do about an error Facebook Login put in the redirect address.
pub fn login_hint(error: &str, description: &str) -> Option<String> {
    let d = description.to_lowercase();
    if error == "access_denied" || d.contains("permissions") {
        Some(
            "Allow every permission Sendcast asks for, and choose the Pages to share, then connect again."
                .into(),
        )
    } else if d.contains("domain") || d.contains("url blocked") {
        Some("Add Sendcast's redirect address to the Meta app's Valid OAuth Redirect URIs (see docs/connectors/meta.md), then connect again.".into())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Reply, Standin};

    fn body(code: i64, sub: Option<i64>, msg: &str) -> String {
        let mut e = json!({"message": msg, "type": "OAuthException", "code": code, "fbtrace_id": "A1"});
        if let Some(s) = sub {
            e["error_subcode"] = json!(s);
        }
        json!({"error": e}).to_string()
    }

    #[test]
    fn expired_or_invalid_tokens_are_credentials_errors() {
        let e = classify(
            "Facebook",
            400,
            &body(190, Some(463), "Error validating access token: Session has expired"),
            None,
        );
        assert_eq!(e.class, ErrorClass::Credentials);
        assert!(
            e.message.contains("Session has expired") && e.message.contains("code 190, subcode 463"),
            "{}",
            e.message
        );
        assert_eq!(
            classify("Facebook", 400, &body(102, None, "Session key invalid"), None).class,
            ErrorClass::Credentials
        );
    }

    #[test]
    fn rate_limits_are_temporary_with_a_wait() {
        let e = classify("Instagram", 400, &body(4, None, "Application request limit reached"), None);
        assert_eq!((e.class, e.retry_after), (ErrorClass::Temporary, Some(RATE_LIMIT_WAIT_SECS)));
        let e = classify("Facebook", 400, &body(32, None, "Page request limit reached"), Some(120));
        assert_eq!((e.class, e.retry_after), (ErrorClass::Temporary, Some(120)));
        let e = classify(
            "Instagram",
            400,
            &body(9, Some(2207042), "You reached the maximum number of posted content"),
            None,
        );
        assert_eq!(e.class, ErrorClass::Temporary);
        assert_eq!(
            regain_secs(r#"{"123":[{"type":"pages","call_count":100,"estimated_time_to_regain_access":7}]}"#),
            Some(420)
        );
    }

    #[test]
    fn missing_permissions_and_refused_content_are_invalid_with_meta_s_message() {
        let e = classify(
            "Facebook",
            403,
            &body(200, None, "(#200) Requires pages_manage_posts permission"),
            None,
        );
        assert_eq!(e.class, ErrorClass::Invalid);
        assert!(e.hint.unwrap().contains("Reconnect"));
        let raw = json!({"error": {"message": "Invalid parameter", "code": 100, "error_subcode": 2207026,
            "error_user_title": "Unsupported format", "error_user_msg": "The video format is not supported."}})
        .to_string();
        let e = classify("Instagram", 400, &raw, None);
        assert_eq!(e.class, ErrorClass::Invalid);
        assert!(e.message.contains("The video format is not supported."), "{}", e.message);
    }

    #[test]
    fn transient_and_server_errors_are_temporary_and_other_bodies_follow_the_status() {
        let raw = json!({"error": {"message": "An unexpected error has occurred", "code": 2, "is_transient": true}}).to_string();
        assert_eq!(classify("Threads", 500, &raw, None).class, ErrorClass::Temporary);
        assert_eq!(classify("Threads", 502, "<html>bad gateway</html>", None).class, ErrorClass::Temporary);
        assert_eq!(classify("Threads", 401, "", None).class, ErrorClass::Credentials);
    }

    #[tokio::test]
    async fn a_lost_or_unexplained_answer_while_publishing_is_unknown() {
        let s = Standin::start().await;
        s.on("POST", "/publish", |_| {
            Reply::json(500, json!({"error": {"message": "An unknown error occurred", "code": 1}}))
        });
        s.on("POST", "/limited", |_| Reply::json(400, json!({"error": {"message": "limit", "code": 4}})));
        let http = http_client();
        let e = send_creating("Instagram", http.post(format!("{}/publish", s.base))).await.unwrap_err();
        assert_eq!(e.class, ErrorClass::Unknown);
        // A rate limit is a refusal: nothing was published.
        let e = send_creating("Instagram", http.post(format!("{}/limited", s.base))).await.unwrap_err();
        assert_eq!(e.class, ErrorClass::Temporary);
        // A read with the same answer may simply be retried.
        let e = send("Instagram", http.post(format!("{}/publish", s.base))).await.unwrap_err();
        assert_eq!(e.class, ErrorClass::Temporary);
    }

    #[tokio::test]
    async fn renewal_returns_the_new_token_and_asks_to_renew_ten_days_early() {
        let s = Standin::start().await;
        s.on("GET", "/refresh_access_token", |r| {
            assert_eq!(r.query["grant_type"], "th_refresh_token");
            assert_eq!(r.query["access_token"], "old");
            Reply::ok(json!({"access_token": "new", "token_type": "bearer", "expires_in": 5_184_000}))
        });
        let url = format!("{}/refresh_access_token", s.base);
        let r = refresh_long_lived(
            "Threads",
            &http_client(),
            &url,
            "th_refresh_token",
            &json!({"access_token": "old", "user_id": "7"}),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(r.secret, json!({"access_token": "new", "user_id": "7"}));
        assert_eq!(r.expires_in, Some(5_184_000 - RENEW_EARLY_SECS));
        assert!(r.has_refresh);
        // No token stored: nothing to renew.
        assert!(
            refresh_long_lived("Threads", &http_client(), &url, "th_refresh_token", &json!({}))
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_refused_renewal_is_a_credentials_error_with_meta_s_reason() {
        let s = Standin::start().await;
        s.on("GET", "/refresh_access_token", |_| {
            Reply::json(400, json!({"error": {"message": "Session has expired on Friday", "type": "OAuthException", "code": 190}}))
        });
        let url = format!("{}/refresh_access_token", s.base);
        let e = refresh_long_lived(
            "Threads",
            &http_client(),
            &url,
            "th_refresh_token",
            &json!({"access_token": "old"}),
        )
        .await
        .unwrap_err();
        assert_eq!(e.class, ErrorClass::Credentials);
        assert!(e.message.contains("Session has expired on Friday"), "{}", e.message);
        assert!(!e.message.contains("old"), "the token never appears in a message");
        // A refusal with another code is still a credentials error.
        s.on("GET", "/refresh_access_token", |_| {
            Reply::json(400, json!({"error": {"message": "token too new", "code": 100}}))
        });
        let e = refresh_long_lived(
            "Threads",
            &http_client(),
            &url,
            "th_refresh_token",
            &json!({"access_token": "old"}),
        )
        .await
        .unwrap_err();
        assert_eq!(e.class, ErrorClass::Credentials);
    }

    #[test]
    fn container_states() {
        assert_eq!(container_state(&json!({"status_code": "FINISHED"})), Container::Ready);
        assert_eq!(
            container_state(&json!({"status_code": "IN_PROGRESS", "status": "In Progress"})),
            Container::Working
        );
        assert_eq!(
            container_state(
                &json!({"status_code": "ERROR", "status": "Error: Media upload has failed with error code 2207026"})
            ),
            Container::Failed("Error: Media upload has failed with error code 2207026".into())
        );
        assert_eq!(
            container_state(&json!({"status": "ERROR", "error_message": "FAILED_PROCESSING_VIDEO"})),
            Container::Failed("FAILED_PROCESSING_VIDEO".into())
        );
        assert_eq!(container_state(&json!({"status": "FINISHED"})), Container::Ready);
        assert!(matches!(container_state(&json!({"status": "EXPIRED"})), Container::Failed(_)));
        assert_eq!(
            container_state(
                &json!({"status": {"video_status": "processing", "processing_phase": {"status": "in_progress"}, "publishing_phase": {"status": "not_started"}}})
            ),
            Container::Working
        );
        assert_eq!(
            container_state(
                &json!({"status": {"video_status": "ready", "publishing_phase": {"status": "complete", "publish_status": "published"}}})
            ),
            Container::Published
        );
        assert_eq!(
            container_state(
                &json!({"status": {"video_status": "error", "processing_phase": {"status": "error", "error": {"message": "Video too short"}}}})
            ),
            Container::Failed("Video too short".into())
        );
    }

    #[test]
    fn renewal_time_is_ten_days_before_expiry() {
        assert_eq!(renew_by(Some(5_184_000)), Some(5_184_000 - 864_000));
        assert_eq!(renew_by(Some(3600)), Some(3600));
        assert_eq!(renew_by(None), None);
    }

    #[test]
    fn media_address_builds_the_file_s_public_address() {
        let f = MediaFile {
            id: "med_1".into(),
            name: "a.jpg".into(),
            kind: crate::media::MediaKind::Image,
            mime: "image/jpeg".into(),
            size: 1,
            width: None,
            height: None,
            duration_ms: None,
            alt: None,
            path: Some("/data/media/ab12".into()),
        };
        let s = json!({"media_address": "https://files.example.com/media/"});
        assert_eq!(media_url(&s, &f).as_deref(), Some("https://files.example.com/media/ab12"));
        assert_eq!(media_url(&json!({}), &f), None);
        assert!(check_media_address(&json!({"media_address": "http://x"}))[0].code == "bad_media_address");
        assert!(check_media_address(&json!({"media_address": "https://files.example.com"})).is_empty());
    }
}
