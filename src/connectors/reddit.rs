//! Reddit: a browser login with the person's own Reddit app (scopes `identity submit read flair
//! mysubreddits`, permanent access with a refresh token), then one post per target to a subreddit:
//! a text post, a link post or an image post, with a required title, optional flair and the NSFW and
//! spoiler marks. The subreddit and the flair are platform values: the subreddits the account
//! belongs to (suggested; others may be typed), and the flairs of the chosen subreddit. Guide: `docs/connectors/reddit.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::errors::send_json;
use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Reddit";
pub const WWW: &str = "https://www.reddit.com";
pub const API: &str = "https://oauth.reddit.com";
const SCOPES: &str = "identity submit read flair mysubreddits";
const MB: u64 = 1024 * 1024;
const READ_CHUNK: usize = 256 * 1024;
/// Longest title Reddit takes.
pub const MAX_TITLE: usize = 300;
/// Pages of 100 subreddits read for the subreddit list.
const SUBREDDIT_PAGES: usize = 5;
/// Listing lookups for an image post whose id Reddit did not give, 10 s apart.
const LOOKUPS: u32 = 12;

/// Options of a Reddit target. The target's text is the body of a text post (markdown), and the
/// optional body of a link or image post.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RedditOptions {
    /// The subreddit, without `r/`. The subreddits the account has joined or moderates are
    /// suggested; any other subreddit may be typed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-choices" = "subreddits", "x-choices-open" = true))]
    pub subreddit: Option<String>,
    /// The post's title (required, at most 300 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The flair id, one of the chosen subreddit's flairs. Required where the subreddit says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-choices" = "flairs"))]
    pub flair: Option<String>,
    /// Makes a link post to this address instead of a text post.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Mark the post NSFW.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nsfw: Option<bool>,
    /// Mark the post as a spoiler.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spoiler: Option<bool>,
}

/// Saved after each step.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// The address Reddit gave for an uploaded image (not public until a post uses it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image_url: Option<String>,
    /// Set just before the post is submitted: if the answer is lost, a restart must not submit again.
    #[serde(default)]
    submitting: bool,
    /// Unix time the submit was sent, to find the post in the account's listing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    submitted_at: Option<i64>,
    /// Reddit accepted an image post without giving its id; the id is read from the listing.
    #[serde(default)]
    accepted: bool,
    #[serde(default)]
    lookups: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

pub struct Reddit {
    www: String,
    api: String,
}

impl Default for Reddit {
    fn default() -> Self {
        Reddit::new(WWW, API)
    }
}

/// `name` without `r/`, `/r/` or slashes.
pub fn subreddit_name(s: &str) -> String {
    let s = s.trim().trim_matches('/');
    let s = s.strip_prefix("r/").unwrap_or(s);
    s.trim_matches('/').to_string()
}

