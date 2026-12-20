//! Validation derived from each connector's declaration, plus the connector's own checks.
//! The composer, the API and the CLI all call [`validate_targets`], so they report the same problems.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::app::App;
use crate::connectors::{
    AccountView, Connector, Count, Descriptor, MediaFile, Part, TargetContent, ValidateCx,
};
use crate::core::accounts;
use crate::core::comments::{Peer, assumed_link, link_problems, links, substitute};
use crate::error::Problem;
use crate::media::MediaKind;

/// What one target will publish, before media is resolved.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PartInput {
    /// The text of this post or thread part. Prefix with `@` in the CLI to read it from a file.
    #[serde(default)]
    pub text: String,
    /// Staged media to attach, by id (from `stage-media`).
    #[serde(default)]
    pub media: Vec<MediaRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaRef {
    pub id: String,
    /// Alternative text for an image; defaults to the text stored with the media.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
}

/// One target to check.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub account_id: String,
    pub target_id: Option<String>,
    /// Own content, or `None` for the shared content.
    pub own: Option<Vec<PartInput>>,
    pub options: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct TargetReport {
    pub account_id: String,
    pub account_name: String,
    pub connector: String,
    /// Counted length and limit of each part.
    pub counts: Vec<Count>,
    /// Options after defaults were filled in (a slug from the title).
    pub options: Value,
    pub problems: Vec<Problem>,
    /// Text the composer can insert for each attached file (site articles).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inserts: Vec<crate::connectors::Snippet>,
    /// Notes that do not stop publishing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Problem>,
    /// Counted length and limit of the comment, links counted at their assumed length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment_count: Option<Count>,
}

impl TargetReport {
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// Resolve media references into files, collecting a problem for each unknown one.
pub fn resolve_parts(app: &App, parts: &[PartInput], path: &str, problems: &mut Vec<Problem>) -> Vec<Part> {
    parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut media = vec![];
            for (j, m) in p.media.iter().enumerate() {
                match app.media.get(&app.store, &m.id) {
                    Ok(rec) => {
                        let path_on_disk = app.media.file_of(&app.store, &m.id).ok().flatten().map(|(p, _)| p);
                        if path_on_disk.is_none() {
                            problems.push(
                                Problem::new("media_deleted", format!("The file {} was cleaned up", rec.name))
                                    .at(format!("{path}[{i}].media[{j}]"))
                                    .hint("Stage the file again with `sendcast stage-media`."),
                            );
                        }
                        media.push(MediaFile {
                            id: rec.id,
                            name: rec.name,
                            kind: rec.kind,
                            mime: rec.mime,
                            size: rec.size,
                            width: rec.width,
                            height: rec.height,
                            duration_ms: rec.duration_ms,
                            alt: m.alt.clone().or(rec.alt),
                            path: path_on_disk,
                        })
                    }
                    Err(_) => problems.push(
                        Problem::new("unknown_media", format!("No staged media has the id '{}'", m.id))
                            .at(format!("{path}[{i}].media[{j}]"))
                            .hint("Stage a file with `sendcast stage-media --path <file>` and use the id it returns."),
                    ),
                }
            }
            Part { text: p.text.clone(), media }
        })
        .collect()
}

/// Validate every candidate. Each report's problem paths start with `targets[<account id>]`.
pub async fn validate_targets(
    app: &App,
    shared: &PartInput,
    candidates: &[Candidate],
    publish_at: Option<i64>,
) -> Vec<TargetReport> {
    validate_with_comments(app, shared, candidates, candidates, &Default::default(), publish_at).await
}

/// Validate `check`, with each account's comment from `comments`. Links in comments may name any
/// target in `all` (the whole post, `check` being only its editable targets).
pub async fn validate_with_comments(
    app: &App,
    shared: &PartInput,
    check: &[Candidate],
    all: &[Candidate],
    comments: &std::collections::BTreeMap<String, String>,
    publish_at: Option<i64>,
) -> Vec<TargetReport> {
    let peers: Vec<Peer> = all
        .iter()
        .filter_map(|c| {
            let (name, connector) = accounts::name_of(app, &c.account_id).ok().flatten()?;
            Some(Peer { account_id: c.account_id.clone(), connector, name })
        })
        .collect();
    let mut reports = vec![];
    for c in check {
        let comment = comments.get(&c.account_id).map(String::as_str);
        reports.push(validate_one(app, shared, c, comment, &peers, publish_at).await);
    }
    reports
}

