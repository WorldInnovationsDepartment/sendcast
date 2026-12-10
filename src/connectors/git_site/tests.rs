//! git-site against a GitHub stand-in that keeps a tiny repository: a branch head, the files at
//! the head, and the blobs, trees and commits the connector creates.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use base64::Engine;
use serde_json::{Value, json};

use super::*;
use crate::core::validation::{Candidate, PartInput, validate_targets};
use crate::media::MediaKind;
use crate::testing::{Recorded, Reply, Standin};

const REPO: &str = "/repos/octo/site";

#[derive(Default)]
struct Repo {
    head: String,
    /// Files at the head: path → blob id.
    files: BTreeMap<String, String>,
    n: usize,
    trees: BTreeMap<String, Vec<(String, String)>>,
    /// commit → (tree, parent, message)
    commits: BTreeMap<String, (String, String, String)>,
    can_write: bool,
    /// Make one commit land on the branch before the connector's first move.
    race: bool,
    /// Blob id → decoded content (small files only).
    blobs: BTreeMap<String, Vec<u8>>,
}

async fn github() -> (Standin, Arc<Mutex<Repo>>) {
    let s = Standin::start().await;
    let repo = Arc::new(Mutex::new(Repo {
        head: "c0".into(),
        files: BTreeMap::from([("content/blog/older.md".into(), "b-older".into())]),
        can_write: true,
        ..Default::default()
    }));
    s.on("GET", REPO, |_| Reply::ok(json!({"full_name": "octo/site", "default_branch": "main"})));
    let r = repo.clone();
    s.on("GET", &format!("{REPO}/git/ref/heads/{{}}"), move |rec| {
        if !rec.path.ends_with("/main") {
            return Reply::json(404, json!({"message": "Not Found"}));
        }
        Reply::ok(json!({"ref": "refs/heads/main", "object": {"sha": r.lock().unwrap().head}}))
    });
    s.on("GET", &format!("{REPO}/git/commits/{{}}"), |rec| {
        let sha = rec.path.rsplit('/').next().unwrap();
        Reply::ok(json!({"sha": sha, "tree": {"sha": format!("t-{sha}")}}))
    });
    let r = repo.clone();
    s.on("GET", &format!("{REPO}/contents/*"), move |rec| {
        let path = rec.path.trim_start_matches(&format!("{REPO}/contents/")).to_string();
        match r.lock().unwrap().files.get(&path) {
            Some(sha) => Reply::ok(json!({"type": "file", "path": path, "sha": sha})),
            None => Reply::json(404, json!({"message": "Not Found"})),
        }
    });
    let r = repo.clone();
    s.on("POST", &format!("{REPO}/git/blobs"), move |rec| {
        let mut g = r.lock().unwrap();
        if !g.can_write {
            return Reply::json(403, json!({"message": "Resource not accessible by personal access token"}));
        }
        g.n += 1;
        let sha = format!("b{}", g.n);
        if rec.body_len == rec.body.len() {
            let v = rec.json();
            let bytes = match v["encoding"].as_str() {
                Some("base64") => base64::engine::general_purpose::STANDARD
                    .decode(v["content"].as_str().unwrap_or(""))
                    .unwrap_or_default(),
                _ => v["content"].as_str().unwrap_or("").as_bytes().to_vec(),
            };
            g.blobs.insert(sha.clone(), bytes);
        }
        Reply::json(201, json!({"sha": sha}))
    });
    let r = repo.clone();
    s.on("POST", &format!("{REPO}/git/trees"), move |rec| {
        let v = rec.json();
        let mut g = r.lock().unwrap();
        g.n += 1;
        let sha = format!("t{}", g.n);
        let entries = v["tree"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (e["path"].as_str().unwrap().to_string(), e["sha"].as_str().unwrap().to_string()))
            .collect();
        g.trees.insert(sha.clone(), entries);
        Reply::json(201, json!({"sha": sha}))
    });
    let r = repo.clone();
    s.on("POST", &format!("{REPO}/git/commits"), move |rec| {
        let v = rec.json();
        let mut g = r.lock().unwrap();
        g.n += 1;
        let sha = format!("c{}", g.n);
        g.commits.insert(
            sha.clone(),
            (
                v["tree"].as_str().unwrap().into(),
                v["parents"][0].as_str().unwrap().into(),
                v["message"].as_str().unwrap().into(),
            ),
        );
        Reply::json(201, json!({"sha": sha}))
    });
    let r = repo.clone();
    s.on("PATCH", &format!("{REPO}/git/refs/heads/main"), move |rec| {
        let v = rec.json();
        let mut g = r.lock().unwrap();
        if g.race {
            g.race = false;
            g.head = "c-other".into();
            g.files.insert("content/blog/someone-else.md".into(), "b-else".into());
        }
        let sha = v["sha"].as_str().unwrap().to_string();
        let Some((tree, parent, _)) = g.commits.get(&sha).cloned() else {
            return Reply::json(422, json!({"message": "Object does not exist"}));
        };
        if parent != g.head && v["force"] != json!(true) {
            return Reply::json(422, json!({"message": "Update is not a fast forward"}));
        }
        let entries = g.trees.get(&tree).cloned().unwrap_or_default();
        g.files.extend(entries);
        g.head = sha.clone();
        Reply::ok(json!({"ref": "refs/heads/main", "object": {"sha": sha}}))
    });
    (s, repo)
}

