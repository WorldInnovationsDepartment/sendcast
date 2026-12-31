//! Pinterest: a browser login with the person's own app, boards read from the account, image and
//! carousel pins sent as base64 inside the pin request (encoded while the file is read), and video
//! pins registered, uploaded to Pinterest's storage, processed, then pinned. Guide:
//! `docs/connectors/pinterest.md`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::errors::send_json;
use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

const NAME: &str = "Pinterest";
pub const WWW: &str = "https://www.pinterest.com";
pub const API: &str = "https://api.pinterest.com";
const SCOPES: &str = "boards:read,boards:write,pins:read,pins:write,user_accounts:read";
const GUIDE: &str = "docs/connectors/pinterest.md";
const MB: u64 = 1024 * 1024;
/// A multiple of 3, so every chunk but the last encodes to base64 without padding.
const B64_CHUNK: usize = 3 * 256 * 1024;
const READ_CHUNK: usize = 1024 * 1024;

/// Options of a Pinterest target. The text becomes the pin's description.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PinterestOptions {
    /// The board to pin to, one of the account's boards.
    #[schemars(extend("x-choices" = "boards"))]
    pub board: String,
    /// The pin's title, up to 100 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Where the pin leads when opened, such as your article.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// Saved after each step. A registered or uploaded video is invisible until a pin refers to it.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    media_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    upload_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    upload_parameters: Option<Value>,
    #[serde(default)]
    uploaded: bool,
    /// Set just before the pin is created: if the answer is lost, a restart must not pin again.
    #[serde(default)]
    pinning: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pin: Option<String>,
}

pub struct Pinterest {
    www: String,
    api: String,
}

impl Default for Pinterest {
    fn default() -> Self {
        Pinterest::new(WWW, API)
    }
}

impl Pinterest {
    /// A connector talking to stand-ins instead of Pinterest (tests).
    pub fn new(www: &str, api: &str) -> Pinterest {
        Pinterest { www: www.trim_end_matches('/').into(), api: api.trim_end_matches('/').into() }
    }

    async fn token(
        &self,
        http: &reqwest::Client,
        app: &AppKeys,
        form: &[(&str, &str)],
    ) -> Result<Value, ConnectorError> {
        send_json(
            NAME,
            http.post(format!("{}/v5/oauth/token", self.api))
                .basic_auth(&app.client_id, Some(&app.client_secret))
                .form(form),
        )
        .await
        .map_err(explain)
    }

    async fn account(&self, http: &reqwest::Client, access: &str) -> Result<Value, ConnectorError> {
        send_json(NAME, http.get(format!("{}/v5/user_account", self.api)).bearer_auth(access))
            .await
            .map_err(explain)
    }

