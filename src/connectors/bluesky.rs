//! Bluesky: a login with a handle and an app password on any PDS (`bsky.social` by default),
//! sessions renewed with the refresh token and, when that has expired, with the stored app
//! password. Posts and hand-written threads go through `com.atproto.repo.createRecord`, images
//! through `uploadBlob`, video through Bluesky's video service. Text is counted in graphemes
//! (`count`). Guide: `docs/connectors/bluesky.md`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use unicode_segmentation::UnicodeSegmentation;

use super::*;
use crate::error::Problem;
use crate::media::MediaKind;

pub mod facets;

const NAME: &str = "Bluesky";
/// The default service address: Bluesky's entryway for accounts hosted by Bluesky.
pub const SERVICE: &str = "https://bsky.social";
/// Bluesky's video service, which processes a video and stores it on the account's PDS.
pub const VIDEO: &str = "https://video.bsky.app";
/// The public directory of `did:plc` identities.
const DIRECTORY: &str = "https://plc.directory";
const GUIDE: &str = "docs/connectors/bluesky.md";
const POST: &str = "app.bsky.feed.post";
/// `app.bsky.feed.post`: `text` has `maxGraphemes: 300` and `maxLength: 3000` (bytes).
pub const MAX_GRAPHEMES: usize = 300;
pub const MAX_BYTES: usize = 3000;
/// `app.bsky.embed.images`: `maxSize: 2000000`.
const IMAGE_MAX: u64 = 2_000_000;
/// `app.bsky.embed.video`: `maxSize: 300000000`.
const VIDEO_MAX: u64 = 300_000_000;
const READ_CHUNK: usize = 1024 * 1024;
/// How long the service token for the video upload lasts (Bluesky recommends 30 minutes).
const SERVICE_TOKEN_SECS: i64 = 30 * 60;

/// Options of a Bluesky target.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BlueskyOptions {
    /// Languages of the text as language codes, such as `en` or `pt-BR` (at most 3). Applies to
    /// every part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub langs: Vec<String>,
}

/// What is sealed for an account: the session and what renews it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Session {
    /// The address the person entered (the entryway for Bluesky-hosted accounts).
    service: String,
    /// The account's own PDS, from its DID document; requests other than login go here.
    pds: String,
    identifier: String,
    /// Kept so a session whose refresh token has expired can be renewed without asking.
    app_password: String,
    did: String,
    handle: String,
    access_token: String,
    refresh_token: String,
}

impl Session {
    fn from_secret(secret: &Value) -> Result<Session, ConnectorError> {
        let s: Session = serde_json::from_value(secret.clone()).map_err(|_| {
            ConnectorError::credentials("the stored Bluesky session is incomplete; connect the account again")
        })?;
        crate::connectors::check_stored_server(NAME, &s.service, PlainHttp::ThisMachine)?;
        if s.pds != s.service && safe_pds(&s.pds, &s.service).is_none() {
            return Err(ConnectorError::credentials(
                "the stored address of the account's Bluesky server is not safe to use; connect the account again",
            ));
        }
        Ok(s)
    }
}

/// Saved after each step: uploads, video jobs, then each published part of the thread.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Progress {
    /// Media id → the blob reference Bluesky returned.
    #[serde(default)]
    blobs: BTreeMap<String, Value>,
    /// Media id → the video service's job id, while it processes.
    #[serde(default)]
    jobs: BTreeMap<String, String>,
    /// Published parts, in order. A retry continues after the last one.
    #[serde(default)]
    parts: Vec<PostRef>,
    /// The part being posted and the record key chosen for it: if the answer is lost, a retry
    /// looks the record up under that key instead of posting again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    posting: Option<Posting>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PostRef {
    uri: String,
    cid: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Posting {
    index: usize,
    rkey: String,
}

impl Progress {
    fn load(v: &Value) -> Progress {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }
    fn value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

pub struct Bluesky {
    /// Used when the person leaves the service address empty.
    service: String,
    video: String,
    /// The directory of `did:plc` identities, asked who hosts an account.
    directory: String,
}

impl Default for Bluesky {
    fn default() -> Self {
        Bluesky::new(SERVICE, VIDEO)
    }
}

impl Bluesky {
    /// A connector whose default service and video service are these addresses (tests).
    pub fn new(service: &str, video: &str) -> Bluesky {
        Bluesky {
            service: service.trim_end_matches('/').into(),
            video: video.trim_end_matches('/').into(),
            directory: DIRECTORY.into(),
        }
    }