fn secret() -> Value {
    json!({"token": "ghp_x", "repository": "octo/site", "branch": "main"})
}

fn view(settings: Value) -> AccountView {
    AccountView {
        id: "acc_1".into(),
        external_id: "octo/site#main".into(),
        name: "site".into(),
        handle: None,
        settings,
    }
}

struct Sink(Mutex<Vec<Value>>);
impl ProgressSink for Sink {
    fn save(&self, p: &Value) -> Result<(), ConnectorError> {
        self.0.lock().unwrap().push(p.clone());
        Ok(())
    }
}

fn file(dir: &std::path::Path, name: &str, kind: MediaKind, mime: &str, bytes: &[u8]) -> MediaFile {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    MediaFile {
        id: format!("med_{name}"),
        name: name.into(),
        kind,
        mime: mime.into(),
        size: bytes.len() as u64,
        width: None,
        height: None,
        duration_ms: None,
        alt: Some("A cup on a shelf".into()),
        path: Some(path),
    }
}

fn content(text: &str, media: Vec<MediaFile>, options: Value) -> TargetContent {
    TargetContent {
        target_id: "tgt_1".into(),
        parts: vec![Part { text: text.into(), media }],
        options,
        publish_at: Some(crate::testing::T0),
        utc_offset_secs: 0,
    }
}

fn cx(http: &reqwest::Client, settings: Value, content: TargetContent) -> (PublishCx, Arc<Sink>) {
    let sink = Arc::new(Sink(Mutex::new(vec![])));
    let cx = PublishCx {
        links: Default::default(),
        http: http.clone(),
        account: view(settings),
        secret: secret(),
        app: None,
        content,
        progress: json!({}),
        sink: sink.clone(),
    };
    (cx, sink)
}

fn front_matter(body: &str) -> serde_yaml_ng::Value {
    let rest = body.strip_prefix("---\n").expect("starts with a header");
    let end = rest.find("\n---").expect("header ends");
    serde_yaml_ng::from_str(&rest[..end]).expect("the header is valid YAML")
}

// ---------------------------------------------------------------------------------------------
// Connect a site repository

#[tokio::test]
async fn site_connected_and_named_after_its_address() {
    let (gh, _repo) = github().await;
    let c = GitSite::new(&gh.base);
    let http = http_client();
    let accounts = c
        .connect_credentials(
            &http,
            &json!({"repository": "https://github.com/octo/site", "token": "ghp_x", "site_address": "https://danylovorvul.com"}),
        )
        .await
        .unwrap();
    let a = &accounts[0];
    assert_eq!(a.name, "danylovorvul.com");
    assert_eq!(a.secret, secret());
    assert_eq!(a.settings["article_url"], "https://danylovorvul.com/blog/{slug}/");
    // The write check stored an empty blob, with the version header GitHub asks for.
    let blob = &gh.calls("POST", &format!("{REPO}/git/blobs"))[0];
    assert_eq!(blob.headers["x-github-api-version"], API_VERSION);
    assert_eq!(blob.headers["authorization"], "Bearer ghp_x");
}

