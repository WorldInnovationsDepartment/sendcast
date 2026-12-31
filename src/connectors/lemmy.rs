//! Lemmy (task 3.3): a server address, a username or email and a password exchanged once for a
//! login token (JWT), then posts with a required title, a markdown body, an optional link and one
//! image uploaded through the server's image endpoint, to a community named in the options.
//! Lemmy 0.19 (API v3). Guide: `docs/connectors/lemmy.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Lemmy";
const GUIDE: &str = "docs/connectors/lemmy.md";
const MB: u64 = 1024 * 1024;
const READ_CHUNK: usize = 256 * 1024;
/// Lemmy's limits for a post's title and body (Lemmy's source; see the guide).
pub const TITLE_MAX: usize = 200;
pub const BODY_MAX: usize = 10_000;

/// Options of a Lemmy target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LemmyOptions {
    /// The post's title. Lemmy requires one, up to 200 characters.
    pub title: String,
    /// The community to post in: its name on your server (`technology`), or `name@server` for a
    /// community on another server (`technology@lemmy.world`). The list offers the communities you
    /// subscribe to and those of your server; any other community can be typed.
    #[schemars(extend("x-choices" = "communities", "x-choices-open" = true))]
    pub community: String,
    /// A link the post shares. With an image too, the image becomes the link's thumbnail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Mark the post as not safe for work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nsfw: Option<bool>,
}

/// Saved after each step: the uploaded image, then the post.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Address of the uploaded image on the server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image: Option<String>,
    /// Set while the post request is in flight: if the answer is lost, a restart must not post blindly.
    #[serde(default)]
    posting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    post_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

/// `https://host[:port]` from what the person entered; only http and https are accepted.
pub fn normalise_address(raw: &str) -> Result<String, ConnectorError> {
    let raw = raw.trim().trim_end_matches('/');
    if raw.is_empty() {
        return Err(ConnectorError::invalid(
            "Enter your Lemmy server's address, for example https://lemmy.world",
        ));
    }
    let with_scheme = if raw.contains("://") { raw.to_string() } else { format!("https://{raw}") };
    let url = reqwest::Url::parse(&with_scheme)
        .map_err(|_| ConnectorError::invalid(format!("\"{raw}\" is not a server address")))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(ConnectorError::invalid(format!(
            "\"{raw}\" is not an http or https address; enter your server's address, for example https://lemmy.world"
        )));
    }
    crate::connectors::check_server(&url, PlainHttp::ThisMachine)?;
    Ok(url.origin().ascii_serialization())
}

fn host_of(base: &str) -> String {
    reqwest::Url::parse(base)
        .ok()
        .and_then(|u| {
            u.host_str().map(|h| match u.port() {
                Some(p) => format!("{h}:{p}"),
                None => h.to_string(),
            })
        })
        .unwrap_or_else(|| base.to_string())
}

/// The community name as Lemmy looks it up: without a leading `!`.
fn community_name(raw: &str) -> String {
    raw.trim().trim_start_matches('!').to_string()
}

/// Send a request; every answer outside 2xx becomes a classified error carrying Lemmy's own error
/// code. `may_arrive`: a failure after the request may have reached the server is `Unknown`.
async fn send(req: reqwest::RequestBuilder, may_arrive: bool) -> Result<Value, ConnectorError> {
    let resp = req.send().await.map_err(|e| {
        let mut err = ConnectorError::from_reqwest(NAME, &e);
        if may_arrive && !e.is_connect() {
            err.class = ErrorClass::Unknown;
            err.message = format!("{}; the post may or may not have been published", err.message);
        }
        err
    })?;
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let text = crate::connectors::errors::read_text(resp).await.map_err(|e| {
        let mut err = ConnectorError::from_reqwest(NAME, &e);
        if may_arrive {
            err.class = ErrorClass::Unknown;
        }
        err
    })?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let code = body["error"].as_str().unwrap_or_default().to_string();
        let said = errors::said(Some(&code));
        return Err(classify(ConnectorError::from_status(NAME, status, &said, retry_after), &code));
    }
    if body.is_null() {
        return Err(ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")));
    }
    Ok(body)
}