    #[cfg(test)]
    fn with_directory(mut self, directory: &str) -> Bluesky {
        self.directory = directory.into();
        self
    }

    /// Whether an entered server really hosts the identity it claims, from the identity's own
    /// public document. Without this, a hostile server could name somebody else's identity and
    /// take that account's place here. Bluesky's own service is trusted.
    async fn confirm_host(&self, http: &reqwest::Client, s: &Session) -> Result<(), ConnectorError> {
        if s.service == self.service {
            return Ok(());
        }
        let not_hosted = || {
            ConnectorError::invalid(format!(
                "{} is not the server that hosts {}",
                s.service,
                errors::one_line(&s.did, 100)
            ))
            .hint("Enter the address of your account's own server (PDS), or leave it as it is for accounts on bsky.social.")
        };
        let plain = |v: &str| {
            v.len() <= 253 && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        };
        let address = if let Some(id) = s.did.strip_prefix("did:plc:").filter(|v| plain(v)) {
            format!("{}/did:plc:{id}", self.directory)
        } else if let Some(host) = s.did.strip_prefix("did:web:").filter(|v| plain(v)) {
            format!("https://{host}/.well-known/did.json")
        } else {
            return Err(not_hosted());
        };
        let own = reqwest::Url::parse(&address).map_err(|_| not_hosted())?;
        if s.did.starts_with("did:web:") && !crate::connectors::is_public(&own) {
            return Err(not_hosted());
        }
        let doc = send(http.get(own), false).await.map_err(|mut e| {
            e.message = format!("looking up who hosts the account: {}", e.message);
            if e.class == ErrorClass::Credentials {
                e.class = ErrorClass::Invalid;
            }
            e
        })?;
        let origin = |a: &str| reqwest::Url::parse(a).ok().map(|u| u.origin().ascii_serialization());
        let hosted = doc["id"].as_str() == Some(s.did.as_str())
            && pds_endpoint(&doc).and_then(origin).is_some_and(|o| Some(o) == origin(&s.service));
        if hosted { Ok(()) } else { Err(not_hosted()) }
    }

    fn service_of(&self, entered: &str) -> Result<String, ConnectorError> {
        let entered = entered.trim().trim_end_matches('/');
        if entered.is_empty() {
            return Ok(self.service.clone());
        }
        let with_scheme =
            if entered.contains("://") { entered.to_string() } else { format!("https://{entered}") };
        let url = reqwest::Url::parse(&with_scheme).map_err(|_| {
            ConnectorError::invalid(format!("{entered} is not a server address"))
                .hint("Leave it empty for accounts on bsky.social, or enter your PDS, such as https://pds.example.com.")
        })?;
        if url.query().is_some() || url.fragment().is_some() {
            return Err(ConnectorError::invalid(format!("{entered} is not a server address"))
                .hint("Enter only the server's address, such as https://pds.example.com."));
        }
        crate::connectors::check_server(&url, PlainHttp::ThisMachine).map_err(|e| {
            ConnectorError::invalid(format!("The server address must start with https://: {e}"))
        })?;
        Ok(with_scheme.trim_end_matches('/').to_string())
    }

    /// `com.atproto.server.createSession` with the app password.
    async fn login(
        &self,
        http: &reqwest::Client,
        service: &str,
        identifier: &str,
        password: &str,
    ) -> Result<(Session, Value), ConnectorError> {
        let r = send(
            http.post(xrpc(service, "com.atproto.server.createSession"))
                .json(&json!({"identifier": identifier, "password": password})),
            false,
        )
        .await
        .map_err(|mut e| {
            let refused = e.class == ErrorClass::Credentials
                || e.message.contains("AuthenticationRequired")
                || e.message.contains("AuthFactorTokenRequired")
                || e.message.contains("Invalid identifier or password");
            if refused {
                e.class = ErrorClass::Credentials;
                e.message = format!("Bluesky refused the login. {}", e.message);
                e.hint = Some(app_password_hint());
            }
            e
        })?;
        let session = session_from(&r, service, identifier, password)?;
        Ok((session, r))
    }

    async fn profile(&self, http: &reqwest::Client, s: &Session) -> Option<Value> {
        send(
            http.get(xrpc(&s.pds, "app.bsky.actor.getProfile"))
                .query(&[("actor", s.did.as_str())])
                .bearer_auth(&s.access_token),
            false,
        )
        .await
        .ok()
    }