#[tokio::test]
async fn token_that_cannot_write_is_refused_naming_the_permission() {
    let (gh, repo) = github().await;
    repo.lock().unwrap().can_write = false;
    let e = GitSite::new(&gh.base)
        .connect_credentials(&http_client(), &json!({"repository": "octo/site", "token": "ghp_x"}))
        .await
        .unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(e.message.contains("cannot write") && e.message.contains("Contents"), "{}", e.message);
    assert!(e.hint.unwrap().contains("Read and write"));
}

#[tokio::test]
async fn missing_branch_and_unreadable_repository_are_named() {
    let (gh, _repo) = github().await;
    let c = GitSite::new(&gh.base);
    let e = c
        .connect_credentials(
            &http_client(),
            &json!({"repository": "octo/site", "branch": "drafts", "token": "t"}),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("'drafts' does not exist"), "{}", e.message);
    let e = c
        .connect_credentials(&http_client(), &json!({"repository": "octo/other", "token": "t"}))
        .await
        .unwrap_err();
    assert!(e.message.contains("cannot read octo/other"), "{}", e.message);
    let e = c
        .connect_credentials(&http_client(), &json!({"repository": "just-a-name", "token": "t"}))
        .await
        .unwrap_err();
    assert!(e.message.contains("owner/name"));
}

// ---------------------------------------------------------------------------------------------
// Layout

#[test]
fn own_layout_places_the_article_and_its_image() {
    let layout = Layout::from_settings(&json!({
        "article_path": "content/blog/{slug}.md",
        "image_path": "static/images/{slug}-{name}",
    }));
    let dir = tempfile::tempdir().unwrap();
    let img = file(dir.path(), "cover.webp", MediaKind::Image, "image/webp", b"img");
    let a = build(
        &layout,
        &content("Hi", vec![img], json!({"title": "Hello", "slug": "hello", "date": "2027-01-15"})),
    )
    .unwrap();
    assert_eq!(a.path, "content/blog/hello.md");
    assert_eq!(a.files[0].path, "static/images/hello-cover.webp");
    assert_eq!(a.files[0].address, "/static/images/hello-cover.webp");
}

#[test]
fn test_connection_shows_where_a_sample_article_goes() {
    let lines = GitSite::default().settings_sample(
        &view(Layout::defaults(Some("https://danylovorvul.com")).to_value()),
        crate::testing::T0,
    );
    let all = lines.join("\n");
    assert!(all.contains("content/blog/hello-world.md"), "{all}");
    assert!(all.contains("static/images/hello-world-cover.webp"), "{all}");
    assert!(all.contains("static/video/hello-world-demo.mp4"), "{all}");
    assert!(all.contains("https://danylovorvul.com/blog/hello-world/"), "{all}");
}

#[test]
fn unknown_placeholder_is_rejected_by_name() {
    let settings = json!({"article_path": "content/{category}/{slug}.md", "max_file_mb": "250"});
    let problems = GitSite::default().validate_settings(&settings);
    let p = problems.iter().find(|p| p.code == "unknown_placeholder").expect("unknown placeholder");
    assert!(p.message.contains("{category}"), "{}", p.message);
    assert_eq!(p.path.as_deref(), Some("article_path"));
    assert!(p.hint.as_ref().unwrap().contains("{slug}"));
    assert!(problems.iter().any(|p| p.code == "bad_limit"), "{problems:?}");
    assert!(GitSite::default().validate_settings(&Layout::defaults(None).to_value()).is_empty());
}

#[tokio::test]
async fn saving_a_bad_layout_through_the_operation_keeps_the_old_one() {
    let (gh, _repo) = github().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(GitSite::new(&gh.base))]).await;
    let new = GitSite::new(&gh.base)
        .connect_credentials(&app.http, &json!({"repository": "octo/site", "token": "ghp_x"}))
        .await
        .unwrap();
    let acc = crate::core::accounts::save_new(&app, "git_site", new).unwrap()[0].id.clone();
    let e = crate::ops::call(
        app.clone(),
        "update-account-settings",
        json!({"account_id": acc, "settings": {"image_path": "static/{folder}/{name}"}}),
    )
    .await
    .unwrap_err();
    assert_eq!(e.errors[0].path.as_deref(), Some("settings.image_path"));
    // A partial change keeps the other settings.
    crate::ops::call(
        app.clone(),
        "update-account-settings",
        json!({"account_id": acc, "settings": {"max_file_mb": 40}}),
    )
    .await
    .unwrap();
    let a = crate::core::accounts::get(&app, &acc).unwrap();
    assert_eq!(a.settings["max_file_mb"], 40);
    assert_eq!(a.settings["image_path"], "static/images/{slug}-{name}");
    // "Test connection" checks the token and shows the sample paths.
    let r = crate::core::accounts::check(&app, &acc).await.unwrap();
    assert!(r.works, "{:?}", r.problem);
    assert!(r.sample.iter().any(|l| l.contains("content/blog/hello-world.md")), "{:?}", r.sample);
}