async fn validate_one(
    app: &App,
    shared: &PartInput,
    c: &Candidate,
    comment: Option<&str>,
    peers: &[Peer],
    publish_at: Option<i64>,
) -> TargetReport {
    let prefix = format!("targets[{}]", c.account_id);
    let mut problems = vec![];
    let account = match accounts::get(app, &c.account_id) {
        Ok(a) => a,
        Err(_) => {
            return TargetReport {
                account_id: c.account_id.clone(),
                account_name: String::new(),
                connector: String::new(),
                counts: vec![],
                options: c.options.clone(),
                inserts: vec![],
                warnings: vec![],
                comment_count: None,
                problems: vec![
                    Problem::new(
                        "unknown_account",
                        format!("No connected account has the id '{}'", c.account_id),
                    )
                    .at(prefix)
                    .hint("List accounts with `sendcast list-accounts`."),
                ],
            };
        }
    };
    let Some(connector) = app.registry.get(&account.connector) else {
        return TargetReport {
            account_id: account.id.clone(),
            account_name: account.name.clone(),
            connector: account.connector.clone(),
            counts: vec![],
            options: c.options.clone(),
            inserts: vec![],
            warnings: vec![],
            comment_count: None,
            problems: vec![
                Problem::new(
                    "unknown_connector",
                    format!("The connector '{}' is not in this build", account.connector),
                )
                .at(prefix),
            ],
        };
    };
    let d = connector.descriptor();
    let view = AccountView {
        id: account.id.clone(),
        external_id: String::new(),
        name: account.name.clone(),
        handle: account.handle.clone(),
        settings: account.settings.clone(),
    };

    let (parts_in, parts_path) = match &c.own {
        Some(parts) => (parts.clone(), format!("{prefix}.parts")),
        None => (vec![shared.clone()], format!("{prefix}.parts")),
    };
    let parts = resolve_parts(app, &parts_in, &parts_path, &mut problems);
    let mut content = TargetContent {
        target_id: c.target_id.clone().unwrap_or_default(),
        parts,
        options: if c.options.is_null() { Value::Object(Default::default()) } else { c.options.clone() },
        publish_at,
        utc_offset_secs: app.utc_offset_at(publish_at.unwrap_or_else(|| app.now())),
    };
    let mut opts = std::mem::take(&mut content.options);
    connector.normalise_options(&mut opts, &content);
    content.options = opts;

    let counts = declaration_checks(&connector, &d, &view, &content, &mut problems, &prefix);
    for (i, part) in content.parts.iter().enumerate() {
        if !links(&part.text).is_empty() {
            problems.push(
                Problem::new(
                    "link_outside_comment",
                    "{link:…} is filled in only in a comment, not in the post's text",
                )
                .at(format!("{prefix}.parts[{i}].text"))
                .hint(
                    "Move it to this account's comment, which is posted once the linked post is published.",
                ),
            );
        }
    }
    if !d.media.public_links.is_empty() && !app.media_links().available() {
        problems.extend(public_link_problems(&d, &content, &prefix));
    }
    for p in check_options(&d, &content.options) {
        problems.push(p.under(&prefix));
    }

    // The connector's own checks run only when the declaration is satisfied, so they can rely on it.
    let mut unchecked = vec![];
    if problems.is_empty() {
        let secret = accounts::secret(app, &account.id).ok();
        let view = accounts::view(app, &account.id).unwrap_or_else(|_| view.clone());
        let cx = ValidateCx { http: &app.http, account: &view, secret: secret.as_ref() };
        for p in connector.validate(&cx, &content).await {
            problems.push(p.under(&prefix));
        }
        if secret.is_some() {
            let (p, w) = check_choices(&connector, &d, &cx, &content.options).await;
            problems.extend(p.into_iter().map(|p| p.under(&prefix)));
            unchecked.extend(w.into_iter().map(|w| w.under(&prefix)));
        }
    }

    let inserts = connector.insert_snippets(&view, &content);
    let mut warnings: Vec<Problem> =
        connector.warnings(&view, &content).into_iter().map(|w| w.under(&prefix)).collect();
    warnings.extend(unchecked);
    let comment_count = comment.and_then(|text| {
        let (count, p, w) =
            comment_checks(app, connector.as_ref(), &d, &view, &content, text, &account.id, peers);
        problems.extend(p.into_iter().map(|p| p.under(&prefix)));
        warnings.extend(w.into_iter().map(|w| w.under(&prefix)));
        count
    });
    TargetReport {
        comment_count,
        account_id: account.id,
        account_name: account.name,
        connector: d.id,
        counts,
        options: content.options,
        problems,
        inserts,
        warnings,
    }
}