    /// Resolve every mention to a DID and build the facets. A handle that does not resolve stays
    /// plain text, as Bluesky's own clients do.
    async fn facets(
        &self,
        http: &reqwest::Client,
        s: &Session,
        text: &str,
    ) -> Result<Vec<Value>, ConnectorError> {
        let mut out = vec![];
        for span in facets::detect(text) {
            let feature = match &span.feature {
                facets::Feature::Link(uri) => json!({"$type": "app.bsky.richtext.facet#link", "uri": uri}),
                facets::Feature::Tag(tag) => json!({"$type": "app.bsky.richtext.facet#tag", "tag": tag}),
                facets::Feature::Mention(handle) => {
                    let r = send(
                        http.get(xrpc(&s.pds, "com.atproto.identity.resolveHandle"))
                            .query(&[("handle", handle.as_str())])
                            .bearer_auth(&s.access_token),
                        false,
                    )
                    .await;
                    match r {
                        Ok(r) => match r["did"].as_str() {
                            Some(did) => json!({"$type": "app.bsky.richtext.facet#mention", "did": did}),
                            None => continue,
                        },
                        Err(e) if e.class == ErrorClass::Invalid => continue,
                        Err(e) => return Err(e),
                    }
                }
            };
            out.push(json!({"index": {"byteStart": span.start, "byteEnd": span.end}, "features": [feature]}));
        }
        Ok(out)
    }

    /// Upload an image to the PDS, streamed from disk.
    async fn upload_blob(&self, cx: &PublishCx, s: &Session, f: &MediaFile) -> Result<Value, ConnectorError> {
        let reader = f.reader(READ_CHUNK).await?;
        let r = send(
            cx.http
                .post(xrpc(&s.pds, "com.atproto.repo.uploadBlob"))
                .bearer_auth(&s.access_token)
                .header("content-type", &f.mime)
                .header("content-length", f.size)
                .body(reqwest::Body::wrap_stream(reader.into_stream())),
            false,
        )
        .await?;
        r.get("blob").filter(|b| b.is_object()).cloned().ok_or_else(|| missing("a blob reference"))
    }

    /// Send a video to the video service. Returns the blob when it is already processed, or the
    /// job id to ask about.
    async fn upload_video(
        &self,
        cx: &PublishCx,
        s: &Session,
        f: &MediaFile,
    ) -> Result<Result<Value, String>, ConnectorError> {
        let host =
            reqwest::Url::parse(&s.pds).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
        let exp = (chrono::Utc::now().timestamp() + SERVICE_TOKEN_SECS).to_string();
        let auth = send(
            cx.http
                .get(xrpc(&s.pds, "com.atproto.server.getServiceAuth"))
                .query(&[
                    ("aud", format!("did:web:{host}").as_str()),
                    ("lxm", "com.atproto.repo.uploadBlob"),
                    ("exp", exp.as_str()),
                ])
                .bearer_auth(&s.access_token),
            false,
        )
        .await?;
        let token = auth["token"].as_str().ok_or_else(|| missing("a service token"))?.to_string();
        let reader = f.reader(READ_CHUNK).await?;
        let answer = send(
            cx.http
                .post(xrpc(&self.video, "app.bsky.video.uploadVideo"))
                .query(&[("did", s.did.as_str()), ("name", f.name.as_str())])
                .bearer_auth(token)
                .header("content-type", "video/mp4")
                .header("content-length", f.size)
                .body(reqwest::Body::wrap_stream(reader.into_stream())),
            false,
        )
        .await;
        let job = match answer {
            Ok(r) => r.get("jobStatus").cloned().unwrap_or(r),
            // The video service answers `already_exists` with the earlier job when the same video
            // was processed before.
            Err(e) if e.message.contains("already_exists") => {
                let body = e.message.split_once(": ").map(|(_, b)| b).unwrap_or("");
                serde_json::from_str::<Value>(body)
                    .ok()
                    .map(|v| v.get("jobStatus").cloned().unwrap_or(v))
                    .unwrap_or_default()
            }
            Err(e) => return Err(e),
        };
        job_result(&job)?.map_or_else(
            || job["jobId"].as_str().map(|id| Err(id.to_string())).ok_or_else(|| missing("a video job id")),
            |blob| Ok(Ok(blob)),
        )
    }