// ---------------------------------------------------------------------------------------------
// Article fields and header

#[test]
fn slug_defaults_from_the_title() {
    assert_eq!(slugify("Technically My Father"), "technically-my-father");
    assert_eq!(slugify("  Don't Wish Me Luck! "), "dont-wish-me-luck");
    assert_eq!(slugify("LLMs: the next layer?"), "llms-the-next-layer");
    let mut o = json!({"title": "Technically My Father"});
    GitSite::default().normalise_options(&mut o, &content("", vec![], json!({})));
    assert_eq!(o["slug"], "technically-my-father");
    assert_eq!(o["date"], "2027-01-15");
    // The date follows the instance's time zone: 23:30 UTC is already the next day in Kyiv.
    let mut late = content("", vec![], json!({}));
    late.publish_at = Some(crate::testing::T0 + 15 * 3600 + 1800);
    late.utc_offset_secs = 2 * 3600;
    let mut o = json!({"title": "x"});
    GitSite::default().normalise_options(&mut o, &late);
    assert_eq!(o["date"], "2027-01-16");
}

#[tokio::test]
async fn missing_title_fails_validation_naming_the_field() {
    let (gh, _repo) = github().await;
    let (app, _d) = crate::testing::test_app_using(vec![Arc::new(GitSite::new(&gh.base))]).await;
    let new = GitSite::new(&gh.base)
        .connect_credentials(&app.http, &json!({"repository": "octo/site", "token": "ghp_x"}))
        .await
        .unwrap();
    let acc = crate::core::accounts::save_new(&app, "git_site", new).unwrap()[0].id.clone();
    let shared = PartInput { text: "Body".into(), media: vec![] };
    let c = Candidate { account_id: acc.clone(), target_id: None, own: None, options: json!({}) };
    let r = &validate_targets(&app, &shared, &[c], Some(crate::testing::T0)).await[0];
    let p = r.problems.iter().find(|p| p.code == "missing_option").expect("missing title");
    assert_eq!(p.path.as_deref(), Some(format!("targets[{acc}].options.title").as_str()));
    // With a title the slug and date are filled in and nothing is wrong.
    let c =
        Candidate { account_id: acc, target_id: None, own: None, options: json!({"title": "Hello there"}) };
    let r = &validate_targets(&app, &shared, &[c], Some(crate::testing::T0)).await[0];
    assert!(r.ok(), "{:?}", r.problems);
    assert_eq!(r.options["slug"], "hello-there");
}

#[test]
fn header_is_filled_and_followed_by_the_text_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let img = file(dir.path(), "cover.webp", MediaKind::Image, "image/webp", b"img");
    let text = "First paragraph.\n\n## A heading\n\n- a list\n";
    let mut layout = Layout::defaults(None);
    layout.header = format!(
        "{}\n",
        DEFAULT_HEADER.replace("cover_alt: {cover_alt}", "cover_alt: {cover_alt}\ntemplate: post")
    );
    let a = build(
        &layout,
        &content(
            text,
            vec![img],
            json!({"title": "Mind the Mug", "date": "2026-11-09", "tags": ["agents", "mindset"], "cover": "cover.webp"}),
        ),
    )
    .unwrap();
    let h = front_matter(&a.body);
    assert_eq!(h["title"], "Mind the Mug");
    assert_eq!(h["date"], "2026-11-09");
    assert_eq!(h["tags"], serde_yaml_ng::from_str::<serde_yaml_ng::Value>("[agents, mindset]").unwrap());
    assert_eq!(h["cover_image"], "/static/images/mind-the-mug-cover.webp");
    assert_eq!(h["cover_alt"], "A cup on a shelf");
    assert_eq!(h["template"], "post");
    // No description was given, so its line is left out instead of written empty.
    assert!(h.get("description").is_none());
    assert!(a.body.contains("tags: [agents, mindset]"), "{}", a.body);
    assert!(a.body.ends_with(&format!("---\n\n{text}")), "{}", a.body);
}