/// The comment's count, problems and warnings, paths relative to the target.
#[allow(clippy::too_many_arguments)]
fn comment_checks(
    app: &App,
    connector: &dyn Connector,
    d: &Descriptor,
    view: &AccountView,
    content: &TargetContent,
    text: &str,
    own: &str,
    peers: &[Peer],
) -> (Option<Count>, Vec<Problem>, Vec<Problem>) {
    let Some(rules) = connector.comments() else {
        let takers: Vec<String> = app
            .registry
            .all()
            .iter()
            .filter(|c| c.comments().is_some())
            .map(|c| c.descriptor().name)
            .collect();
        return (
            None,
            vec![
                Problem::new(
                    "comments_not_supported",
                    format!("{} does not take a comment under the post", d.name),
                )
                .at("comment")
                .hint(format!("Remove the comment. Comments can be posted on: {}.", takers.join(", "))),
            ],
            vec![],
        );
    };
    if text.trim().is_empty() {
        return (
            None,
            vec![
                Problem::new("comment_empty", "A comment needs text")
                    .at("comment.text")
                    .hint("Write the comment, or leave the comment out."),
            ],
            vec![],
        );
    }
    let mut problems = link_problems(text, own, peers);
    if text.matches("{link:").count() > links(text).len() {
        problems.push(
            Problem::new("comment_link_malformed", "A {link:…} in the comment is not written as a link")
                .at("comment.text")
                .hint("Write it as {link:<account id>} or {link:<connector id>}, with no spaces, for example {link:git_site}."),
        );
    }
    let counted = substitute(text, |_| assumed_link(rules.counting));
    let count = connector.count_comment(&counted, view);
    if count.length > count.limit {
        let links = if links(text).is_empty() {
            ""
        } else {
            " (each link counted as an address of its assumed length)"
        };
        problems.push(
            Problem::new(
                "comment_too_long",
                format!(
                    "{} takes comments up to {}; this one counts {}{links}",
                    d.name, count.limit, count.length
                ),
            )
            .at("comment.text"),
        );
    }
    let (p, w) = connector.check_comment(view, content, &counted);
    problems.extend(p);
    (Some(count), problems, w)
}

/// Check every option whose values come from the platform against the values fetched for the
/// account. Returns problems for values that are not among them, and warnings for options whose
/// values could not be fetched (the value is kept).
async fn check_choices(
    connector: &Arc<dyn Connector>,
    d: &Descriptor,
    cx: &ValidateCx<'_>,
    options: &Value,
) -> (Vec<Problem>, Vec<Problem>) {
    let (mut problems, mut warnings) = (vec![], vec![]);
    for (name, source) in d.choice_options() {
        if d.choices_open(&name) {
            continue;
        }
        let text = |v: &Value| match v {
            Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        };
        let given: Vec<String> = match options.get(&name) {
            Some(Value::Array(a)) => a.iter().filter_map(text).collect(),
            Some(v) => match text(v) {
                Some(t) => vec![t],
                None => continue,
            },
            None => continue,
        };
        if given.is_empty() {
            continue;
        }
        match connector.choices(cx, &source, options).await {
            Ok(values) => {
                let bad: Vec<&String> =
                    given.iter().filter(|g| !values.iter().any(|v| &v.value == *g)).collect();
                if bad.is_empty() {
                    continue;
                }
                let list = if values.is_empty() {
                    "none".to_string()
                } else {
                    values.iter().map(|v| format!("{} ({})", v.value, v.label)).collect::<Vec<_>>().join(", ")
                };
                let bad = bad.iter().map(|b| format!("'{b}'")).collect::<Vec<_>>().join(", ");
                problems.push(
                    Problem::new(
                        "option_not_allowed",
                        format!("{bad} is not one of this {} account's values for {name}", d.name),
                    )
                    .at(format!("options.{name}"))
                    .hint(format!("Valid values: {list}.")),
                );
            }
            Err(e) => warnings.push(
                Problem::new(
                    "option_unchecked",
                    format!(
                        "Could not load the {name} values from {} to check this value: {}",
                        d.name, e.message
                    ),
                )
                .at(format!("options.{name}"))
                .hint("The value is kept as typed."),
            ),
        }
    }
    (problems, warnings)
}