    /// Register the video, then send it with the storage parameters Pinterest gives.
    async fn upload_video(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
        f: &MediaFile,
    ) -> Result<(), ConnectorError> {
        if progress.media_id.is_none() {
            let reg = send_json(
                NAME,
                cx.http
                    .post(format!("{}/v5/media", self.api))
                    .header("authorization", cx.bearer()?)
                    .json(&json!({"media_type": "video"})),
            )
            .await
            .map_err(explain)?;
            progress.media_id =
                Some(reg["media_id"].as_str().ok_or_else(|| missing("media id"))?.to_string());
            progress.upload_url =
                Some(reg["upload_url"].as_str().ok_or_else(|| missing("upload address"))?.to_string());
            progress.upload_parameters = Some(reg["upload_parameters"].clone());
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        if !progress.uploaded {
            let mut form = reqwest::multipart::Form::new();
            for (k, v) in progress.upload_parameters.as_ref().and_then(Value::as_object).into_iter().flatten()
            {
                let v = v.as_str().map(String::from).unwrap_or_else(|| v.to_string());
                form = form.text(k.clone(), v);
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
            let url = progress.upload_url.clone().unwrap_or_default();
            send_json(NAME, cx.http.post(url).multipart(form)).await?;
            progress.uploaded = true;
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        }
        Ok(())
    }

    /// Create the pin. Images (and a video's cover) are encoded into the request while read.
    async fn create_pin(
        &self,
        cx: &mut PublishCx,
        progress: &mut Progress,
    ) -> Result<Outcome, ConnectorError> {
        let o: PinterestOptions = serde_json::from_value(cx.content.options.clone()).unwrap_or_default();
        let part = cx.content.parts.first().cloned().unwrap_or(Part { text: String::new(), media: vec![] });
        let images: Vec<MediaFile> =
            part.media.iter().filter(|m| m.kind == MediaKind::Image).cloned().collect();
        let mut files: Vec<MediaFile> = vec![];
        let mut place = |f: &MediaFile| {
            files.push(f.clone());
            format!("{PLACEHOLDER}{}{PLACEHOLDER}", files.len() - 1)
        };
        let media_source = if let Some(id) = &progress.media_id {
            let mut src = json!({"source_type": "video_id", "media_id": id});
            match images.first() {
                Some(cover) => {
                    src["cover_image_content_type"] = json!(cover.mime);
                    src["cover_image_data"] = json!(place(cover));
                }
                None => src["cover_image_key_frame_time"] = json!(0),
            }
            src
        } else if images.len() == 1 {
            json!({"source_type": "image_base64", "content_type": images[0].mime, "data": place(&images[0])})
        } else {
            let items: Vec<Value> = images
                .iter()
                .map(|m| {
                    let mut item = json!({"content_type": m.mime, "data": place(m)});
                    if let Some(t) = o.title.as_ref().filter(|t| !t.trim().is_empty()) {
                        item["title"] = json!(t);
                    }
                    if let Some(l) = o.link.as_ref().filter(|l| !l.trim().is_empty()) {
                        item["link"] = json!(l);
                    }
                    item
                })
                .collect();
            json!({"source_type": "multiple_image_base64", "items": items})
        };
        let mut body = json!({"board_id": o.board, "media_source": media_source});
        if !part.text.trim().is_empty() {
            body["description"] = json!(part.text);
        }
        if let Some(t) = o.title.as_ref().filter(|t| !t.trim().is_empty()) {
            body["title"] = json!(t);
        }
        if let Some(l) = o.link.as_ref().filter(|l| !l.trim().is_empty()) {
            body["link"] = json!(l);
        }
        if let Some(alt) = part.media.iter().find_map(|m| m.alt.clone().filter(|a| !a.trim().is_empty())) {
            body["alt_text"] = json!(alt);
        }
        let (stream_body, len) = json_with_files(&body, &files).await?;
        progress.pinning = true;
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        let sent = cx
            .http
            .post(format!("{}/v5/pins", self.api))
            .header("authorization", cx.bearer()?)
            .header("content-type", "application/json")
            .header("content-length", len)
            .body(stream_body)
            .send()
            .await;
        let resp = match sent {
            Ok(r) => r,
            Err(e) => {
                return Err(ConnectorError::unknown(format!(
                    "{NAME}: no answer to the pin request: {}",
                    crate::connectors::errors::plain(&e)
                )));
            }
        };
        let status = resp.status().as_u16();
        let text = crate::connectors::errors::read_text(resp).await.unwrap_or_default();
        if !(200..300).contains(&status) {
            // Refused, so no pin exists: a retry may pin.
            progress.pinning = false;
            cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
            return Err(explain(ConnectorError::from_status(NAME, status, &text, None)));
        }
        let pin: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let id = pin["id"].as_str().ok_or_else(|| missing("pin id"))?.to_string();
        progress.pin = Some(id.clone());
        cx.save_progress(serde_json::to_value(&*progress).unwrap_or_default())?;
        Ok(Outcome::Published { url: Some(pin_url(&id)), id })
    }
}

const PLACEHOLDER: &str = "@@sendcast-file@@";

/// A JSON body whose `PLACEHOLDER<n>PLACEHOLDER` strings are replaced by the base64 of `files[n]`,
/// encoded while each file is read. Returns the body and its exact length.
async fn json_with_files(body: &Value, files: &[MediaFile]) -> Result<(reqwest::Body, u64), ConnectorError> {
    use base64::Engine;
    use futures_util::StreamExt;
    let text = body.to_string();
    let mut segments: Vec<bytes::Bytes> = vec![];
    let mut rest = text.as_str();
    for i in 0..files.len() {
        let mark = format!("{PLACEHOLDER}{i}{PLACEHOLDER}");
        let (before, after) =
            rest.split_once(&mark).ok_or_else(|| ConnectorError::unknown("building the pin request"))?;
        segments.push(bytes::Bytes::from(before.to_string()));
        rest = after;
    }
    segments.push(bytes::Bytes::from(rest.to_string()));
    let mut len: u64 = segments.iter().map(|s| s.len() as u64).sum();
    let mut stream: futures_util::stream::BoxStream<'static, std::io::Result<bytes::Bytes>> =
        futures_util::stream::once({
            let s = segments[0].clone();
            async move { Ok(s) }
        })
        .boxed();
    for (i, f) in files.iter().enumerate() {
        len += f.size.div_ceil(3) * 4;
        let encoded = f.reader(B64_CHUNK).await?.into_stream().map(|chunk| {
            chunk.map(|c| bytes::Bytes::from(base64::engine::general_purpose::STANDARD.encode(&c)))
        });
        let next = segments[i + 1].clone();
        stream = stream.chain(encoded).chain(futures_util::stream::once(async move { Ok(next) })).boxed();
    }
    Ok((reqwest::Body::wrap_stream(stream), len))
}

pub fn pin_url(id: &str) -> String {
    format!("https://www.pinterest.com/pin/{id}/")
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

/// Add what the person can do about a refusal Pinterest explains.
fn explain(mut e: ConnectorError) -> ConnectorError {
    let m = e.message.to_lowercase();
    if m.contains("trial access") || m.contains("api-sandbox") {
        e.class = ErrorClass::Invalid;
        e.hint = Some(format!(
            "Your Pinterest app has Trial access, which only creates pins in Pinterest's sandbox, visible only to you. Apply for Standard access: {}#apply-for-standard-access",
            guide_url(GUIDE)
        ));
    } else if m.contains("consumer type is not supported") {
        e.hint = Some("Pinterest has not finished approving your app; check its status at https://developers.pinterest.com/apps/ or contact Pinterest support.".into());
    } else if m.contains("board not found") || m.contains("not permitted to access") {
        e.hint = Some("Choose one of the account's own boards for this target.".into());
    }
    e
}

#[async_trait]
impl Connector for Pinterest {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "pinterest".into(),
            name: NAME.into(),
            summary: "Pins images, carousels and videos to a board on your Pinterest account".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: SCOPES.split(',').map(String::from).collect(),
                developer_portal: "https://developers.pinterest.com/apps/".into(),
                client_id_label: "App ID".into(),
                client_secret_label: "App secret key".into(),
            }),
            text: TextRules { max: 800, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image, MediaKind::Video],
                max_images: 5,
                max_videos: 1,
                // A video takes one image as its cover.
                mix: true,
                max_image_bytes: 20 * MB,
                max_video_bytes: 2 * 1024 * MB,
                max_video_secs: Some(15 * 60),
                image_types: vec!["image/jpeg".into(), "image/png".into()],
                video_types: vec!["video/mp4".into(), "video/quicktime".into()],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 30 * 60,
            options_schema: options_schema::<PinterestOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "A new Pinterest app starts with Trial access: its pins are created in Pinterest's sandbox and are visible only to you. Public pins need Standard access, which Pinterest grants after reviewing a video of the app's login and posting; see \"Apply for Standard access\" in the guide.".into(),
                "Pinterest reviews the app before it gets Trial access at all; you need a Pinterest business account to create one.".into(),
            ],
            setup_steps: vec![
                "Open https://developers.pinterest.com/apps/ with a Pinterest business account, choose Connect app, and describe the app (a self-hosted scheduler for your own account). Wait for Pinterest to approve Trial access.".into(),
                "In the app's settings add {redirect_uri} as a redirect URI.".into(),
                "Copy the App ID and the App secret key into Sendcast and connect.".into(),
                "To make pins public, apply for Standard access with a video of Sendcast logging in and creating a pin (see the guide).".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/pinterest.provider.ts (read at b4b7d80, 2026-12-06)".into(),
                "siar rust/src/providers/pinterest.rs (read at b77f938, 2026-12-06)".into(),
            ],
            hosts: vec![
                "www.pinterest.com".into(),
                "api.pinterest.com".into(),
                "pinterest-media-upload.s3-accelerate.amazonaws.com".into(),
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
            &format!("{}/oauth/", self.www),
            &[
                ("client_id", app.client_id.as_str()),
                ("redirect_uri", redirect_uri),
                ("response_type", "code"),
                ("scope", SCOPES),
                ("state", state),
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
        if let Some(granted) = token["scope"].as_str()
            && !granted.split([',', ' ']).any(|s| s == "pins:write")
        {
            return Err(ConnectorError::invalid(
                "Pinterest did not grant permission to create pins (pins:write)",
            )
            .hint("Connect again and allow every permission Sendcast asks for."));
        }
        let access = token["access_token"].as_str().ok_or_else(|| missing("access token"))?.to_string();
        let me = self.account(http, &access).await?;
        let username = me["username"].as_str().unwrap_or_default().to_string();
        let id =
            me["id"].as_str().filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(|| username.clone());
        if id.is_empty() {
            return Err(missing("account id"));
        }
        let name = me["business_name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| username.clone());
        Ok(vec![NewAccount {
            external_id: id,
            name: if name.is_empty() { "Pinterest account".into() } else { name },
            handle: (!username.is_empty()).then_some(username),
            picture: me["profile_image"].as_str().map(String::from),
            has_refresh: token["refresh_token"].is_string(),
            expires_in: token["expires_in"].as_i64(),
            secret: token,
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
        let app = app.ok_or_else(|| ConnectorError::credentials("the Pinterest app keys are missing"))?;
        let token = self
            .token(http, app, &[("grant_type", "refresh_token"), ("refresh_token", rt)])
            .await
            .map_err(|mut e| {
                if e.class == ErrorClass::Invalid {
                    e.class = ErrorClass::Credentials;
                }
                e
            })?;
        let mut renewed = token.clone();
        if !renewed["refresh_token"].is_string() {
            renewed["refresh_token"] = json!(rt);
        }
        Ok(Some(Renewed { has_refresh: true, expires_in: token["expires_in"].as_i64(), secret: renewed }))
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        self.account(http, secret["access_token"].as_str().unwrap_or_default()).await.map(|_| ())
    }

    async fn choices(
        &self,
        cx: &ValidateCx<'_>,
        source: &str,
        _options: &Value,
    ) -> Result<Vec<Choice>, ConnectorError> {
        if source != "boards" {
            return Ok(vec![]);
        }
        let token = cx
            .secret
            .and_then(|s| s["access_token"].as_str())
            .ok_or_else(|| ConnectorError::credentials("no access token is stored for this account"))?;
        let mut out = vec![];
        let mut bookmark: Option<String> = None;
        // At most 10 pages of 250 boards.
        for _ in 0..10 {
            let mut req = cx
                .http
                .get(format!("{}/v5/boards", self.api))
                .bearer_auth(token)
                .query(&[("page_size", "250")]);
            if let Some(b) = &bookmark {
                req = req.query(&[("bookmark", b.as_str())]);
            }
            let page = send_json(NAME, req).await.map_err(explain)?;
            for b in page["items"].as_array().into_iter().flatten() {
                if let Some(id) = b["id"].as_str() {
                    out.push(Choice::new(id, b["name"].as_str().unwrap_or(id)));
                }
            }
            bookmark = page["bookmark"].as_str().filter(|b| !b.is_empty()).map(String::from);
            if bookmark.is_none() {
                break;
            }
        }
        Ok(out)
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        let Some(part) = content.parts.first() else { return problems };
        let images = part.media.iter().filter(|m| m.kind == MediaKind::Image).count();
        let video = part.media.iter().any(|m| m.kind == MediaKind::Video);
        if part.media.is_empty() {
            problems.push(
                Problem::new("media_required", "A pin needs an image or a video")
                    .at("parts[0].media")
                    .hint("Attach one image, up to 5 images for a carousel, or one video."),
            );
        }
        if video && images > 1 {
            problems.push(
                Problem::new("too_many_covers", "A Pinterest video pin takes one image, as its cover")
                    .at("parts[0].media")
                    .hint("Keep the video and at most one image."),
            );
        }
        if let Some(t) = content.options["title"].as_str()
            && t.chars().count() > 100
        {
            problems.push(
                Problem::new("title_too_long", "A pin title takes up to 100 characters").at("options.title"),
            );
        }
        if let Some(l) = content.options["link"].as_str()
            && (l.len() > 2048 || !(l.starts_with("https://") || l.starts_with("http://")))
        {
            problems.push(
                Problem::new(
                    "bad_link",
                    "The pin's link must be an http or https address of up to 2048 characters",
                )
                .at("options.link"),
            );
        }
        for (j, m) in part.media.iter().enumerate() {
            if m.alt.as_ref().is_some_and(|a| a.chars().count() > 500) {
                problems.push(
                    Problem::new("alt_too_long", "Pinterest takes alternative text up to 500 characters")
                        .at(format!("parts[0].media[{j}]")),
                );
            }
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = &progress.pin {
            return Ok(Outcome::Published { url: Some(pin_url(id)), id: id.clone() });
        }
        if progress.pinning {
            return Err(ConnectorError::unknown(
                "the pin request was sent but its answer was lost; check the board before pinning again",
            ));
        }
        let video = cx
            .content
            .parts
            .first()
            .and_then(|p| p.media.iter().find(|m| m.kind == MediaKind::Video))
            .cloned();
        if let Some(v) = video {
            self.upload_video(cx, &mut progress, &v).await?;
            cx.mark_processing()?;
            return Ok(Outcome::Processing { poll_after_secs: 10 });
        }
        self.create_pin(cx, &mut progress).await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        if let Some(id) = &progress.pin {
            return Ok(Outcome::Published { url: Some(pin_url(id)), id: id.clone() });
        }
        if progress.pinning {
            return Err(ConnectorError::unknown(
                "the pin request was sent but its answer was lost; check the board before pinning again",
            ));
        }
        let Some(id) = progress.media_id.clone().filter(|_| progress.uploaded) else {
            // The upload stopped midway; continue it.
            return self.publish(cx).await;
        };
        let st = send_json(
            NAME,
            cx.http.get(format!("{}/v5/media/{id}", self.api)).header("authorization", cx.bearer()?),
        )
        .await
        .map_err(explain)?;
        match st["status"].as_str() {
            Some("succeeded") => self.create_pin(cx, &mut progress).await,
            Some("failed") => Err(ConnectorError::invalid(
                "Pinterest could not process the video; check that it is an MP4 or MOV between 4 seconds and 15 minutes",
            )),
            _ => Ok(Outcome::Processing { poll_after_secs: 10 }),
        }
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.pinning && p.pin.is_none()
    }
}

#[cfg(test)]
mod tests;