#[test]
fn quotes_and_colons_in_the_title_keep_the_header_valid() {
    let titles =
        ["He said \"no\": then left", "Yes: no", "#1 'quoted' & [bracketed]", "true", "2026", "- dash"];
    for t in titles {
        let a = build(
            &Layout::defaults(None),
            &content("x", vec![], json!({"title": t, "date": "2027-01-15", "tags": ["a, b", "c:d", "plain tag"], "description": "Line one\nline two"})),
        )
        .unwrap();
        let h = front_matter(&a.body);
        assert_eq!(h["title"].as_str(), Some(t), "title {t:?} in\n{}", a.body);
        assert_eq!(h["tags"][0].as_str(), Some("a, b"));
        assert_eq!(h["tags"][1].as_str(), Some("c:d"));
        assert_eq!(h["description"].as_str(), Some("Line one\nline two"));
    }
}

// ---------------------------------------------------------------------------------------------
// Publishing as one commit

#[tokio::test]
async fn article_with_an_image_and_a_video_is_one_commit() {
    let (gh, repo) = github().await;
    let dir = tempfile::tempdir().unwrap();
    let png = crate::media::tests::sample_png(4, 3);
    let img = file(dir.path(), "cover.png", MediaKind::Image, "image/png", &png);
    let video_bytes: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    let vid = file(dir.path(), "demo clip.mp4", MediaKind::Video, "video/mp4", &video_bytes);
    let http = http_client();
    let settings = Layout::defaults(Some("https://danylovorvul.com")).to_value();
    let (mut cx, sink) =
        cx(&http, settings, content("Text", vec![img, vid], json!({"title": "Hello", "date": "2027-01-15"})));
    let out = GitSite::new(&gh.base).publish(&mut cx).await.unwrap();

    let g = repo.lock().unwrap();
    assert_eq!(gh.calls("POST", &format!("{REPO}/git/commits")).len(), 1);
    let patches = gh.calls("PATCH", &format!("{REPO}/git/refs/heads/main"));
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].json()["force"], false);
    let (tree, parent, message) = g.commits[&g.head].clone();
    assert_eq!(parent, "c0");
    assert_eq!(message, "Publish \"Hello\"");
    let paths: Vec<&str> = g.trees[&tree].iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        paths,
        ["content/blog/hello.md", "static/images/hello-cover.png", "static/video/hello-demo-clip.mp4"]
    );
    assert_eq!(gh.calls("POST", &format!("{REPO}/git/trees"))[0].json()["base_tree"], "t-c0");
    // The files arrived intact through the streamed base64 bodies.
    let blob = |path: &str| g.blobs[&g.files[path]].clone();
    assert_eq!(blob("static/images/hello-cover.png"), png);
    assert_eq!(blob("static/video/hello-demo-clip.mp4"), video_bytes);
    // Neither file was inserted into the text, so both follow it rather than being committed unseen.
    let article = String::from_utf8(blob("content/blog/hello.md")).unwrap();
    assert!(
        article.ends_with(
            "\n\nText\n\n![A cup on a shelf](/static/images/hello-cover.png)\n\n<video controls playsinline preload=\"metadata\" src=\"/static/video/hello-demo-clip.mp4\" aria-label=\"A cup on a shelf\"></video>\n"
        ),
        "{article}"
    );
    assert_eq!(
        out,
        Outcome::Published { id: g.head.clone(), url: Some("https://danylovorvul.com/blog/hello/".into()) }
    );
    // Progress was saved after each blob, then for the commit and the move.
    assert!(sink.0.lock().unwrap().len() >= 5);
}