fn declaration_checks(
    connector: &Arc<dyn Connector>,
    d: &Descriptor,
    account: &AccountView,
    content: &TargetContent,
    problems: &mut Vec<Problem>,
    prefix: &str,
) -> Vec<Count> {
    let name = &d.name;
    let max_parts = d.thread.as_ref().map(|t| t.max_parts).unwrap_or(1);
    if content.parts.len() > max_parts {
        let p = if max_parts == 1 {
            Problem::new(
                "threads_not_supported",
                format!("{name} publishes one post per target, not a thread"),
            )
            .hint("Keep one part, or remove the extra parts.")
        } else {
            Problem::new(
                "too_many_parts",
                format!("{name} takes at most {max_parts} parts; this target has {}", content.parts.len()),
            )
        };
        problems.push(p.at(format!("{prefix}.parts")));
    }
    if content.parts.is_empty() {
        problems
            .push(Problem::new("empty_target", "The target has no content").at(format!("{prefix}.parts")));
    }
    let mut counts = vec![];
    for (i, part) in content.parts.iter().enumerate() {
        let at = |f: &str| format!("{prefix}.parts[{i}]{f}");
        let count = connector.count(&part.text, account);
        counts.push(count);
        if count.length > count.limit {
            problems.push(
                Problem::new(
                    "text_too_long",
                    format!("{name} allows {} characters; this text counts {}", count.limit, count.length),
                )
                .at(at(".text"))
                .hint(format!("Shorten it by {} characters.", count.length - count.limit)),
            );
        }
        if part.text.trim().is_empty() && (d.text.required || part.media.is_empty()) {
            let msg = if d.text.required {
                format!("{name} needs text")
            } else {
                "The part has neither text nor media".into()
            };
            problems.push(Problem::new("empty_text", msg).at(at(".text")));
        }
        media_checks(d, part, &at, problems);
    }
    counts
}

/// Problems for media the platform fetches from a public link when the instance has none.
fn public_link_problems(d: &Descriptor, content: &TargetContent, prefix: &str) -> Vec<Problem> {
    let mut out = vec![];
    for (i, part) in content.parts.iter().enumerate() {
        if part.media.iter().any(|m| d.media.public_links.contains(&m.kind)) {
            out.push(
                Problem::new(
                    "public_address_needed",
                    format!(
                        "{} fetches this media from Sendcast's public address, which must be an https address it can reach",
                        d.name
                    ),
                )
                .at(format!("{prefix}.parts[{i}].media"))
                .hint("Set SENDCAST_PUBLIC_URL to this instance's https address (docs/configuration.md)."),
            );
        }
    }
    out
}

/// The one document type.
static PDF: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| vec!["application/pdf".into()]);