/// The User-Agent Reddit asks for: `<platform>:<app id>:<version> (by /u/<username>)`.
fn user_agent(user: Option<&str>) -> String {
    format!("server:sendcast:{} (by /u/{})", env!("CARGO_PKG_VERSION"), user.unwrap_or("sendcast"))
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

impl Reddit {
    /// A connector talking to stand-ins instead of Reddit (tests).
    pub fn new(www: &str, api: &str) -> Reddit {
        Reddit { www: www.trim_end_matches('/').into(), api: api.trim_end_matches('/').into() }
    }

    fn get(
        &self,
        http: &reqwest::Client,
        path: &str,
        token: &str,
        user: Option<&str>,
    ) -> reqwest::RequestBuilder {
        http.get(format!("{}{path}", self.api)).bearer_auth(token).header("user-agent", user_agent(user))
    }

    async fn me(&self, http: &reqwest::Client, token: &str) -> Result<Value, ConnectorError> {
        send_json(NAME, self.get(http, "/api/v1/me", token, None)).await
    }

    async fn token(
        &self,
        http: &reqwest::Client,
        app: &AppKeys,
        form: &[(&str, &str)],
    ) -> Result<Value, ConnectorError> {
        let v = send_json(
            NAME,
            http.post(format!("{}/api/v1/access_token", self.www))
                .basic_auth(&app.client_id, Some(&app.client_secret))
                .header("user-agent", user_agent(None))
                .form(form),
        )
        .await
        .map_err(|mut e| {
            if e.class == ErrorClass::Invalid {
                e.class = ErrorClass::Credentials;
            }
            e
        })?;
        // Reddit can answer 200 with an error (`invalid_grant`) instead of a token.
        if let Some(err) = v["error"].as_str() {
            return Err(ConnectorError::credentials(format!("{NAME} refused the token request: {err}")));
        }
        Ok(v)
    }

    async fn flairs(
        &self,
        http: &reqwest::Client,
        token: &str,
        sr: &str,
        user: Option<&str>,
    ) -> Result<Vec<Choice>, ConnectorError> {
        let path = format!("/r/{sr}/api/link_flair_v2");
        match send_json(NAME, self.get(http, &path, token, user)).await {
            Ok(v) => Ok(v
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|f| {
                            let id = f["id"].as_str()?;
                            Some(Choice::new(id, f["text"].as_str().unwrap_or(id)))
                        })
                        .collect()
                })
                .unwrap_or_default()),
            // A subreddit without link flair answers 403 or 404: it has no flairs to choose.
            Err(e) if e.message.contains(" answered 403") || e.message.contains(" answered 404") => {
                Ok(vec![])
            }
            Err(e) => Err(e),
        }
    }

    async fn subreddits(
        &self,
        http: &reqwest::Client,
        token: &str,
        user: Option<&str>,
    ) -> Result<Vec<Choice>, ConnectorError> {
        let mut out: Vec<Choice> = vec![];
        for kind in ["subscriber", "moderator"] {
            let mut after: Option<String> = None;
            for _ in 0..SUBREDDIT_PAGES {
                let mut path = format!("/subreddits/mine/{kind}?limit=100");
                if let Some(a) = &after {
                    path.push_str(&format!("&after={a}"));
                }
                let v = send_json(NAME, self.get(http, &path, token, user)).await?;
                for c in v["data"]["children"].as_array().cloned().unwrap_or_default() {
                    let d = &c["data"];
                    let Some(name) = d["display_name"].as_str() else { continue };
                    if !out.iter().any(|o| o.value.eq_ignore_ascii_case(name)) {
                        let title = d["title"].as_str().filter(|t| !t.trim().is_empty());
                        let label = match title {
                            Some(t) => format!("r/{name}: {t}"),
                            None => format!("r/{name}"),
                        };
                        out.push(Choice::new(name, label));
                    }
                }
                after = v["data"]["after"].as_str().map(String::from);
                if after.is_none() {
                    break;
                }
            }
        }
        Ok(out)
    }

    /// Ask Reddit for a lease, then send the image to the storage address it gives. Returns the
    /// image's address for the submit.
    async fn upload(&self, cx: &PublishCx, f: &MediaFile) -> Result<String, ConnectorError> {
        let user = cx.account.handle.as_deref();
        let lease = send_json(
            NAME,
            cx.http
                .post(format!("{}/api/media/asset.json", self.api))
                .header("authorization", cx.bearer()?)
                .header("user-agent", user_agent(user))
                .form(&[("filepath", f.name.as_str()), ("mimetype", f.mime.as_str())]),
        )
        .await?;
        let action = lease["args"]["action"].as_str().ok_or_else(|| missing("upload address"))?;
        let action = if action.starts_with("//") { format!("https:{action}") } else { action.to_string() };
        let fields = lease["args"]["fields"].as_array().cloned().unwrap_or_default();
        let mut form = reqwest::multipart::Form::new();
        let mut key = String::new();
        for fl in &fields {
            let (Some(n), Some(v)) = (fl["name"].as_str(), fl["value"].as_str()) else { continue };
            if n == "key" {
                key = v.to_string();
            }
            form = form.text(n.to_string(), v.to_string());
        }
        let reader = f.reader(READ_CHUNK).await?;
        let file = reqwest::multipart::Part::stream_with_length(
            reqwest::Body::wrap_stream(reader.into_stream()),
            f.size,
        )
        .file_name(f.name.clone())
        .mime_str(&f.mime)
        .map_err(|e| ConnectorError::unknown(e.to_string()))?;
        form = form.part("file", file);
        let resp = cx
            .http
            .post(&action)
            .multipart(form)
            .send()
            .await
            .map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
        let status = resp.status().as_u16();
        let body = crate::connectors::errors::read_text(resp).await.unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(ConnectorError::from_status(&format!("{NAME}'s image storage"), status, &body, None));
        }
        // The storage answers with a <Location>; without one the address is built from the key.
        let location = body
            .split("<Location>")
            .nth(1)
            .and_then(|r| r.split("</Location>").next())
            .map(|l| l.replace("%2F", "/"))
            .filter(|l| !l.is_empty());
        match location {
            Some(l) => Ok(l),
            None if !key.is_empty() => Ok(format!("{}/{key}", action.trim_end_matches('/'))),
            None => Err(missing("address for the uploaded image")),
        }
    }

    /// Look for the submitted post in the account's newest submissions: same subreddit, same title,
    /// created after the submit was sent (with a minute of clock slack).
    async fn find_submitted(
        &self,
        cx: &PublishCx,
        sr: &str,
        title: &str,
        since: i64,
    ) -> Result<Option<(String, String)>, ConnectorError> {
        let user = cx.account.handle.clone().unwrap_or_default();
        if user.is_empty() {
            return Ok(None);
        }
        let token = cx.secret["access_token"].as_str().unwrap_or_default();
        let path = format!("/user/{user}/submitted?limit=25&sort=new");
        let v = send_json(NAME, self.get(&cx.http, &path, token, Some(&user))).await?;
        let found = v["data"]["children"].as_array().cloned().unwrap_or_default().into_iter().find(|c| {
            let d = &c["data"];
            d["subreddit"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(sr))
                && d["title"].as_str() == Some(title)
                && d["created_utc"].as_f64().unwrap_or(0.0) as i64 >= since - 60
        });
        Ok(found.and_then(|c| {
            let d = &c["data"];
            let id = d["name"].as_str().or(d["id"].as_str())?.to_string();
            let url = d["permalink"]
                .as_str()
                .map(|p| format!("https://www.reddit.com{p}"))
                .unwrap_or_else(|| format!("https://www.reddit.com/r/{sr}"));
            Some((id, url))
        }))
    }

    async fn submit(&self, cx: &mut PublishCx, progress: &mut Progress) -> Result<Outcome, ConnectorError> {
        let options: RedditOptions = serde_json::from_value(cx.content.options.clone()).unwrap_or_default();
        let sr = subreddit_name(options.subreddit.as_deref().unwrap_or_default());
        let title = options.title.clone().unwrap_or_default();
        let text = cx.content.parts.first().map(|p| p.text.clone()).unwrap_or_default();
        let mut form: Vec<(&str, String)> = vec![
            ("api_type", "json".into()),
            ("sr", sr.clone()),
            ("title", title.trim().to_string()),
            ("resubmit", "true".into()),
            ("sendreplies", "true".into()),
        ];
        if let Some(url) = &progress.image_url {
            form.push(("kind", "image".into()));
            form.push(("url", url.clone()));
        } else if let Some(link) = options.link.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
            form.push(("kind", "link".into()));
            form.push(("url", link.to_string()));
        } else {
            form.push(("kind", "self".into()));
        }
        if !text.trim().is_empty() {
            form.push(("text", text));
        }
        if let Some(f) = options.flair.as_deref().filter(|f| !f.trim().is_empty()) {
            form.push(("flair_id", f.to_string()));
        }
        if options.nsfw == Some(true) {
            form.push(("nsfw", "true".into()));
        }
        if options.spoiler == Some(true) {
            form.push(("spoiler", "true".into()));
        }

        progress.submitting = true;
        progress.submitted_at = Some(now());
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        let sent = cx
            .http
            .post(format!("{}/api/submit", self.api))
            .header("authorization", cx.bearer()?)
            .header("user-agent", user_agent(cx.account.handle.as_deref()))
            .form(&form)
            .send()
            .await;
        let resp = match sent {
            Ok(r) => r,
            Err(e) if e.is_connect() => {
                progress.submitting = false;
                cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
                return Err(ConnectorError::from_reqwest(NAME, &e));
            }
            Err(e) => {
                return Err(ConnectorError::unknown(format!(
                    "{NAME}: {}; the post may or may not be on r/{sr}",
                    crate::connectors::errors::plain(&e)
                )));
            }
        };
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        let body = crate::connectors::errors::read_text(resp).await.unwrap_or_default();
        let refused = |progress: &mut Progress, cx: &mut PublishCx| {
            progress.submitting = false;
            progress.submitted_at = None;
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())
        };
        if !(200..300).contains(&status) {
            refused(progress, cx)?;
            return Err(ConnectorError::from_status(NAME, status, &body, retry_after));
        }
        let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        // Reddit refuses a submission with a 200 and a list of [code, message, field].
        if let Some(errors) = v["json"]["errors"].as_array().filter(|e| !e.is_empty()) {
            refused(progress, cx)?;
            let codes: Vec<&str> = errors.iter().filter_map(|e| e[0].as_str()).collect();
            let words: Vec<String> = errors
                .iter()
                .map(|e| {
                    let code = e[0].as_str().unwrap_or_default();
                    let msg = e[1].as_str().unwrap_or(code);
                    if code.is_empty() || msg == code { msg.to_string() } else { format!("{msg} ({code})") }
                })
                .collect();
            let message = format!("{NAME} refused the post to r/{sr}: {}", words.join("; "));
            if codes.iter().all(|c| *c == "RATELIMIT") {
                let wait = v["json"]["ratelimit"].as_f64().map(|s| s.ceil() as u64).unwrap_or(600);
                let mut e = ConnectorError::temporary(message);
                e.retry_after = Some(wait);
                return Err(e);
            }
            let mut e = ConnectorError::invalid(message);
            if codes.iter().any(|c| c.contains("FLAIR")) {
                e.hint = Some(format!("Choose one of r/{sr}'s flairs in the flair option."));
            }
            return Err(e);
        }
        let d = &v["json"]["data"];
        if let Some(id) = d["name"].as_str().or(d["id"].as_str()).filter(|s| !s.is_empty()) {
            let url = d["url"]
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| format!("https://www.reddit.com/r/{sr}"));
            progress.post = Some(id.to_string());
            progress.url = Some(url.clone());
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
            return Ok(Outcome::Published { id: id.to_string(), url: Some(url) });
        }
        // Image posts are created after the answer, which gives no id: find it in the listing.
        progress.accepted = true;
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        cx.mark_processing()?;
        Ok(Outcome::Processing { poll_after_secs: 10 })
    }
}