#[tokio::test]
async fn branch_moved_during_publishing_is_rebuilt_on_the_new_head() {
    let (gh, repo) = github().await;
    repo.lock().unwrap().race = true;
    let http = http_client();
    let (mut cx, _) =
        cx(&http, json!({}), content("Text", vec![], json!({"title": "Hello", "date": "2027-01-15"})));
    let out = GitSite::new(&gh.base).publish(&mut cx).await.unwrap();
    let g = repo.lock().unwrap();
    let patches = gh.calls("PATCH", &format!("{REPO}/git/refs/heads/main"));
    assert_eq!(patches.len(), 2);
    assert!(patches.iter().all(|p| p.json()["force"] == false), "never forced");
    let (_, parent, _) = &g.commits[&g.head];
    assert_eq!(parent, "c-other", "rebuilt on top of the other commit");
    assert!(g.files.contains_key("content/blog/someone-else.md"), "the other commit is kept");
    assert!(g.files.contains_key("content/blog/hello.md"));
    // The blob was not sent twice.
    assert_eq!(gh.calls("POST", &format!("{REPO}/git/blobs")).len(), 1);
    assert!(matches!(out, Outcome::Published { ref id, .. } if id == &g.head));
}

#[tokio::test]
async fn a_retry_after_the_branch_moved_does_not_commit_again() {
    let (gh, repo) = github().await;
    let http = http_client();
    let c = GitSite::new(&gh.base);
    let options = json!({"title": "Hello", "date": "2027-01-15"});
    let (mut first, _) = cx(&http, json!({}), content("Text", vec![], options.clone()));
    c.publish(&mut first).await.unwrap();
    let head = repo.lock().unwrap().head.clone();
    // The answer to the move was lost: progress has the blob and the commit but not the move.
    let mut progress = first.progress.clone();
    progress.as_object_mut().unwrap().remove("published");
    assert!(!c.nothing_sent(&progress), "a commit was made, so a restart must not assume nothing was sent");
    let (mut again, _) = cx(&http, json!({}), content("Text", vec![], options));
    again.progress = progress;
    let out = c.publish(&mut again).await.unwrap();
    assert!(matches!(out, Outcome::Published { ref id, .. } if id == &head));
    assert_eq!(gh.calls("POST", &format!("{REPO}/git/commits")).len(), 1);
    assert!(c.nothing_sent(&json!({"blobs": {"content/blog/hello.md": "b1"}})), "blobs alone are invisible");
}

#[tokio::test]
async fn video_above_the_sites_limit_fails_validation_with_both_sizes() {
    let (gh, _repo) = github().await;
    let dir = tempfile::tempdir().unwrap();
    let mut vid = file(dir.path(), "talk.mp4", MediaKind::Video, "video/mp4", b"v");
    vid.size = 60 * MB;
    let http = http_client();
    let account = view(Layout::defaults(None).to_value());
    let sec = secret();
    let vcx = ValidateCx { http: &http, account: &account, secret: Some(&sec) };
    let ps = GitSite::new(&gh.base)
        .validate(&vcx, &content("x", vec![vid], json!({"title": "Talk", "date": "2027-01-15"})))
        .await;
    let p = ps.iter().find(|p| p.code == "media_too_large").expect("too large");
    assert!(p.message.contains("60.0 MB") && p.message.contains("25 MB"), "{}", p.message);
    assert_eq!(p.path.as_deref(), Some("parts[0].media[0]"));
}

#[tokio::test]
async fn slug_already_used_fails_validation_and_publishing() {
    let (gh, repo) = github().await;
    repo.lock().unwrap().files.insert("content/blog/hello.md".into(), "b-old".into());
    let http = http_client();
    let account = view(json!({}));
    let sec = secret();
    let vcx = ValidateCx { http: &http, account: &account, secret: Some(&sec) };
    let c = GitSite::new(&gh.base);
    let ps = c.validate(&vcx, &content("x", vec![], json!({"title": "Hello", "date": "2027-01-15"}))).await;
    let p = ps.iter().find(|p| p.code == "article_exists").expect("exists");
    assert_eq!(p.path.as_deref(), Some("options.slug"));
    let hint = p.hint.as_ref().unwrap();
    assert!(hint.contains("slug") && hint.contains("update"), "{hint}");

    let (mut pcx, _) =
        cx(&http, json!({}), content("x", vec![], json!({"title": "Hello", "date": "2027-01-15"})));
    let e = c.publish(&mut pcx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Invalid);
    assert!(gh.calls("PATCH", &format!("{REPO}/git/refs/heads/main")).is_empty());
}