fn media_checks(d: &Descriptor, part: &Part, at: &dyn Fn(&str) -> String, problems: &mut Vec<Problem>) {
    let rules = &d.media;
    let name = &d.name;
    let images: Vec<&MediaFile> = part.media.iter().filter(|m| m.kind == MediaKind::Image).collect();
    let videos: Vec<&MediaFile> = part.media.iter().filter(|m| m.kind == MediaKind::Video).collect();
    if !images.is_empty() && !rules.kinds.contains(&MediaKind::Image) {
        problems.push(
            Problem::new("media_not_supported", format!("{name} does not take images")).at(at(".media")),
        );
    }
    if !videos.is_empty() && !rules.kinds.contains(&MediaKind::Video) {
        problems.push(
            Problem::new("media_not_supported", format!("{name} does not take video")).at(at(".media")),
        );
    }
    let documents: Vec<&MediaFile> = part.media.iter().filter(|m| m.kind == MediaKind::Document).collect();
    if !documents.is_empty() && (rules.max_documents == 0 || !rules.kinds.contains(&MediaKind::Document)) {
        let takes = match (rules.kinds.contains(&MediaKind::Image), rules.kinds.contains(&MediaKind::Video)) {
            (true, true) => "images and video only",
            (true, false) => "images only",
            (false, true) => "video only",
            (false, false) => "no media",
        };
        problems.push(
            Problem::new(
                "media_not_supported",
                format!("{name} does not take documents; it accepts {takes}"),
            )
            .at(at(".media")),
        );
    } else if !documents.is_empty() {
        if documents.len() > rules.max_documents {
            problems.push(
                Problem::new(
                    "too_many_documents",
                    format!(
                        "{name} takes at most {} document{}; this has {}",
                        rules.max_documents,
                        if rules.max_documents == 1 { "" } else { "s" },
                        documents.len()
                    ),
                )
                .at(at(".media")),
            );
        }
        if !rules.documents_mix && (!images.is_empty() || !videos.is_empty()) {
            let what = match (rules.max_images > 0, rules.max_videos > 0) {
                (true, true) => "either one document, images or one video",
                (true, false) => "either one document or images",
                (false, true) => "either one document or one video",
                (false, false) => "one document",
            };
            problems.push(
                Problem::new("mixed_media", format!("A {name} post carries {what}, not a mix"))
                    .at(at(".media"))
                    .hint("Remove the document or the other media, or give this account its own content."),
            );
        }
    }
    if !images.is_empty() && !videos.is_empty() && !rules.mix {
        problems.push(
            Problem::new("mixed_media", format!("A {name} post takes either images or one video, not both"))
                .at(at(".media"))
                .hint("Remove the images or the video, or give this account its own content."),
        );
    }
    if images.len() > rules.max_images && rules.kinds.contains(&MediaKind::Image) {
        problems.push(
            Problem::new(
                "too_many_images",
                format!("{name} takes at most {} images; this has {}", rules.max_images, images.len()),
            )
            .at(at(".media")),
        );
    }
    if videos.len() > rules.max_videos && rules.kinds.contains(&MediaKind::Video) {
        problems.push(
            Problem::new(
                "too_many_videos",
                format!("{name} takes at most {} video; this has {}", rules.max_videos, videos.len()),
            )
            .at(at(".media")),
        );
    }
    let mb = |b: u64| format!("{:.1} MB", b as f64 / 1_048_576.0);
    for (j, m) in part.media.iter().enumerate() {
        let here = at(&format!(".media[{j}]"));
        let (max, types) = match m.kind {
            MediaKind::Image => (rules.max_image_bytes, &rules.image_types),
            MediaKind::Video => (rules.max_video_bytes, &rules.video_types),
            MediaKind::Document => (rules.max_document_bytes, &*PDF),
        };
        if !rules.kinds.contains(&m.kind) {
            continue;
        }
        if !types.is_empty() && !types.iter().any(|t| t == &m.mime) {
            problems.push(
                Problem::new(
                    "media_type_not_supported",
                    format!("{name} does not take {} files ({})", m.mime, m.name),
                )
                .at(here.clone())
                .hint(format!("Use one of: {}.", types.join(", "))),
            );
        }
        if max > 0 && m.size > max {
            problems.push(
                Problem::new(
                    "media_too_large",
                    format!("{} is {}; {name} takes up to {}", m.name, mb(m.size), mb(max)),
                )
                .at(here.clone()),
            );
        }
        if let (MediaKind::Video, Some(limit), Some(ms)) = (m.kind, rules.max_video_secs, m.duration_ms)
            && ms > limit as u64 * 1000
        {
            problems.push(
                Problem::new(
                    "video_too_long",
                    format!("{} lasts {} s; {name} takes up to {limit} s", m.name, ms.div_ceil(1000)),
                )
                .at(here),
            );
        }
    }
}

