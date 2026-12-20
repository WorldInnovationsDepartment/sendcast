//! A connector for a made-up platform, used by tests, demos and the connector authoring guide.
//! It shows every part of the contract: a browser login, refresh, text limits, threads, media
//! uploads with processing, saved progress and classified errors.
//!
//! Its platform (see `testing::fake_platform`) offers:
//! `GET /oauth/authorize`, `POST /oauth/token`, `GET /me`, `POST /media` (raw body),
//! `GET /media/{id}` and `POST /posts`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::errors::send_json;
use super::*;

/// The options a fake target accepts. Its JSON Schema becomes the composer's fields.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FakeOptions {
    /// Who can see the post.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
    /// The board to post to, one of the account's boards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-choices" = "boards"))]
    pub board: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Public,
    Private,
}

/// Progress saved after each step: remote ids of uploaded media and of published parts.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    #[serde(default)]
    media: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    processing: Vec<String>,
    #[serde(default)]
    parts: Vec<PublishedPart>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PublishedPart {
    id: String,
    url: String,
}

pub struct Fake {
    base: String,
}

impl Fake {
    pub fn new(base: &str) -> Fake {
        Fake { base: base.trim_end_matches('/').to_string() }
    }
}

const NAME: &str = "Fake";

#[async_trait]
impl Connector for Fake {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "fake".into(),
            name: NAME.into(),
            summary: "A stand-in platform for tests and demos".into(),
            login: LoginKind::Oauth,
            login_fields: vec![],
            oauth: Some(OauthInfo {
                scopes: vec!["post".into(), "media".into()],
                developer_portal: format!("{}/developers", self.base),
                client_id_label: "Client ID".into(),
                client_secret_label: "Client secret".into(),
            }),
            text: TextRules { max: 200, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image, MediaKind::Video],
                max_images: 4,
                max_videos: 1,
                mix: false,
                max_image_bytes: 5 * 1024 * 1024,
                max_video_bytes: 1024 * 1024 * 1024,
                max_video_secs: Some(600),
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/webp".into()],
                video_types: vec!["video/mp4".into(), "video/quicktime".into()],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: Some(ThreadRules { max_parts: 3 }),
            processing_timeout_secs: 600,
            options_schema: options_schema::<FakeOptions>(),
            account_settings: vec![],
            before_you_start: vec!["Nothing limits this stand-in platform.".into()],
            setup_steps: vec![
                "Create an app in the fake developer portal.".into(),
                "Add {redirect_uri} as its redirect address.".into(),
                "Copy the client ID and secret into Sendcast.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: "docs/connectors/authoring.md".into(),
            verification: Verification::Unverified,
            references: vec!["none: a made-up platform for tests and demos".into()],
            hosts: vec![ENTERED_ADDRESS.into()],
        }
    }

    fn authorize_url(
        &self,
        app: &AppKeys,
        redirect_uri: &str,
        state: &str,
        challenge: &str,
    ) -> Result<String, ConnectorError> {
        let url = reqwest::Url::parse_with_params(
            &format!("{}/oauth/authorize", self.base),
            &[
                ("client_id", app.client_id.as_str()),
                ("redirect_uri", redirect_uri),
                ("state", state),
                ("code_challenge", challenge),
                ("code_challenge_method", "S256"),
                ("scope", "post media"),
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
        verifier: &str,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let token = send_json(
            NAME,
            http.post(format!("{}/oauth/token", self.base)).form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirect_uri),
                ("client_id", &app.client_id),
                ("client_secret", &app.client_secret),
                ("code_verifier", verifier),
            ]),
        )
        .await?;
        let access = token["access_token"].as_str().unwrap_or_default().to_string();
        let me = send_json(NAME, http.get(format!("{}/me", self.base)).bearer_auth(&access)).await?;
        Ok(vec![NewAccount {
            external_id: me["id"].as_str().unwrap_or_default().into(),
            name: me["name"].as_str().unwrap_or("Fake account").into(),
            handle: me["handle"].as_str().map(String::from),
            picture: me["picture"].as_str().map(String::from),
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
        let app = app.ok_or_else(|| ConnectorError::credentials("the app keys for Fake are missing"))?;
        let token = send_json(
            NAME,
            http.post(format!("{}/oauth/token", self.base)).form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", rt),
                ("client_id", &app.client_id),
                ("client_secret", &app.client_secret),
            ]),
        )
        .await
        .map_err(|mut e| {
            if e.class == ErrorClass::Invalid {
                e.class = ErrorClass::Credentials;
            }
            e
        })?;
        Ok(Some(Renewed {
            has_refresh: token["refresh_token"].is_string(),
            expires_in: token["expires_in"].as_i64(),
            secret: token,
        }))
    }

    fn analytics(&self) -> Analytics {
        Analytics { auto: Some(AutoAnalytics { paid: false, needs: vec!["analytics".into()] }), import: None }
    }

    /// Permitted unless the login recorded that the analytics permission was not granted.
    fn analytics_permitted(&self, secret: &Value) -> bool {
        secret.get("no_analytics").and_then(Value::as_bool) != Some(true)
    }

    async fn discover_posts(
        &self,
        cx: &AnalyticsCx,
        at: &Discovery,
    ) -> Result<Page<FoundPost>, ConnectorError> {
        let mut q = vec![("since", at.since.to_string())];
        if let Some(c) = &at.cursor {
            q.push(("cursor", c.clone()));
        }
        let v = send_json(
            NAME,
            cx.http
                .get(format!("{}/analytics/posts", self.base))
                .query(&q)
                .header("authorization", cx.bearer()?),
        )
        .await?;
        let items = v["posts"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|p| FoundPost {
                        external_id: p["id"].as_str().unwrap_or_default().into(),
                        url: p["url"].as_str().map(String::from),
                        kind: p["kind"].as_str().map(String::from),
                        text: p["text"].as_str().map(String::from),
                        published_at: p["published_at"].as_i64().unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Page { items, next: v["next"].as_str().map(String::from) })
    }

    async fn post_numbers(
        &self,
        cx: &AnalyticsCx,
        posts: &[TrackedRef],
    ) -> Result<Vec<PostNumbers>, ConnectorError> {
        let ids: Vec<&str> = posts.iter().map(|p| p.external_id.as_str()).collect();
        let v = send_json(
            NAME,
            cx.http
                .get(format!("{}/analytics/numbers", self.base))
                .query(&[("ids", ids.join(","))])
                .header("authorization", cx.bearer()?),
        )
        .await?;
        if v["error"] == "permission" {
            return Err(ConnectorError::analytics_permission(
                "Fake refused analytics: the permission is missing",
            ));
        }
        let Some(map) = v["numbers"].as_object() else { return Ok(vec![]) };
        Ok(map
            .iter()
            .map(|(id, n)| PostNumbers {
                external_id: id.clone(),
                numbers: serde_json::from_value(n.clone()).unwrap_or_default(),
                partial: false,
            })
            .collect())
    }

    async fn account_numbers(
        &self,
        cx: &AnalyticsCx,
        from_day: &str,
        to_day: &str,
    ) -> Result<Vec<crate::analytics::AccountDay>, ConnectorError> {
        let v = send_json(
            NAME,
            cx.http
                .get(format!("{}/analytics/account", self.base))
                .query(&[("from", from_day), ("to", to_day)])
                .header("authorization", cx.bearer()?),
        )
        .await?;
        Ok(serde_json::from_value(v["days"].clone()).unwrap_or_default())
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let token = secret["access_token"].as_str().unwrap_or_default();
        send_json(NAME, http.get(format!("{}/me", self.base)).bearer_auth(token)).await.map(|_| ())
    }

    fn warnings(&self, _account: &AccountView, content: &TargetContent) -> Vec<crate::error::Problem> {
        content
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.text.contains("http://") || p.text.contains("https://"))
            .map(|(i, _)| {
                crate::error::Problem::new(
                    "fake_link_plain",
                    "Fake shows links as plain text, not as previews",
                )
                .at(format!("parts[{i}].text"))
                .hint("This does not stop the post.")
            })
            .collect()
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
        let boards = send_json(NAME, cx.http.get(format!("{}/boards", self.base)).bearer_auth(token)).await?;
        Ok(boards
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|b| {
                        Some(Choice::new(b["id"].as_str()?, b["name"].as_str().unwrap_or_default()))
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        let auth = cx.bearer()?;

        // 1. Upload every file not uploaded yet; a retry skips the ones already there.
        let files: Vec<MediaFile> = cx.content.parts.iter().flat_map(|p| p.media.clone()).collect();
        for f in &files {
            if progress.media.contains_key(&f.id) {
                continue;
            }
            let reader = f.reader(1024 * 1024).await?;
            let body = reqwest::Body::wrap_stream(reader.into_stream());
            let resp = send_json(
                NAME,
                cx.http
                    .post(format!("{}/media", self.base))
                    .header("authorization", &auth)
                    .header("content-type", &f.mime)
                    .header("content-length", f.size)
                    .body(body),
            )
            .await?;
            let remote = resp["id"].as_str().unwrap_or_default().to_string();
            if resp["status"] == "processing" {
                progress.processing.push(remote.clone());
            }
            progress.media.insert(f.id.clone(), remote);
            cx.save_progress(serde_json::to_value(&progress).unwrap())?;
        }
        if !progress.processing.is_empty() {
            cx.mark_processing()?;
            return Ok(Outcome::Processing { poll_after_secs: 5 });
        }

        // 2. Publish each part not published yet, as a reply to the previous one.
        let visibility = cx.content.options.get("visibility").cloned().unwrap_or(json!("public"));
        for (i, part) in cx.content.parts.clone().iter().enumerate() {
            if i < progress.parts.len() {
                continue;
            }
            let media: Vec<&String> = part.media.iter().filter_map(|m| progress.media.get(&m.id)).collect();
            let reply_to = progress.parts.last().map(|p| p.id.clone());
            let resp = send_json(
                NAME,
                cx.http.post(format!("{}/posts", self.base)).header("authorization", &auth).json(&json!({
                    "text": part.text,
                    "media": media,
                    "alt": part.media.iter().map(|m| m.alt.clone()).collect::<Vec<_>>(),
                    "reply_to": reply_to,
                    "visibility": visibility,
                    "board": cx.content.options.get("board"),
                })),
            )
            .await?;
            progress.parts.push(PublishedPart {
                id: resp["id"].as_str().unwrap_or_default().into(),
                url: resp["url"].as_str().unwrap_or_default().into(),
            });
            cx.save_progress(serde_json::to_value(&progress).unwrap())?;
        }
        let first = &progress.parts[0];
        Ok(Outcome::Published { id: first.id.clone(), url: Some(first.url.clone()) })
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut progress: Progress = serde_json::from_value(cx.progress.clone()).unwrap_or_default();
        let auth = cx.bearer()?;
        let mut still = vec![];
        for id in &progress.processing {
            let st = send_json(
                NAME,
                cx.http.get(format!("{}/media/{id}", self.base)).header("authorization", &auth),
            )
            .await?;
            match st["status"].as_str() {
                Some("ready") => {}
                Some("failed") => {
                    return Err(ConnectorError::invalid(format!(
                        "Fake could not process the media: {}",
                        st["reason"].as_str().unwrap_or("no reason given")
                    )));
                }
                _ => still.push(id.clone()),
            }
        }
        progress.processing = still;
        cx.save_progress(serde_json::to_value(&progress).unwrap())?;
        if !progress.processing.is_empty() {
            return Ok(Outcome::Processing { poll_after_secs: 5 });
        }
        self.publish(cx).await
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        p.media.is_empty() && p.parts.is_empty()
    }

    fn comments(&self) -> Option<CommentRules> {
        Some(CommentRules { max: 200, counting: Counting::Chars })
    }

    async fn comment(&self, cx: &mut CommentCx) -> Result<Outcome, ConnectorError> {
        let auth = cx.bearer()?;
        let url = format!("{}/posts/{}/comments", self.base, cx.post_id);
        cx.sending()?;
        let r =
            send_json(NAME, cx.http.post(url).header("authorization", &auth).json(&json!({"text": cx.text})))
                .await?;
        Ok(Outcome::Published {
            id: r["id"].as_str().unwrap_or_default().into(),
            url: r["url"].as_str().map(String::from),
        })
    }

    fn published_partly(&self, progress: &Value) -> bool {
        let p: Progress = serde_json::from_value(progress.clone()).unwrap_or_default();
        !p.parts.is_empty()
    }
}