/// Lemmy answers most refusals with 400 and an error code; the code decides the class.
fn classify(mut e: ConnectorError, code: &str) -> ConnectorError {
    match code {
        "incorrect_login" | "not_logged_in" | "incorrect_totp_token" | "missing_totp_token" => {
            e.class = ErrorClass::Credentials;
            e.hint = Some(match code {
                "missing_totp_token" | "incorrect_totp_token" => {
                    "The account has two-factor authentication: enter the current code from your authenticator app as well.".into()
                }
                "not_logged_in" => format!("The login token is no longer valid (logged out or password changed). Reconnect the account. Guide: {GUIDE}"),
                _ => "Check the username or email and the password you use to sign in to this server.".into(),
            });
        }
        "rate_limit_error" => e.class = ErrorClass::Temporary,
        "couldnt_find_community" => {
            e.class = ErrorClass::Invalid;
            e.hint = Some("Check the community option: its name on your server, or name@server for a community elsewhere.".into());
        }
        "email_not_verified" | "registration_application_is_pending" | "registration_denied" => {
            e.class = ErrorClass::Invalid;
            e.hint = Some(
                "The server does not let this account sign in yet; finish the sign-up on the server first."
                    .into(),
            );
        }
        _ => {}
    }
    e
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

fn id_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

#[derive(Default)]
pub struct Lemmy;

impl Lemmy {
    fn base(secret: &Value) -> Result<String, ConnectorError> {
        let base = secret["server"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ConnectorError::credentials("no server address is stored for this account"))?;
        crate::connectors::check_stored_server(NAME, base, PlainHttp::ThisMachine)?;
        Ok(base.to_string())
    }

    /// The signed-in person, from `GET /api/v3/site` (`my_user` is present only for a valid token).
    async fn me(&self, http: &reqwest::Client, base: &str, jwt: &str) -> Result<Value, ConnectorError> {
        let site = send(http.get(format!("{base}/api/v3/site")).bearer_auth(jwt), false).await?;
        let person = site["my_user"]["local_user_view"]["person"].clone();
        if !person.is_object() {
            return Err(ConnectorError::credentials(format!("{NAME} did not accept the login token"))
                .hint(format!("Reconnect the account. Guide: {GUIDE}")));
        }
        Ok(person)
    }

    /// The community's id on the account's server.
    async fn community_id(
        &self,
        http: &reqwest::Client,
        base: &str,
        jwt: &str,
        name: &str,
    ) -> Result<i64, ConnectorError> {
        let c = send(
            http.get(format!("{base}/api/v3/community")).query(&[("name", name)]).bearer_auth(jwt),
            false,
        )
        .await?;
        c["community_view"]["community"]["id"].as_i64().ok_or_else(|| missing("community id"))
    }

    /// The communities the account subscribes to, then the server's own, most active first: 50 of
    /// each at most. Remote communities are named `name@server`.
    async fn communities(
        &self,
        http: &reqwest::Client,
        base: &str,
        jwt: &str,
    ) -> Result<Vec<Choice>, ConnectorError> {
        let mut out: Vec<Choice> = vec![];
        for kind in ["Subscribed", "Local"] {
            let list = send(
                http.get(format!("{base}/api/v3/community/list"))
                    .query(&[("type_", kind), ("sort", "TopAll"), ("limit", "50")])
                    .bearer_auth(jwt),
                false,
            )
            .await?;
            for c in list["communities"].as_array().into_iter().flatten() {
                let c = &c["community"];
                let Some(name) = c["name"].as_str() else { continue };
                let value = if c["local"].as_bool().unwrap_or(true) {
                    name.to_string()
                } else {
                    match c["actor_id"].as_str().map(host_of) {
                        Some(h) if !h.is_empty() => format!("{name}@{h}"),
                        _ => name.to_string(),
                    }
                };
                if out.iter().any(|o| o.value == value) {
                    continue;
                }
                let title = c["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(name);
                out.push(Choice::new(value.clone(), format!("{title} ({value})")));
            }
        }
        Ok(out)
    }

    async fn upload(
        &self,
        cx: &PublishCx,
        base: &str,
        jwt: &str,
        f: &MediaFile,
    ) -> Result<String, ConnectorError> {
        let reader = f.reader(READ_CHUNK).await?;
        let file = reqwest::multipart::Part::stream_with_length(
            reqwest::Body::wrap_stream(reader.into_stream()),
            f.size,
        )
        .file_name(f.name.clone())
        .mime_str(&f.mime)
        .map_err(|e| ConnectorError::unknown(e.to_string()))?;
        let form = reqwest::multipart::Form::new().part("images[]", file);
        let up = send(
            cx.http
                .post(format!("{base}/pictrs/image"))
                .bearer_auth(jwt)
                // Older 0.19 releases read the token for uploads from the cookie only.
                .header("cookie", format!("jwt={jwt}"))
                .multipart(form),
            false,
        )
        .await?;
        if up["msg"].as_str() != Some("ok") {
            let said = up["msg"].as_str().unwrap_or("no reason given");
            return Err(ConnectorError::invalid(format!("{NAME} refused the image: {said}")));
        }
        if let Some(url) = up["url"].as_str().filter(|u| !u.is_empty()) {
            return Ok(url.to_string());
        }
        let file = up["files"][0]["file"].as_str().ok_or_else(|| missing("image file name"))?;
        Ok(format!("{base}/pictrs/image/{file}"))
    }
}

fn is_web_address(s: &str) -> bool {
    reqwest::Url::parse(s).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}

#[async_trait]
impl Connector for Lemmy {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "lemmy".into(),
            name: NAME.into(),
            summary: "Posts with a title, text, a link or an image to a community on a Lemmy server".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new("server", "Server address", FieldKind::Url, true, "Your Lemmy server, for example https://lemmy.world"),
                Field::new("username", "Username or email", FieldKind::Text, true, "What you sign in to the server with"),
                Field::new("password", "Password", FieldKind::Secret, true, "Used once to get a login token; Sendcast does not store it"),
                Field::new(
                    "two_factor_code",
                    "Two-factor code",
                    FieldKind::Text,
                    false,
                    "Only if the account has two-factor authentication: the current code from your authenticator app",
                ),
            ],
            oauth: None,
            text: TextRules { max: BODY_MAX, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image],
                max_images: 1,
                max_videos: 0,
                mix: false,
                max_image_bytes: 10 * MB,
                max_video_bytes: 0,
                max_video_secs: None,
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/gif".into(), "image/webp".into()],
                video_types: vec![],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<LemmyOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "Every Lemmy post needs a title and a community; Sendcast refuses a target without them. The community is chosen from those you subscribe to and your server's own, or typed by name (technology, or technology@lemmy.world).".into(),
                "Each server sets its own rules: some only let members or moderators post in a community, some limit image uploads or turn them off, and every server limits how often you may post.".into(),
            ],
            setup_steps: vec![
                "Make sure you can sign in to your account on the Lemmy server's website, and note the server's address (for example https://lemmy.world).".into(),
                "In Sendcast, enter the server's address, your username or email and your password, and the current two-factor code if the account uses one. Sendcast signs in once and keeps only the login token.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/lemmy.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar rust/src/providers/blogs.rs, the Lemmy section (read at b77f938, 2026-12-05)".into(),
                "siar rust/src/meta/platforms.json, the lemmy entry (read at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec![ENTERED_ADDRESS.into()],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let base = normalise_address(fields["server"].as_str().unwrap_or_default())?;
        let user = fields["username"].as_str().unwrap_or_default().trim().to_string();
        let password = fields["password"].as_str().unwrap_or_default();
        if user.is_empty() || password.is_empty() {
            return Err(ConnectorError::invalid("Enter your username or email and your password"));
        }
        let mut login = json!({"username_or_email": user, "password": password});
        if let Some(code) = fields["two_factor_code"].as_str().map(str::trim).filter(|c| !c.is_empty()) {
            login["totp_2fa_token"] = json!(code);
        }
        let answer = send(http.post(format!("{base}/api/v3/user/login")).json(&login), false).await?;
        let Some(jwt) = answer["jwt"].as_str().filter(|j| !j.is_empty()).map(String::from) else {
            let why = if answer["verify_email_sent"].as_bool() == Some(true) {
                "the server is waiting for you to verify your email"
            } else if answer["registration_created"].as_bool() == Some(true) {
                "the server has not approved your registration yet"
            } else {
                "the server gave no login token"
            };
            return Err(ConnectorError::invalid(format!("{NAME} did not sign you in: {why}")));
        };
        let p = self.me(http, &base, &jwt).await?;
        let name = p["name"].as_str().unwrap_or_default().to_string();
        // The person's address identifies the account only when it is on the server that answered:
        // a server may claim anybody's.
        let on_this_server =
            |s: &&str| reqwest::Url::parse(s).is_ok_and(|u| u.origin().ascii_serialization() == base);
        let external = p["actor_id"]
            .as_str()
            .filter(on_this_server)
            .map(String::from)
            .or_else(|| id_of(&p["id"]).map(|id| format!("{}:{id}", host_of(&base))))
            .ok_or_else(|| missing("person id"))?;
        Ok(vec![NewAccount {
            external_id: external,
            name: p["display_name"].as_str().filter(|s| !s.is_empty()).unwrap_or(&name).to_string(),
            handle: Some(format!("{name}@{}", host_of(&base))),
            picture: p["avatar"].as_str().map(String::from),
            secret: json!({"server": base, "access_token": jwt}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }])
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let base = Self::base(secret)?;
        self.me(http, &base, secret["access_token"].as_str().unwrap_or_default()).await.map(|_| ())
    }

    fn normalise_options(&self, options: &mut Value, _content: &TargetContent) {
        if let Some(o) = options.as_object_mut() {
            for k in ["title", "community", "link"] {
                if let Some(Value::String(s)) = o.get_mut(k) {
                    *s = s.trim().to_string();
                }
            }
            if let Some(Value::String(c)) = o.get_mut("community") {
                *c = community_name(c);
            }
            if o.get("link").and_then(Value::as_str) == Some("") {
                o.remove("link");
            }
        }
    }

    async fn choices(
        &self,
        cx: &ValidateCx<'_>,
        source: &str,
        _options: &Value,
    ) -> Result<Vec<Choice>, ConnectorError> {
        if source != "communities" {
            return Ok(vec![]);
        }
        let secret = cx
            .secret
            .ok_or_else(|| ConnectorError::credentials("no login token is stored for this account"))?;
        let base = Self::base(secret)?;
        let jwt = secret["access_token"].as_str().unwrap_or_default();
        self.communities(cx.http, &base, jwt).await
    }

    async fn validate(&self, cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        let title = content.options["title"].as_str().unwrap_or_default();
        let n = title.chars().count();
        if n > TITLE_MAX {
            problems.push(
                Problem::new(
                    "title_too_long",
                    format!("{NAME} takes titles up to {TITLE_MAX} characters; this one has {n}"),
                )
                .at("options.title"),
            );
        }
        if title.contains('\n') {
            problems.push(Problem::new("bad_option", "A Lemmy title is one line").at("options.title"));
        }
        if let Some(link) = content.options["link"].as_str()
            && !is_web_address(link)
        {
            problems.push(
                Problem::new("bad_option", format!("'{link}' is not an http or https address"))
                    .at("options.link"),
            );
        }
        // With the account's token, check the community exists. Other failures do not block saving:
        // publishing reports them.
        let community = content.options["community"].as_str().unwrap_or_default();
        if let (Some(secret), false) = (cx.secret, community.is_empty())
            && let Ok(base) = Self::base(secret)
        {
            let jwt = secret["access_token"].as_str().unwrap_or_default();
            if let Err(e) = self.community_id(cx.http, &base, jwt, community).await
                && e.message.contains("couldnt_find_community")
            {
                problems.push(
                    Problem::new(
                        "unknown_community",
                        format!("{} has no community '{community}'", host_of(&base)),
                    )
                    .at("options.community")
                    .hint("Use its name on your server, or name@server for a community on another server."),
                );
            }
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let (Some(id), Some(url)) = (&progress.post_id, &progress.url) {
            return Ok(Outcome::Published { id: id.clone(), url: Some(url.clone()) });
        }
        let base = Self::base(&cx.secret)?;
        let jwt = cx.secret["access_token"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| ConnectorError::credentials("no login token is stored for this account"))?;
        let part = cx
            .content
            .parts
            .first()
            .cloned()
            .ok_or_else(|| ConnectorError::invalid("the target has no parts"))?;
        let opts = cx.content.options.clone();
        let title = opts["title"].as_str().map(str::trim).unwrap_or_default().to_string();
        if title.is_empty() {
            return Err(ConnectorError::invalid("A Lemmy post needs a title (the title option)"));
        }
        let community = community_name(opts["community"].as_str().unwrap_or_default());
        if community.is_empty() {
            return Err(ConnectorError::invalid("A Lemmy post needs a community (the community option)"));
        }
        let image = part.media.iter().find(|m| m.kind == MediaKind::Image);
        if let (Some(f), None) = (image, &progress.image) {
            let url = self.upload(cx, &base, &jwt, f).await?;
            progress.image = Some(url);
            cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        }
        let community_id = self.community_id(&cx.http, &base, &jwt, &community).await?;
        let mut body = json!({"name": title, "community_id": community_id});
        if !part.text.trim().is_empty() {
            body["body"] = json!(part.text);
        }
        let link = opts["link"].as_str().map(str::trim).filter(|l| !l.is_empty());
        match (link, &progress.image) {
            (Some(l), Some(img)) => {
                body["url"] = json!(l);
                body["custom_thumbnail"] = json!(img);
            }
            (Some(l), None) => body["url"] = json!(l),
            (None, Some(img)) => body["url"] = json!(img),
            (None, None) => {}
        }
        if let Some(alt) = image.and_then(|f| f.alt.as_ref()).filter(|a| !a.trim().is_empty()) {
            body["alt_text"] = json!(alt);
        }
        if let Some(nsfw) = opts["nsfw"].as_bool() {
            body["nsfw"] = json!(nsfw);
        }
        progress.posting = true;
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        let answer =
            send(cx.http.post(format!("{base}/api/v3/post")).bearer_auth(&jwt).json(&body), true).await;
        let r = match answer {
            Ok(r) => r,
            Err(e) => {
                if e.class != ErrorClass::Unknown {
                    // Refused: nothing was published, a retry may post.
                    progress.posting = false;
                    cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
                }
                return Err(e);
            }
        };
        let id = id_of(&r["post_view"]["post"]["id"]).ok_or_else(|| missing("post id"))?;
        let url = format!("{base}/post/{id}");
        progress.posting = false;
        progress.post_id = Some(id.clone());
        progress.url = Some(url.clone());
        cx.save_progress(serde_json::to_value(&progress).unwrap_or_default())?;
        Ok(Outcome::Published { id, url: Some(url) })
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.posting && p.post_id.is_none()
    }
}

#[cfg(test)]
mod tests;