/// Check options against the connector's JSON Schema: unknown names, types, allowed values and
/// required fields. Paths are `options.<name>`.
pub fn check_options(d: &Descriptor, options: &Value) -> Vec<Problem> {
    let mut problems = vec![];
    let Some(obj) = options.as_object() else {
        return vec![Problem::new("bad_options", "Options must be an object").at("options")];
    };
    let schema = &d.options_schema;
    let props = schema.get("properties").and_then(Value::as_object).cloned().unwrap_or_default();
    let valid: Vec<String> = props.keys().cloned().collect();
    for (k, v) in obj {
        let Some(prop) = props.get(k) else {
            let list = if valid.is_empty() { "none".to_string() } else { valid.join(", ") };
            problems.push(
                Problem::new("unknown_option", format!("{} has no option '{k}'", d.name))
                    .at(format!("options.{k}"))
                    .hint(format!("Valid options: {list}.")),
            );
            continue;
        };
        if let Some(p) = check_value(prop, v) {
            problems.push(Problem::new("bad_option", format!("'{k}' {p}")).at(format!("options.{k}")));
        }
    }
    if let Some(req) = schema.get("required").and_then(Value::as_array) {
        for r in req.iter().filter_map(Value::as_str) {
            let missing = match obj.get(r) {
                None | Some(Value::Null) => true,
                Some(Value::String(s)) => s.trim().is_empty(),
                _ => false,
            };
            if missing {
                let label = props.get(r).and_then(|p| p.get("title")).and_then(Value::as_str).unwrap_or(r);
                problems.push(
                    Problem::new("missing_option", format!("{} needs a {label}", d.name))
                        .at(format!("options.{r}")),
                );
            }
        }
    }
    problems
}

fn type_names(prop: &Value) -> Vec<String> {
    match prop.get("type") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
        _ => vec![],
    }
}