#[tokio::test]
async fn an_update_replaces_the_existing_article_in_one_commit() {
    let (gh, repo) = github().await;
    repo.lock().unwrap().files.insert("content/blog/hello.md".into(), "b-old".into());
    let http = http_client();
    let options = json!({"title": "Hello", "date": "2027-01-15", "update": true});
    let account = view(json!({}));
    let sec = secret();
    let vcx = ValidateCx { http: &http, account: &account, secret: Some(&sec) };
    let c = GitSite::new(&gh.base);
    assert!(c.validate(&vcx, &content("new text", vec![], options.clone())).await.is_empty());
    let (mut pcx, _) = cx(&http, json!({}), content("new text", vec![], options));
    c.publish(&mut pcx).await.unwrap();
    let g = repo.lock().unwrap();
    assert_eq!(gh.calls("POST", &format!("{REPO}/git/commits")).len(), 1);
    assert_ne!(g.files["content/blog/hello.md"], "b-old");
    assert!(
        String::from_utf8(g.blobs[&g.files["content/blog/hello.md"]].clone()).unwrap().ends_with("new text")
    );
}

#[tokio::test]
async fn rate_limit_is_temporary() {
    let gh = Standin::start().await;
    gh.on("GET", &format!("{REPO}/git/ref/heads/main"), |_: &Recorded| {
        Reply::json(403, json!({"message": "API rate limit exceeded"})).header("x-ratelimit-remaining", "0")
    });
    gh.on("POST", &format!("{REPO}/git/blobs"), |_| Reply::json(201, json!({"sha": "b1"})));
    let http = http_client();
    let (mut pcx, _) =
        cx(&http, json!({}), content("x", vec![], json!({"title": "Hello", "date": "2027-01-15"})));
    let e = GitSite::new(&gh.base).publish(&mut pcx).await.unwrap_err();
    assert_eq!(e.class, ErrorClass::Temporary, "{e}");
    assert!(e.retry_after.is_some());
}

#[test]
fn insert_gives_a_video_element_at_the_public_address() {
    let dir = tempfile::tempdir().unwrap();
    let vid = file(dir.path(), "demo.mp4", MediaKind::Video, "video/mp4", b"v");
    let img = file(dir.path(), "cover.webp", MediaKind::Image, "image/webp", b"i");
    let s = GitSite::default()
        .insert_snippets(&view(json!({})), &content("", vec![vid, img], json!({"title": "Hello"})));
    assert_eq!(s[0].address, "/static/video/hello-demo.mp4");
    assert!(
        s[0].text.starts_with("<video controls")
            && s[0].text.contains("src=\"/static/video/hello-demo.mp4\""),
        "{}",
        s[0].text
    );
    assert_eq!(s[1].text, "![A cup on a shelf](/static/images/hello-cover.webp)");
}

#[test]
fn attached_image_left_out_of_the_text_is_added_at_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let img = file(dir.path(), "chart.png", MediaKind::Image, "image/png", b"i");
    let a = build(
        &Layout::defaults(None),
        &content("Body.", vec![img], json!({"title": "Hello", "date": "2027-01-15"})),
    )
    .unwrap();
    assert!(a.body.ends_with("Body.\n\n![A cup on a shelf](/static/images/hello-chart.png)\n"), "{}", a.body);
}

#[test]
fn inserted_and_cover_files_are_not_added_twice() {
    let dir = tempfile::tempdir().unwrap();
    let cover = file(dir.path(), "cover.webp", MediaKind::Image, "image/webp", b"c");
    let inline = file(dir.path(), "chart.png", MediaKind::Image, "image/png", b"i");
    let vid = file(dir.path(), "demo.mp4", MediaKind::Video, "video/mp4", b"v");
    let text = "Intro.\n\n![Chart](/static/images/hello-chart.png)\n\nMore.";
    let a = build(
        &Layout::defaults(None),
        &content(
            text,
            vec![cover, inline, vid],
            json!({"title": "Hello", "date": "2027-01-15", "cover": "cover.webp"}),
        ),
    )
    .unwrap();
    assert_eq!(a.body.matches("hello-chart.png").count(), 1, "{}", a.body);
    assert_eq!(a.body.matches("hello-cover.webp").count(), 1, "{}", a.body);
    assert!(a.body.ends_with("More.\n\n<video controls playsinline preload=\"metadata\" src=\"/static/video/hello-demo.mp4\" aria-label=\"A cup on a shelf\"></video>\n"), "{}", a.body);
}