#[async_trait]
impl Connector for Reddit {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "reddit".into(),
            name: NAME.into(),
            summary: "Posts text, links and images with a title to the subreddits you choose".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: SCOPES.split(' ').map(String::from).collect(),
                developer_portal: "https://www.reddit.com/prefs/apps".into(),
                client_id_label: "Client ID (shown under the app's name)".into(),
                client_secret_label: "Secret".into(),
            }),
            text: TextRules { max: 40_000, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image],
                max_images: 1,
                max_videos: 0,
                mix: false,
                max_image_bytes: 20 * MB,
                max_video_bytes: 0,
                max_video_secs: None,
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/gif".into()],
                video_types: vec![],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 5 * 60,
            options_schema: options_schema::<RedditOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "Reddit reviews API access: since November 2025 a new app cannot use the API until Reddit approves a request under its Responsible Builder Policy. Approval is Reddit's decision, can take weeks and is not guaranteed; apps approved earlier keep working.".into(),
                "Each subreddit has its own rules: many require flair, a minimum account age or karma, or allow only some kinds of post, and moderators can remove posts. Sendcast checks required flair before publishing; other refusals fail the target with Reddit's message.".into(),
                "Sendcast suggests the subreddits your account has joined or moderates; you can type any other subreddit, and Reddit decides whether the account may post there.".into(),
                "Reddit allows about 60 requests a minute per app and limits how often a new or low-karma account may post; a post refused for posting too often waits the time Reddit names.".into(),
            ],
            setup_steps: vec![
                "Open https://www.reddit.com/prefs/apps and choose \"create another app...\".".into(),
                "Choose the type \"web app\", enter a name, and enter {redirect_uri} as the redirect uri, then create the app.".into(),
                "Request API access for the app through Reddit's developer support form, describing that it posts to your own account, and wait for the approval.".into(),
                "Copy the client ID (the string under the app's name) and the secret into Sendcast.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: "docs/connectors/reddit.md".into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/reddit.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar rust/src/providers/reddit.rs (read at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec![
                "www.reddit.com".into(),
                "oauth.reddit.com".into(),
                "reddit-uploaded-media.s3-accelerate.amazonaws.com".into(),
            ],
        }
    }

    fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        _challenge: &str,
    ) -> Result<String, ConnectorError> {
        let url = reqwest::Url::parse_with_params(
            &format!("{}/api/v1/authorize", self.www),
            &[
                ("client_id", app.client_id.as_str()),
                ("response_type", "code"),
                ("state", state),
                ("redirect_uri", redirect_uri),
                ("duration", "permanent"),
                ("scope", SCOPES),
            ],
        )
        .map_err(|e| ConnectorError::unknown(e.to_string()))?;
        Ok(url.to_string())
    }

    async fn complete_login(
        &self,
        http: &reqwest::Client,
        app: &AppKeys,
        redirect_uri: &str,
        code: &str,
        _verifier: &str,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let token = self
            .token(
                http,
                app,
                &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", redirect_uri)],
            )
            .await?;
        let granted = token["scope"].as_str().unwrap_or(SCOPES);
        if !granted.split([' ', ',']).any(|s| s == "submit") {
            return Err(ConnectorError::invalid("Reddit did not grant permission to post (submit)")
                .hint("Allow every permission Reddit asks for, then connect again."));
        }
        let access = token["access_token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| missing("access token"))?;
        let me = self.me(http, access).await?;
        let name = me["name"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| missing("user name"))?;
        let id = me["id"].as_str().map(String::from).unwrap_or_else(|| name.to_string());
        Ok(vec![NewAccount {
            external_id: id,
            name: format!("u/{name}"),
            handle: Some(name.to_string()),
            picture: me["icon_img"].as_str().map(|p| p.split('?').next().unwrap_or(p).to_string()),
            secret: json!({"access_token": access, "refresh_token": token["refresh_token"]}),
            expires_in: token["expires_in"].as_i64(),
            has_refresh: token["refresh_token"].is_string(),
            settings: json!({}),
        }])
    }

    async fn refresh(
        &self,
        http: &reqwest::Client,
        app: Option<&AppKeys>,
        secret: &Value,
    ) -> Result<Option<Renewed>, ConnectorError> {
        let Some(rt) = secret["refresh_token"].as_str() else { return Ok(None) };
        let app = app.ok_or_else(|| ConnectorError::credentials("the Reddit app keys are missing"))?;
        let token = self.token(http, app, &[("grant_type", "refresh_token"), ("refresh_token", rt)]).await?;
        let access = token["access_token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| missing("access token"))?;
        // Reddit usually keeps the refresh token; use a new one if it sends one.
        let new_rt = token["refresh_token"].as_str().unwrap_or(rt);
        Ok(Some(Renewed {
            secret: json!({"access_token": access, "refresh_token": new_rt}),
            expires_in: token["expires_in"].as_i64(),
            has_refresh: true,
        }))
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        self.me(http, secret["access_token"].as_str().unwrap_or_default()).await.map(|_| ())
    }

    async fn choices(
        &self,
        cx: &ValidateCx<'_>,
        source: &str,
        options: &Value,
    ) -> Result<Vec<Choice>, ConnectorError> {
        let token = cx
            .secret
            .and_then(|s| s["access_token"].as_str())
            .ok_or_else(|| ConnectorError::credentials("no access token is stored for this account"))?;
        let user = cx.account.handle.as_deref();
        match source {
            "subreddits" => self.subreddits(cx.http, token, user).await,
            "flairs" => {
                let sr = subreddit_name(options["subreddit"].as_str().unwrap_or_default());
                if sr.is_empty() {
                    return Ok(vec![]);
                }
                self.flairs(cx.http, token, &sr, user).await
            }
            _ => Ok(vec![]),
        }
    }

    fn normalise_options(&self, options: &mut Value, _content: &TargetContent) {
        if let Some(sr) = options.get("subreddit").and_then(Value::as_str) {
            let clean = subreddit_name(sr);
            options["subreddit"] = json!(clean);
        }
    }

    async fn validate(&self, cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let options: RedditOptions = serde_json::from_value(content.options.clone()).unwrap_or_default();
        let mut problems = vec![];
        let sr = subreddit_name(options.subreddit.as_deref().unwrap_or_default());
        if sr.is_empty() {
            problems.push(
                Problem::new("subreddit_required", "A Reddit post needs a subreddit").at("options.subreddit"),
            );
        }
        match options.title.as_deref().map(str::trim) {
            None | Some("") => problems
                .push(Problem::new("title_required", "A Reddit post needs a title").at("options.title")),
            Some(t) if t.chars().count() > MAX_TITLE => problems.push(
                Problem::new(
                    "title_too_long",
                    format!(
                        "Reddit titles take at most {MAX_TITLE} characters; this one has {}",
                        t.chars().count()
                    ),
                )
                .at("options.title"),
            ),
            _ => {}
        }
        let has_image = content.parts.iter().any(|p| p.media.iter().any(|m| m.kind == MediaKind::Image));
        if let Some(link) = options.link.as_deref().filter(|l| !l.trim().is_empty()) {
            if has_image {
                problems.push(
                    Problem::new("link_and_image", "A Reddit post is a link post or an image post, not both")
                        .at("options.link")
                        .hint("Remove the link or the image."),
                );
            }
            if !(link.starts_with("https://") || link.starts_with("http://")) {
                problems.push(
                    Problem::new("link_invalid", "The link must start with https:// or http://")
                        .at("options.link"),
                );
            }
        }
        // Required flair: asked of Reddit when the account's access is available.
        let has_flair = options.flair.as_deref().is_some_and(|f| !f.trim().is_empty());
        if !sr.is_empty()
            && !has_flair
            && let Some(token) = cx.secret.and_then(|s| s["access_token"].as_str())
        {
            let user = cx.account.handle.as_deref();
            let path = format!("/api/v1/{sr}/post_requirements");
            if let Ok(req) = send_json(NAME, self.get(cx.http, &path, token, user)).await
                && req["is_flair_required"].as_bool() == Some(true)
            {
                let flairs = self.flairs(cx.http, token, &sr, user).await.unwrap_or_default();
                let list = if flairs.is_empty() {
                    "Reddit listed none for this account".to_string()
                } else {
                    flairs.iter().map(|f| format!("{} ({})", f.value, f.label)).collect::<Vec<_>>().join(", ")
                };
                problems.push(
                    Problem::new("flair_required", format!("r/{sr} requires flair on every post"))
                        .at("options.flair")
                        .hint(format!("Choose one of its flairs: {list}.")),
                );
            }
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = &progress.post {
            return Ok(Outcome::Published { id: id.clone(), url: progress.url.clone() });
        }
        if progress.accepted {
            return self.poll(cx).await;
        }
        if progress.submitting {
            // A submit was sent and its answer lost: ask Reddit before anything else.
            let options: RedditOptions =
                serde_json::from_value(cx.content.options.clone()).unwrap_or_default();
            let sr = subreddit_name(options.subreddit.as_deref().unwrap_or_default());
            let title = options.title.unwrap_or_default().trim().to_string();
            if let Some((id, url)) =
                self.find_submitted(cx, &sr, &title, progress.submitted_at.unwrap_or(0)).await?
            {
                progress.post = Some(id.clone());
                progress.url = Some(url.clone());
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                return Ok(Outcome::Published { id, url: Some(url) });
            }
            return Err(ConnectorError::unknown(format!(
                "A post was sent to r/{sr} but its answer was lost, and it is not among the account's newest posts; check r/{sr} before publishing again"
            )));
        }
        let image = cx
            .content
            .parts
            .first()
            .and_then(|p| p.media.iter().find(|m| m.kind == MediaKind::Image).cloned());
        if let Some(f) = image
            && progress.image_url.is_none()
        {
            let url = self.upload(cx, &f).await?;
            progress.image_url = Some(url);
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        }
        self.submit(cx, &mut progress).await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = &progress.post {
            return Ok(Outcome::Published { id: id.clone(), url: progress.url.clone() });
        }
        if !progress.accepted {
            return self.publish(cx).await;
        }
        let options: RedditOptions = serde_json::from_value(cx.content.options.clone()).unwrap_or_default();
        let sr = subreddit_name(options.subreddit.as_deref().unwrap_or_default());
        let title = options.title.unwrap_or_default().trim().to_string();
        let found = self.find_submitted(cx, &sr, &title, progress.submitted_at.unwrap_or(0)).await?;
        let (id, url) = match found {
            Some(f) => f,
            None if progress.lookups + 1 < LOOKUPS => {
                progress.lookups += 1;
                cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                return Ok(Outcome::Processing { poll_after_secs: 10 });
            }
            // Reddit accepted the post; never submit again. Record it without an id.
            None => {
                let user = cx.account.handle.clone().unwrap_or_default();
                ("unconfirmed".to_string(), format!("https://www.reddit.com/user/{user}/submitted/"))
            }
        };
        progress.post = Some(id.clone());
        progress.url = Some(url.clone());
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        Ok(Outcome::Published { id, url: Some(url) })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.submitting && !p.accepted && p.post.is_none()
    }
}

#[cfg(test)]
mod tests;