fn check_value(prop: &Value, v: &Value) -> Option<String> {
    if let Some(allowed) = prop.get("enum").and_then(Value::as_array) {
        let null_allowed = v.is_null() && type_names(prop).iter().any(|t| t == "null");
        if !(allowed.contains(v) || null_allowed) {
            let list: Vec<String> = allowed.iter().map(|a| a.to_string()).collect();
            return Some(format!("must be one of {}", list.join(", ")));
        }
    }
    let types = type_names(prop);
    if types.is_empty() {
        return None;
    }
    let fits = types.iter().any(|t| match t.as_str() {
        "string" => v.is_string(),
        "integer" => v.is_i64() || v.is_u64(),
        "number" => v.is_number(),
        "boolean" => v.is_boolean(),
        "array" => v.as_array().is_some_and(|items| {
            let item_types = prop.get("items").map(type_names).unwrap_or_default();
            item_types.is_empty()
                || items.iter().all(|i| item_types.iter().any(|t| t != "string" || i.is_string()))
        }),
        "object" => v.is_object(),
        "null" => v.is_null(),
        _ => true,
    });
    if fits { None } else { Some(format!("must be {}", types.join(" or "))) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::Connector;
    use crate::testing::{connect_fake, test_app};
    use serde_json::json;

    fn shared(text: &str) -> PartInput {
        PartInput { text: text.into(), media: vec![] }
    }

    async fn board_report(app: &App, acc: &str, board: &str) -> TargetReport {
        let c = Candidate {
            account_id: acc.into(),
            target_id: None,
            own: None,
            options: json!({"board": board}),
        };
        validate_targets(app, &shared("hello"), &[c], None).await.remove(0)
    }

    #[tokio::test]
    async fn an_option_takes_its_values_from_the_platform() {
        let platform = crate::testing::fake_platform().await;
        let (app, _d) = crate::testing::test_app_with(&platform.base).await;
        let a = connect_fake(&app, "a").await;

        // Values for an account: ids and names, fetched with the account's credentials.
        let v =
            crate::ops::call(app.clone(), "list-option-values", json!({"account_id": a, "option": "board"}))
                .await
                .unwrap();
        assert_eq!(v, json!([{"value": "b-1", "label": "Recipes"}, {"value": "b-2", "label": "Travel"}]));
        assert_eq!(platform.calls("GET", "/boards")[0].headers["authorization"], "Bearer at-a");

        // A value among them passes.
        let r = board_report(&app, &a, "b-2").await;
        assert!(r.problems.is_empty() && r.warnings.is_empty(), "{:?} {:?}", r.problems, r.warnings);

        // A value not among them fails, names the option and lists the valid values.
        let r = board_report(&app, &a, "b-9").await;
        assert_eq!(r.problems.len(), 1, "{:?}", r.problems);
        let p = &r.problems[0];
        assert_eq!(p.code, "option_not_allowed");
        assert!(p.path.as_deref().unwrap().ends_with("options.board"));
        assert!(p.message.contains("'b-9'") && p.message.contains("board"));
        assert!(p.hint.as_deref().unwrap().contains("b-1 (Recipes), b-2 (Travel)"));
    }

    #[tokio::test]
    async fn a_typed_value_is_kept_when_the_values_cannot_be_fetched() {
        let platform = crate::testing::fake_platform().await;
        platform.on("GET", "/boards", |_| crate::testing::Reply::json(503, json!({"error": "down"})));
        let (app, _d) = crate::testing::test_app_with(&platform.base).await;
        let a = connect_fake(&app, "a").await;
        let r = board_report(&app, &a, "typed-board").await;
        assert!(r.problems.is_empty(), "{:?}", r.problems);
        assert_eq!(r.options["board"], "typed-board");
        assert_eq!(r.warnings.len(), 1);
        assert_eq!(r.warnings[0].code, "option_unchecked");
        assert!(r.warnings[0].message.contains("Could not load the board values"));

        let e =
            crate::ops::call(app.clone(), "list-option-values", json!({"account_id": a, "option": "board"}))
                .await
                .unwrap_err();
        assert_eq!(e.errors[0].code, "option_values_unavailable");
    }

    #[tokio::test]
    async fn an_option_without_platform_values_says_where_its_values_are() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        let e = crate::ops::call(
            app.clone(),
            "list-option-values",
            json!({"account_id": a, "option": "visibility"}),
        )
        .await
        .unwrap_err();
        let p = &e.errors[0];
        assert_eq!(p.code, "option_without_platform_values");
        assert!(p.message.contains("'visibility'"));
        assert!(p.hint.as_deref().unwrap().contains("declaration"));
    }

    fn pdf(size: u64) -> MediaFile {
        MediaFile {
            id: "med_pdf".into(),
            name: "deck.pdf".into(),
            kind: MediaKind::Document,
            mime: "application/pdf".into(),
            size,
            width: None,
            height: None,
            duration_ms: None,
            alt: None,
            path: None,
        }
    }

    #[test]
    fn a_connector_without_documents_refuses_a_pdf() {
        let mut d = crate::connectors::x::X::default().descriptor();
        d.name = "X".into();
        let part = Part { text: "deck".into(), media: vec![pdf(1000)] };
        let mut problems = vec![];
        media_checks(&d, &part, &|f: &str| format!("parts[0]{f}"), &mut problems);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].code, "media_not_supported");
        assert_eq!(problems[0].message, "X does not take documents; it accepts images and video only");
    }

    #[test]
    fn a_document_over_the_limit_or_mixed_with_video_is_refused() {
        let mut d = crate::connectors::fake::Fake::new("http://x").descriptor();
        d.media.kinds.push(MediaKind::Document);
        d.media.max_documents = 1;
        d.media.max_document_bytes = 100 * 1024 * 1024;
        let mut problems = vec![];
        let part = Part { text: "deck".into(), media: vec![pdf(150 * 1024 * 1024)] };
        media_checks(&d, &part, &|f: &str| format!("parts[0]{f}"), &mut problems);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].code, "media_too_large");
        assert!(problems[0].message.contains("150.0 MB") && problems[0].message.contains("100.0 MB"));

        let mut video = pdf(1000);
        video.kind = MediaKind::Video;
        video.mime = "video/mp4".into();
        let part = Part { text: "deck".into(), media: vec![pdf(1000), video] };
        let mut problems = vec![];
        media_checks(&d, &part, &|f: &str| format!("parts[0]{f}"), &mut problems);
        assert!(
            problems
                .iter()
                .any(|p| p.code == "mixed_media"
                    && p.message.contains("either one document, images or one video")),
            "{problems:?}"
        );
    }

    #[test]
    fn media_fetched_from_a_public_link_needs_an_https_address() {
        let mut d = crate::connectors::fake::Fake::new("http://x").descriptor();
        d.name = "Instagram".into();
        d.media.public_links = vec![MediaKind::Image];
        let mut image = pdf(1000);
        image.kind = MediaKind::Image;
        image.mime = "image/jpeg".into();
        let content = |media: Vec<MediaFile>| TargetContent {
            target_id: String::new(),
            parts: vec![Part { text: "a".into(), media: vec![] }, Part { text: "b".into(), media }],
            options: Value::Null,
            publish_at: None,
            utc_offset_secs: 0,
        };
        let p = public_link_problems(&d, &content(vec![image]), "targets[a]");
        assert_eq!(p.len(), 1, "{p:?}");
        assert_eq!(p[0].code, "public_address_needed");
        assert_eq!(p[0].path.as_deref(), Some("targets[a].parts[1].media"));
        assert!(p[0].message.starts_with("Instagram fetches"), "{p:?}");
        assert!(
            public_link_problems(&d, &content(vec![pdf(10)]), "targets[a]").is_empty(),
            "documents are uploaded"
        );
    }

    #[tokio::test]
    async fn too_long_text_reports_limit_and_length() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        let text = "x".repeat(205); // the fake connector allows 200
        let c = Candidate { account_id: a.clone(), target_id: None, own: None, options: json!({}) };
        let r = &validate_targets(&app, &shared(&text), &[c], None).await[0];
        assert_eq!(r.problems.len(), 1);
        let p = &r.problems[0];
        assert_eq!(p.code, "text_too_long");
        assert!(p.message.contains("200") && p.message.contains("205"), "{}", p.message);
        assert_eq!(p.path.as_deref(), Some(format!("targets[{a}].parts[0].text").as_str()));
        assert_eq!(r.counts[0], Count { length: 205, limit: 200 });
    }

    #[tokio::test]
    async fn unknown_option_lists_valid_ones() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        let c = Candidate {
            account_id: a.clone(),
            target_id: None,
            own: None,
            options: json!({"colour": "red"}),
        };
        let r = &validate_targets(&app, &shared("hi"), &[c], None).await[0];
        let p = &r.problems[0];
        assert_eq!(p.code, "unknown_option");
        assert!(p.message.contains("colour"));
        assert!(p.hint.as_ref().unwrap().contains("visibility"), "{:?}", p.hint);
        assert_eq!(p.path.as_deref(), Some(format!("targets[{a}].options.colour").as_str()));
    }

    #[tokio::test]
    async fn valid_post_has_no_problems() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        let c =
            Candidate { account_id: a, target_id: None, own: None, options: json!({"visibility": "public"}) };
        let r = &validate_targets(&app, &shared("A fine post"), &[c], None).await[0];
        assert!(r.ok(), "{:?}", r.problems);
        assert_eq!(r.counts[0].length, 11);
    }

    #[tokio::test]
    async fn bad_option_value_and_thread_on_single_post_connector() {
        let (app, _d) = test_app().await;
        let a = connect_fake(&app, "a").await;
        let c = Candidate {
            account_id: a,
            target_id: None,
            own: Some(vec![shared("one"), shared("two"), shared("three"), shared("four")]),
            options: json!({"visibility": "secret"}),
        };
        let r = &validate_targets(&app, &shared(""), &[c], None).await[0];
        let codes: Vec<&str> = r.problems.iter().map(|p| p.code.as_str()).collect();
        assert!(codes.contains(&"too_many_parts"), "{codes:?}");
        assert!(codes.contains(&"bad_option"), "{codes:?}");
    }
}