    /// Ask the video service about a job: the blob when done, `None` while processing.
    async fn job_status(&self, http: &reqwest::Client, job: &str) -> Result<Option<Value>, ConnectorError> {
        let answer =
            send(http.get(xrpc(&self.video, "app.bsky.video.getJobStatus")).query(&[("jobId", job)]), false)
                .await;
        let r = match answer {
            Ok(r) => r,
            Err(e) if e.message.contains("already_exists") => {
                let body = e.message.split_once(": ").map(|(_, b)| b).unwrap_or("");
                serde_json::from_str::<Value>(body).unwrap_or_default()
            }
            Err(e) => return Err(e),
        };
        job_result(r.get("jobStatus").unwrap_or(&r))
    }

    /// Uploads for one part: images to the PDS, a video to the video service. `false` when a video
    /// is still being processed.
    async fn upload_part(
        &self,
        cx: &mut PublishCx,
        s: &Session,
        p: &mut Progress,
        index: usize,
    ) -> Result<bool, ConnectorError> {
        let media = cx.content.parts[index].media.clone();
        for f in &media {
            if p.blobs.contains_key(&f.id) {
                continue;
            }
            if f.kind == MediaKind::Video {
                if let Some(job) = p.jobs.get(&f.id).cloned() {
                    match self.job_status(&cx.http, &job).await? {
                        Some(blob) => {
                            p.jobs.remove(&f.id);
                            p.blobs.insert(f.id.clone(), blob);
                            cx.save_progress(p.value())?;
                        }
                        None => return Ok(false),
                    }
                    continue;
                }
                match self.upload_video(cx, s, f).await? {
                    Ok(blob) => {
                        p.blobs.insert(f.id.clone(), blob);
                    }
                    Err(job) => {
                        p.jobs.insert(f.id.clone(), job);
                        cx.save_progress(p.value())?;
                        return Ok(false);
                    }
                }
            } else {
                let blob = self.upload_blob(cx, s, f).await?;
                p.blobs.insert(f.id.clone(), blob);
            }
            cx.save_progress(p.value())?;
        }
        Ok(true)
    }

