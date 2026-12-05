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
    let mut reports = vec![];
    for c in candidates {
        reports.push(validate_one(app, shared, c, publish_at).await);
    }
    reports
}

async fn validate_one(app: &App, shared: &PartInput, c: &Candidate, publish_at: Option<i64>) -> TargetReport {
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
    for p in check_options(&d, &content.options) {
        problems.push(p.under(&prefix));
    }

    // The connector's own checks run only when the declaration is satisfied, so they can rely on it.
    if problems.is_empty() {
        let secret = accounts::secret(app, &account.id).ok();
        let cx = ValidateCx { http: &app.http, account: &view, secret: secret.as_ref() };
        for p in connector.validate(&cx, &content).await {
            problems.push(p.under(&prefix));
        }
    }

    let inserts = connector.insert_snippets(&view, &content);
    let warnings = connector.warnings(&view, &content).into_iter().map(|w| w.under(&prefix)).collect();
    TargetReport {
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
                        "{name} takes at most {} document; this has {}",
                        rules.max_documents,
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
    use crate::testing::{connect_fake, test_app};
    use serde_json::json;

    fn shared(text: &str) -> PartInput {
        PartInput { text: text.into(), media: vec![] }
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