    async fn get_record(
        &self,
        http: &reqwest::Client,
        s: &Session,
        rkey: &str,
    ) -> Result<Option<PostRef>, ConnectorError> {
        let r = send(
            http.get(xrpc(&s.pds, "com.atproto.repo.getRecord"))
                .query(&[("repo", s.did.as_str()), ("collection", POST), ("rkey", rkey)])
                .bearer_auth(&s.access_token),
            false,
        )
        .await;
        match r {
            Ok(r) => Ok(Some(PostRef {
                uri: r["uri"].as_str().unwrap_or_default().into(),
                cid: r["cid"].as_str().unwrap_or_default().into(),
            })),
            Err(e) if e.class == ErrorClass::Invalid && e.message.contains("RecordNotFound") => Ok(None),
            Err(e) if e.class == ErrorClass::Invalid && e.message.contains("Could not locate record") => {
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    fn record(&self, part: &Part, p: &Progress, facets: Vec<Value>, langs: &[String]) -> Value {
        let mut record = json!({
            "$type": POST,
            "text": part.text,
            "createdAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        });
        if !facets.is_empty() {
            record["facets"] = json!(facets);
        }
        if !langs.is_empty() {
            record["langs"] = json!(langs);
        }
        if let (Some(root), Some(parent)) = (p.parts.first(), p.parts.last()) {
            record["reply"] = json!({
                "root": {"uri": root.uri, "cid": root.cid},
                "parent": {"uri": parent.uri, "cid": parent.cid},
            });
        }
        let aspect = |f: &MediaFile| match (f.width, f.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => Some(json!({"width": w, "height": h})),
            _ => None,
        };
        if let Some(v) = part.media.iter().find(|m| m.kind == MediaKind::Video) {
            let mut embed = json!({"$type": "app.bsky.embed.video", "video": p.blobs.get(&v.id)});
            if let Some(alt) = v.alt.as_ref().filter(|a| !a.trim().is_empty()) {
                embed["alt"] = json!(alt);
            }
            if let Some(a) = aspect(v) {
                embed["aspectRatio"] = a;
            }
            record["embed"] = embed;
        } else if !part.media.is_empty() {
            let images: Vec<Value> = part
                .media
                .iter()
                .map(|m| {
                    let mut image =
                        json!({"image": p.blobs.get(&m.id), "alt": m.alt.clone().unwrap_or_default()});
                    if let Some(a) = aspect(m) {
                        image["aspectRatio"] = a;
                    }
                    image
                })
                .collect();
            record["embed"] = json!({"$type": "app.bsky.embed.images", "images": images});
        }
        record
    }

    /// Upload and post every part not posted yet, each as a reply to the previous one.
    async fn post_parts(&self, cx: &mut PublishCx, p: &mut Progress) -> Result<Outcome, ConnectorError> {
        let s = Session::from_secret(&cx.secret)?;
        let langs: Vec<String> =
            serde_json::from_value(cx.content.options["langs"].clone()).unwrap_or_default();
        let total = cx.content.parts.len();
        for i in p.parts.len()..total {
            let label = |e: ConnectorError| {
                if total > 1 {
                    ConnectorError { message: format!("part {} of {total}: {}", i + 1, e.message), ..e }
                } else {
                    e
                }
            };
            // A post whose answer was lost: look it up under the key it was sent with.
            let reuse = p.posting.clone().filter(|x| x.index == i);
            if let Some(posting) = &reuse
                && let Some(found) = self.get_record(&cx.http, &s, &posting.rkey).await?
            {
                p.parts.push(found);
                p.posting = None;
                cx.save_progress(p.value())?;
                continue;
            }
            if !self.upload_part(cx, &s, p, i).await.map_err(label)? {
                cx.mark_processing()?;
                return Ok(Outcome::Processing { poll_after_secs: 5 });
            }
            let part = cx.content.parts[i].clone();
            let facets = self.facets(&cx.http, &s, &part.text).await.map_err(label)?;
            let record = self.record(&part, p, facets, &langs);
            let rkey = reuse.map(|x| x.rkey).unwrap_or_else(tid);
            p.posting = Some(Posting { index: i, rkey: rkey.clone() });
            cx.save_progress(p.value())?;
            let answer = send(
                cx.http
                    .post(xrpc(&s.pds, "com.atproto.repo.createRecord"))
                    .bearer_auth(&s.access_token)
                    .json(&json!({"repo": s.did, "collection": POST, "rkey": rkey, "record": record})),
                true,
            )
            .await;
            let r = match answer {
                Ok(r) => r,
                // The post may be public: keep `posting` so a retry looks it up first.
                Err(e) if e.class == ErrorClass::Unknown => return Err(label(e)),
                Err(mut e) => {
                    p.posting = None;
                    let m = e.message.to_lowercase();
                    if m.contains("blob") && (m.contains("not found") || m.contains("could not find")) {
                        // Bluesky deletes uploads that no record references within minutes.
                        for f in &part.media {
                            p.blobs.remove(&f.id);
                        }
                        e.class = ErrorClass::Temporary;
                        e.hint = Some(
                            "Bluesky had already deleted the uploaded media; the retry uploads it again."
                                .into(),
                        );
                    }
                    cx.save_progress(p.value())?;
                    return Err(label(e));
                }
            };
            let uri = r["uri"].as_str().ok_or_else(|| missing("the new post's address"))?.to_string();
            let cid = r["cid"].as_str().unwrap_or_default().to_string();
            p.parts.push(PostRef { uri, cid });
            p.posting = None;
            cx.save_progress(p.value())?;
        }
        let first = p.parts.first().ok_or_else(|| ConnectorError::invalid("the target has no parts"))?;
        Ok(Outcome::Published { id: first.uri.clone(), url: Some(post_url(&s.handle, &first.uri)) })
    }
}

fn xrpc(base: &str, method: &str) -> String {
    format!("{}/xrpc/{method}", base.trim_end_matches('/'))
}

fn missing(what: &str) -> ConnectorError {
    ConnectorError::unknown(format!("{NAME}'s answer had no {what}"))
}

fn app_password_hint() -> String {
    format!(
        "Use an app password, not your account's password: create one in Bluesky under Settings → Privacy and security → App passwords, then connect with it. Setup guide: {}",
        guide_url(GUIDE)
    )
}

/// The post's address on bsky.app: the profile and the record key.
pub fn post_url(handle: &str, uri: &str) -> String {
    let rkey = uri.rsplit('/').next().unwrap_or(uri);
    format!("https://bsky.app/profile/{handle}/post/{rkey}")
}

/// The blob of a finished job, `None` while it runs, an error when it failed.
fn job_result(job: &Value) -> Result<Option<Value>, ConnectorError> {
    if let Some(blob) = job.get("blob").filter(|b| b.is_object()) {
        return Ok(Some(blob.clone()));
    }
    if job["state"].as_str() == Some("JOB_STATE_FAILED") {
        let why = job["message"].as_str().or(job["error"].as_str()).unwrap_or("no reason given");
        return Err(ConnectorError::invalid(format!("Bluesky could not process the video: {why}")));
    }
    Ok(None)
}

/// The claims of a JWT, without checking its signature (only its expiry and scope are read).
fn jwt_claims(token: &str) -> Value {
    token
        .split('.')
        .nth(1)
        .and_then(|p| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(p.trim_end_matches('=')).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Seconds until the access token expires, from its `exp` claim (an hour when it has none).
fn expires_in(access: &str) -> i64 {
    let left =
        jwt_claims(access)["exp"].as_i64().map(|exp| exp.saturating_sub(chrono::Utc::now().timestamp()));
    // The server writes this claim: keep it within a year.
    left.unwrap_or(3600).clamp(60, 365 * 86_400)
}

/// The PDS address in a DID document.
fn pds_endpoint(doc: &Value) -> Option<&str> {
    doc["service"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["id"].as_str().is_some_and(|id| id.ends_with("#atproto_pds")))
        .and_then(|s| s["serviceEndpoint"].as_str())
}

/// The PDS address a server named, when it is safe to send requests to: https on a public host, or
/// on the same host as the address the person entered.
fn safe_pds(endpoint: &str, service: &str) -> Option<String> {
    let url = reqwest::Url::parse(endpoint).ok()?;
    let entered = reqwest::Url::parse(service).ok()?;
    let plain = url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    let known = crate::connectors::is_public(&url) || url.host_str() == entered.host_str();
    let ok = plain && known && crate::connectors::check_server(&url, PlainHttp::ThisMachine).is_ok();
    ok.then(|| endpoint.trim_end_matches('/').to_string())
}

/// The account's PDS from the DID document in a session answer, or the entered address when there
/// is none that is safe to use.
fn pds_of(answer: &Value, service: &str) -> String {
    pds_endpoint(&answer["didDoc"]).and_then(|e| safe_pds(e, service)).unwrap_or_else(|| service.to_string())
}

fn session_from(
    r: &Value,
    service: &str,
    identifier: &str,
    password: &str,
) -> Result<Session, ConnectorError> {
    let get = |k: &str| r[k].as_str().filter(|v| !v.is_empty()).map(String::from).ok_or_else(|| missing(k));
    Ok(Session {
        service: service.to_string(),
        pds: pds_of(r, service),
        identifier: identifier.to_string(),
        app_password: password.to_string(),
        did: get("did")?,
        handle: get("handle")?,
        access_token: get("accessJwt")?,
        refresh_token: get("refreshJwt")?,
    })
}

/// A record key in the TID format: microseconds since 1970 and a random clock id, in sortable
/// base32. Chosen before posting so a lost answer can be checked.
fn tid() -> String {
    const ALPHABET: &[u8] = b"234567abcdefghijklmnopqrstuvwxyz";
    let micros = chrono::Utc::now().timestamp_micros().max(0) as u64 & ((1 << 53) - 1);
    let clock = rand::random::<u64>() & 1023;
    let v = (micros << 10) | clock;
    (0..13).map(|i| ALPHABET[((v >> (60 - 5 * i)) & 31) as usize] as char).collect()
}

/// Send a request to Bluesky and classify the answer by its XRPC error name. With `writes`, a
/// request whose answer was lost is `Unknown`: it may have been carried out.
async fn send(req: reqwest::RequestBuilder, writes: bool) -> Result<Value, ConnectorError> {
    let resp = match req.send().await {
        Ok(r) => r,
        Err(e) if writes && !e.is_connect() && !e.is_builder() => {
            return Err(ConnectorError::unknown(format!(
                "{NAME}: the answer was lost ({}); the post may have been published",
                crate::connectors::errors::plain(&e)
            )));
        }
        Err(e) => return Err(ConnectorError::from_reqwest(NAME, &e)),
    };
    let status = resp.status().as_u16();
    let header = |k: &str| {
        resp.headers().get(k).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<i64>().ok())
    };
    let retry_after = header("retry-after").map(|s| s.max(0) as u64).or_else(|| {
        header("ratelimit-reset").map(|reset| (reset - chrono::Utc::now().timestamp()).clamp(1, 3600) as u64)
    });
    let text = crate::connectors::errors::read_text(resp)
        .await
        .map_err(|e| ConnectorError::from_reqwest(NAME, &e))?;
    if !(200..300).contains(&status) {
        let body: Value = serde_json::from_str(&text).unwrap_or_default();
        let code = body["error"].as_str().unwrap_or("");
        let reason = body["message"].as_str().map(|m| format!("{code}: {m}"));
        let reason = errors::said(reason.as_deref().or(Some(code)));
        let mut e = ConnectorError::from_status(NAME, status, &reason, retry_after);
        match code {
            "ExpiredToken" | "InvalidToken" | "AuthenticationRequired" | "AuthMissing" => {
                e.class = ErrorClass::Credentials
            }
            "RateLimitExceeded" => e.class = ErrorClass::Temporary,
            _ => {}
        }
        if writes && matches!(status, 502 | 504) {
            e.class = ErrorClass::Unknown;
        }
        return Err(e);
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|_| ConnectorError::unknown(format!("{NAME} sent an answer that is not JSON")))
}

#[async_trait]
impl Connector for Bluesky {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "bluesky".into(),
            name: NAME.into(),
            summary: "Posts text, threads, images and video to your Bluesky account, on bsky.social or your own PDS".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new("identifier", "Handle or email", FieldKind::Text, true, "Your handle, such as alice.bsky.social, or your account's email"),
                Field::new(
                    "app_password",
                    "App password",
                    FieldKind::Secret,
                    true,
                    "Create one in Bluesky under Settings → Privacy and security → App passwords. Not your account's password.",
                ),
                Field::new(
                    "service",
                    "Server address",
                    FieldKind::Url,
                    false,
                    "Leave as it is for accounts on bsky.social; enter your PDS address if your account is hosted elsewhere",
                )
                .default(json!(SERVICE)),
            ],
            oauth: None,
            text: TextRules { max: MAX_GRAPHEMES, counting: Counting::Chars, required: false },
            media: MediaRules {
                kinds: vec![MediaKind::Image, MediaKind::Video],
                max_images: 4,
                max_videos: 1,
                mix: false,
                max_image_bytes: IMAGE_MAX,
                max_video_bytes: VIDEO_MAX,
                max_video_secs: Some(3 * 60),
                image_types: vec!["image/jpeg".into(), "image/png".into(), "image/webp".into(), "image/gif".into()],
                video_types: vec!["video/mp4".into()],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: Some(ThreadRules { max_parts: 25 }),
            processing_timeout_secs: 30 * 60,
            options_schema: options_schema::<BlueskyOptions>(),
            account_settings: vec![],
            before_you_start: vec![
                "Sendcast logs in with an app password, not your account's password. Create one in Bluesky's settings before you connect.".into(),
                "Bluesky only takes video from accounts whose email is verified, and limits how many videos an account may post each day.".into(),
            ],
            setup_steps: vec![
                "In Bluesky, open Settings → Privacy and security → App passwords and add an app password named Sendcast. Leave \"Allow access to your direct messages\" off.".into(),
                "Enter your handle (or email) and the app password in Sendcast. If your account is not hosted by Bluesky, also enter your PDS address.".into(),
            ],
            app_family: None,
            choose_accounts: false,
            guide: GUIDE.into(),
            verification: Verification::Unverified,
            references: vec![
                "Postiz libraries/nestjs-libraries/src/integrations/social/bluesky.provider.ts (read at b4b7d80, 2026-12-05)".into(),
                "siar rust/src/providers/bluesky.rs (read at b77f938, 2026-12-05)".into(),
            ],
            hosts: vec![
                "bsky.social".into(),
                "host.bsky.network".into(),
                "video.bsky.app".into(),
                "plc.directory".into(),
                ENTERED_ADDRESS.into(),
            ],
        }
    }

    async fn connect_credentials(
        &self,
        http: &reqwest::Client,
        fields: &Value,
    ) -> Result<Vec<NewAccount>, ConnectorError> {
        let text = |k: &str| fields.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        // Bluesky reads a leading "@" as part of an email address.
        let identifier = text("identifier").trim_start_matches('@').to_string();
        let password = text("app_password");
        if identifier.is_empty() || password.is_empty() {
            return Err(ConnectorError::invalid("Enter your handle and an app password"));
        }
        let service = self.service_of(&text("service"))?;
        let (session, _) = self.login(http, &service, &identifier, &password).await?;
        self.confirm_host(http, &session).await?;
        // An app password's session has the scope `com.atproto.appPass`; the account password's
        // has `com.atproto.access`. The account password is never stored.
        if jwt_claims(&session.access_token)["scope"].as_str() == Some("com.atproto.access") {
            return Err(ConnectorError::invalid("This is your account's password, not an app password")
                .hint(app_password_hint()));
        }
        let profile = self.profile(http, &session).await.unwrap_or_default();
        let name = profile["displayName"]
            .as_str()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(&session.handle)
            .to_string();
        Ok(vec![NewAccount {
            external_id: session.did.clone(),
            name,
            handle: Some(session.handle.clone()),
            picture: profile["avatar"].as_str().map(String::from),
            expires_in: Some(expires_in(&session.access_token)),
            has_refresh: true,
            secret: serde_json::to_value(&session).unwrap_or_default(),
            settings: json!({}),
        }])
    }

    async fn refresh(
        &self,
        http: &reqwest::Client,
        _app: Option<&AppKeys>,
        secret: &Value,
    ) -> Result<Option<Renewed>, ConnectorError> {
        let old = Session::from_secret(secret)?;
        let renewed = send(
            http.post(xrpc(&old.pds, "com.atproto.server.refreshSession")).bearer_auth(&old.refresh_token),
            false,
        )
        .await;
        let session = match renewed {
            Ok(r) => Session {
                access_token: r["accessJwt"]
                    .as_str()
                    .map(String::from)
                    .ok_or_else(|| missing("accessJwt"))?,
                refresh_token: r["refreshJwt"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or(old.refresh_token.clone()),
                handle: r["handle"].as_str().map(String::from).unwrap_or(old.handle.clone()),
                pds: pds_endpoint(&r["didDoc"])
                    .and_then(|e| safe_pds(e, &old.service))
                    .unwrap_or(old.pds.clone()),
                ..old
            },
            // The refresh token expired or was revoked: log in again with the app password.
            Err(e) if matches!(e.class, ErrorClass::Credentials | ErrorClass::Invalid) => {
                let s = self.login(http, &old.service, &old.identifier, &old.app_password).await?.0;
                if s.did != old.did {
                    return Err(ConnectorError::credentials(
                        "the server signed in to a different Bluesky account; connect the account again",
                    ));
                }
                s
            }
            Err(e) => return Err(e),
        };
        Ok(Some(Renewed {
            expires_in: Some(expires_in(&session.access_token)),
            has_refresh: true,
            secret: serde_json::to_value(&session).unwrap_or_default(),
        }))
    }

    async fn check(
        &self,
        http: &reqwest::Client,
        _account: &AccountView,
        secret: &Value,
    ) -> Result<(), ConnectorError> {
        let s = Session::from_secret(secret)?;
        send(http.get(xrpc(&s.pds, "com.atproto.server.getSession")).bearer_auth(&s.access_token), false)
            .await
            .map(|_| ())
    }

    fn count(&self, text: &str, _account: &AccountView) -> Count {
        Count { length: text.graphemes(true).count(), limit: MAX_GRAPHEMES }
    }

    async fn validate(&self, _cx: &ValidateCx<'_>, content: &TargetContent) -> Vec<Problem> {
        let mut problems = vec![];
        for (i, part) in content.parts.iter().enumerate() {
            if part.text.len() > MAX_BYTES {
                problems.push(
                    Problem::new(
                        "text_too_long",
                        format!(
                            "Bluesky takes at most {MAX_BYTES} bytes of text; this text has {}",
                            part.text.len()
                        ),
                    )
                    .at(format!("parts[{i}].text")),
                );
            }
        }
        let langs = content.options["langs"].as_array().map_or(0, Vec::len);
        if langs > 3 {
            problems.push(
                Problem::new(
                    "too_many_languages",
                    format!("Bluesky takes at most 3 languages; this target has {langs}"),
                )
                .at("options.langs"),
            );
        }
        problems
    }

    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut p = Progress::load(&cx.progress);
        self.post_parts(cx, &mut p).await
    }

    async fn poll(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        let mut p = Progress::load(&cx.progress);
        for (media, job) in p.jobs.clone() {
            match self.job_status(&cx.http, &job).await? {
                Some(blob) => {
                    p.jobs.remove(&media);
                    p.blobs.insert(media, blob);
                    cx.save_progress(p.value())?;
                }
                None => return Ok(Outcome::Processing { poll_after_secs: 5 }),
            }
        }
        self.post_parts(cx, &mut p).await
    }

    fn nothing_sent(&self, progress: &Value) -> bool {
        let p = Progress::load(progress);
        p.posting.is_none() && p.parts.is_empty()
    }

    fn published_partly(&self, progress: &Value) -> bool {
        !Progress::load(progress).parts.is_empty()
    }
}

#[cfg(test)]
mod tests;
