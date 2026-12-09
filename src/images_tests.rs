use std::collections::HashMap;
use std::time::Duration;

use base64::Engine;
use serde_json::json;

use super::*;
use crate::config::Config;
use crate::connectors::Registry;
use crate::core::time::ManualClock;
use crate::testing::{Reply, Standin};

/// An instance whose image APIs point at `api` and whose commands are looked for only in `bin`.
fn app_with(dir: &Path, api: &str, bin: &Path) -> Arc<App> {
    let vars = HashMap::from([
        ("SENDCAST_DATA_DIR".to_string(), dir.join("data").display().to_string()),
        ("SENDCAST_OPENAI_URL".to_string(), api.to_string()),
        ("SENDCAST_GOOGLE_AI_URL".to_string(), api.to_string()),
    ]);
    let app = App::open_with(
        Config::from_map(&vars).unwrap(),
        Registry::with(vec![]),
        Arc::new(ManualClock::at(crate::testing::T0)),
    )
    .unwrap();
    app.images.set_search_dirs(vec![bin.to_path_buf()]);
    app.images.set_skill_dirs(vec![dir.join("skills")]);
    app
}

fn setup(api: &str) -> (Arc<App>, tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let bin = d.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    (app_with(d.path(), api, &bin), d, bin)
}

fn png_b64(w: u32, h: u32) -> String {
    base64::engine::general_purpose::STANDARD.encode(crate::media::tests::sample_png(w, h))
}

/// An executable shell script named `name` in `bin`.
fn script(bin: &Path, name: &str, body: &str) -> PathBuf {
    let p = bin.join(name);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    p
}

fn set_key(app: &App, provider: &str, key: &str) -> Vec<ProviderInfo> {
    set(app, &SetProvider { provider: provider.into(), api_key: Some(key.into()), ..Default::default() })
        .unwrap()
}

fn get(list: &[ProviderInfo], p: Provider) -> &ProviderInfo {
    list.iter().find(|i| i.provider == p).unwrap()
}

fn ask(prompt: &str) -> Generate {
    Generate { prompt: prompt.into(), ..Default::default() }
}

// ---- providers

#[tokio::test]
async fn four_providers_none_ready_on_a_new_instance() {
    let (app, _d, _bin) = setup("http://127.0.0.1:9");
    let all = list(&app).unwrap();
    let ids: Vec<&str> = all.iter().map(|i| i.provider.id()).collect();
    assert_eq!(ids, ["openai", "google", "codex", "agy"]);
    assert!(all.iter().all(|i| !i.ready && !i.default));
    assert_eq!(get(&all, Provider::Openai).kind, ProviderKind::Key);
    assert_eq!(get(&all, Provider::Agy).kind, ProviderKind::Command);
    assert!(get(&all, Provider::Codex).note.as_deref().unwrap().contains("not found"));
}

#[tokio::test]
async fn a_key_is_sealed_and_only_its_last_four_characters_are_shown() {
    let (app, _d, _bin) = setup("http://127.0.0.1:9");
    let all = set_key(&app, "openai", "  sk-test-abcd1234 ");
    let o = get(&all, Provider::Openai);
    assert!(o.ready && o.default, "the only ready provider is the default");
    assert_eq!(o.key_hint.as_deref(), Some("1234"));
    assert!(!serde_json::to_string(&all).unwrap().contains("sk-test"), "the key is never listed");
    let stored: Vec<u8> = app
        .store
        .read(|c| {
            Ok(c.query_row("SELECT secret FROM image_providers WHERE provider = 'openai'", [], |r| r.get(0))?)
        })
        .unwrap();
    assert!(!String::from_utf8_lossy(&stored).contains("sk-test"), "stored sealed");
    assert_eq!(key_of(&app, Provider::Openai).unwrap().as_deref(), Some("sk-test-abcd1234"));

    let all = remove(&app, "openai").unwrap();
    assert!(!get(&all, Provider::Openai).ready);
    assert!(key_of(&app, Provider::Openai).unwrap().is_none());
}

#[tokio::test]
async fn wrong_inputs_name_the_field() {
    let (app, _d, _bin) = setup("http://127.0.0.1:9");
    let e = set(&app, &SetProvider { provider: "midjourney".into(), ..Default::default() }).unwrap_err();
    assert_eq!(e.errors[0].code, "unknown_image_provider");
    let e =
        set(&app, &SetProvider { provider: "codex".into(), api_key: Some("x".into()), ..Default::default() })
            .unwrap_err();
    assert_eq!(e.errors[0].path.as_deref(), Some("api_key"));
    let e = set(
        &app,
        &SetProvider { provider: "google".into(), api_key: Some(" ".into()), ..Default::default() },
    )
    .unwrap_err();
    assert_eq!(e.errors[0].code, "missing_input");
    let e = set(
        &app,
        &SetProvider { provider: "agy".into(), command: Some("/nowhere/agy".into()), ..Default::default() },
    )
    .unwrap_err();
    assert_eq!(e.errors[0].code, "command_not_found");
    assert_eq!(e.errors[0].path.as_deref(), Some("command"));
    assert!(e.errors[0].message.contains("/nowhere/agy"));
    // Only the CLI itself may be named, never another program.
    let e = set(
        &app,
        &SetProvider { provider: "agy".into(), command: Some("/bin/sh".into()), ..Default::default() },
    )
    .unwrap_err();
    assert_eq!(e.errors[0].path.as_deref(), Some("command"));
    assert!(e.errors[0].message.contains("named `agy`"));
}

#[tokio::test]
async fn a_cli_is_found_or_given_by_path() {
    let (app, d, bin) = setup("http://127.0.0.1:9");
    let found = script(&bin, "codex", "exit 0");
    let all = list(&app).unwrap();
    let c = get(&all, Provider::Codex);
    assert!(c.ready && !c.command_given);
    assert_eq!(c.command.as_deref(), Some(found.to_str().unwrap()));

    let elsewhere = d.path().join("tools");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let agy = script(&elsewhere, "agy", "exit 0");
    let all = set(
        &app,
        &SetProvider {
            provider: "agy".into(),
            command: Some(agy.display().to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let a = get(&all, Provider::Agy);
    assert!(a.ready && a.command_given);
    // An empty path looks for it again (and does not find it in `bin`).
    let all = set(
        &app,
        &SetProvider { provider: "agy".into(), command: Some(String::new()), ..Default::default() },
    )
    .unwrap();
    assert!(!get(&all, Provider::Agy).ready);
}

#[tokio::test]
async fn default_is_chosen_or_the_first_ready_and_must_be_ready() {
    let (app, _d, bin) = setup("http://127.0.0.1:9");
    let e = generate(app.clone(), ask("A cat")).await.unwrap_err();
    assert_eq!(e.errors[0].code, "no_image_provider");
    assert!(e.errors[0].hint.as_ref().unwrap().contains("set-image-provider"));

    let e = set(&app, &SetProvider { provider: "agy".into(), default: Some(true), ..Default::default() })
        .unwrap_err();
    assert_eq!(e.errors[0].code, "provider_not_ready");

    script(&bin, "codex", "exit 0");
    assert!(get(&list(&app).unwrap(), Provider::Codex).default, "the only ready one");
    set_key(&app, "google", "AIza-test-9c1d");
    assert!(get(&list(&app).unwrap(), Provider::Codex).default, "a new key does not move the default");
    let all =
        set(&app, &SetProvider { provider: "google".into(), default: Some(true), ..Default::default() })
            .unwrap();
    assert!(get(&all, Provider::Google).default);
    let all = set(&app, &SetProvider { provider: "codex".into(), default: Some(true), ..Default::default() })
        .unwrap();
    assert!(get(&all, Provider::Codex).default && !get(&all, Provider::Google).default);
    assert_eq!(all.iter().filter(|i| i.default).count(), 1);
}

#[test]
fn file_names_come_from_the_prompt() {
    assert_eq!(file_name("Paper planes over a teal sea, flat"), "paper-planes-over-a-teal.png");
    assert_eq!(file_name("!!!"), "generated-image.png");
}

// ---- key providers

#[tokio::test]
async fn openai_makes_a_wide_png_and_stores_it() {
    let api = Standin::start().await;
    let b64 = png_b64(1536, 1024);
    api.on("POST", "/v1/images/generations", move |_| Reply::ok(json!({"data": [{"b64_json": b64}]})));
    let (app, _d, _bin) = setup(&api.base);
    set_key(&app, "openai", "sk-test-abcd1234");
    let job = generate(
        app.clone(),
        Generate {
            prompt: "Paper planes over a teal sea".into(),
            alt: Some("Paper planes".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(job.state, JobState::Done, "{job:?}");
    let m = job.media.unwrap();
    assert_eq!(m.mime, "image/png");
    assert!(m.width.unwrap() > m.height.unwrap());
    assert_eq!(m.name, "paper-planes-over-a-teal.png");
    assert_eq!(m.alt.as_deref(), Some("Paper planes"));
    let call = &api.calls("POST", "/v1/images/generations")[0];
    assert_eq!(call.json()["size"], "1536x1024");
    assert_eq!(call.json()["model"], DEFAULT_OPENAI_MODEL);
    assert_eq!(call.json()["prompt"], "Paper planes over a teal sea");
    assert_eq!(call.headers.get("authorization").unwrap(), "Bearer sk-test-abcd1234");
}

#[tokio::test]
async fn openai_errors_are_named_and_never_carry_the_key() {
    let api = Standin::start().await;
    api.on_seq(
        "POST",
        "/v1/images/generations",
        vec![
            Reply::json(401, json!({"error": {"message": "Incorrect API key provided: sk-test-abcd1234"}})),
            Reply::json(429, json!({"error": {"message": "You exceeded your current quota"}})),
            Reply::json(400, json!({"error": {"message": "Your request was rejected by the safety system"}})),
        ],
    );
    let (app, _d, _bin) = setup(&api.base);
    set_key(&app, "openai", "sk-test-abcd1234");
    let job = generate(app.clone(), ask("A cat")).await.unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert_eq!(job.errors[0].code, "image_key_refused");
    assert!(!job.errors[0].message.contains("sk-test-abcd1234"), "{}", job.errors[0].message);
    assert!(job.errors[0].hint.as_ref().unwrap().contains("Settings"));
    let job = generate(app.clone(), ask("A cat")).await.unwrap();
    assert_eq!(job.errors[0].code, "image_rate_limited");
    let job = generate(app.clone(), ask("A cat")).await.unwrap();
    assert_eq!(job.errors[0].code, "image_prompt_refused");
}

#[tokio::test]
async fn google_makes_an_image_with_the_aspect_ratio() {
    let api = Standin::start().await;
    let b64 = png_b64(1024, 1024);
    api.on("POST", "/v1beta/models/{}", move |_| {
        Reply::ok(json!({"candidates": [{"content": {"parts": [{"text": "Here"}, {"inlineData": {"mimeType": "image/png", "data": b64}}]}}]}))
    });
    let (app, _d, _bin) = setup(&api.base);
    set_key(&app, "google", "AIza-test-9c1d");
    let job = generate(
        app.clone(),
        Generate { prompt: "A red guitar".into(), shape: Some(Shape::Square), ..Default::default() },
    )
    .await
    .unwrap();
    assert_eq!(job.state, JobState::Done, "{job:?}");
    let call = &api.calls("POST", "/v1beta/models/{}")[0];
    assert_eq!(call.path, format!("/v1beta/models/{DEFAULT_GOOGLE_MODEL}:generateContent"));
    assert_eq!(call.json()["generationConfig"]["imageConfig"]["aspectRatio"], "1:1");
    assert_eq!(call.headers.get("x-goog-api-key").unwrap(), "AIza-test-9c1d");
}

#[tokio::test]
async fn empty_prompt_calls_no_provider() {
    let api = Standin::start().await;
    let (app, _d, _bin) = setup(&api.base);
    set_key(&app, "openai", "sk-test-abcd1234");
    let e = generate(app.clone(), ask("   ")).await.unwrap_err();
    assert_eq!(e.errors[0].path.as_deref(), Some("prompt"));
    assert!(api.requests().is_empty());
}

// ---- command providers

const MAKE_PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAQAAAADCAIAAAA7ljmRAAAAEklEQVR4nGP4z8DAwMDAwMAAAA4AAf8Ijj8AAAAASUVORK5CYII=";

#[tokio::test]
async fn codex_writes_an_image_in_its_own_folder_which_is_removed() {
    let (app, d, bin) = setup("http://127.0.0.1:9");
    let args = d.path().join("args.txt");
    script(
        &bin,
        "codex",
        &format!(
            "printf '%s\\n' \"$@\" > '{}'\npwd >> '{}'\necho '{MAKE_PNG}' | base64 --decode > image.png\necho image.png",
            args.display(),
            args.display()
        ),
    );
    let job = generate(app.clone(), ask("Paper planes")).await.unwrap();
    assert_eq!(job.state, JobState::Done, "{job:?}");
    assert_eq!(job.provider, Provider::Codex);
    let seen = std::fs::read_to_string(&args).unwrap();
    assert!(seen.starts_with("exec\n--skip-git-repo-check\n"), "{seen}");
    assert!(seen.contains("The image: Paper planes"));
    let tmp = app.config.data_dir.join("tmp");
    let left: Vec<_> =
        std::fs::read_dir(&tmp).map(|r| r.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
    assert!(left.iter().all(|n| !n.to_string_lossy().starts_with("imagegen")), "{left:?}");
    assert!(seen.contains("/tmp/imagegen_"), "ran in its own folder: {seen}");
}

#[tokio::test]
async fn a_command_without_an_image_reports_what_it_said() {
    let (app, _d, bin) = setup("http://127.0.0.1:9");
    script(
        &bin,
        "agy",
        "echo 'Generating image...'\necho 'Image generation failed: HTTP 500 Internal error'",
    );
    let job = generate(app.clone(), ask("A cat")).await.unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert_eq!(job.errors[0].code, "no_image");
    assert!(job.errors[0].message.contains("HTTP 500"), "{}", job.errors[0].message);

    script(&bin, "agy", "echo 'Error: not logged in. Run agy to sign in.' >&2\nexit 1");
    let job = generate(app.clone(), ask("A cat")).await.unwrap();
    assert_eq!(job.errors[0].code, "image_not_signed_in");
}

#[tokio::test]
async fn agy_gets_the_prompt_right_after_p() {
    let (app, d, bin) = setup("http://127.0.0.1:9");
    let args = d.path().join("args.txt");
    script(
        &bin,
        "agy",
        &format!(
            "printf '%s\\n' \"$@\" > '{}'\necho '{MAKE_PNG}' | base64 --decode > out.png",
            args.display()
        ),
    );
    let job = generate(app.clone(), ask("A cat")).await.unwrap();
    assert_eq!(job.state, JobState::Done, "{job:?}");
    let seen = std::fs::read_to_string(&args).unwrap();
    let lines: Vec<&str> = seen.lines().collect();
    let p = lines.iter().position(|l| *l == "-p").unwrap();
    assert!(lines[p + 1].starts_with("Generate one image"), "{seen}");
}

/// A codex skill folder `skills/<name>/SKILL.md` under `d`.
fn skill(d: &Path, name: &str, description: &str) {
    let dir = d.join("skills").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: \"{name}\"\ndescription: \"{description}\"\n---\n\n# {name}\n"),
    )
    .unwrap();
}

#[tokio::test]
async fn codex_lists_its_skills_and_is_told_to_use_the_chosen_one() {
    let (app, d, bin) = setup("http://127.0.0.1:9");
    skill(d.path(), "imagegen", "Generate or edit raster images.");
    skill(d.path(), "blog-covers", "Covers in my blog's style.");
    std::fs::create_dir_all(d.path().join("skills/not-a-skill")).unwrap();
    let args = d.path().join("args.txt");
    script(
        &bin,
        "codex",
        &format!(
            "printf '%s\\n' \"$@\" > '{}'\necho '{MAKE_PNG}' | base64 --decode > image.png",
            args.display()
        ),
    );
    let all = list(&app).unwrap();
    let names: Vec<&str> = get(&all, Provider::Codex).skills.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["blog-covers", "imagegen"]);
    assert_eq!(get(&all, Provider::Codex).skills[1].description, "Generate or edit raster images.");

    let job = generate(app.clone(), Generate { skill: Some("blog-covers".into()), ..ask("Paper planes") })
        .await
        .unwrap();
    assert_eq!(job.state, JobState::Done, "{job:?}");
    assert_eq!(job.skill.as_deref(), Some("blog-covers"));
    let seen = std::fs::read_to_string(&args).unwrap();
    assert!(seen.contains("Use the $blog-covers skill to generate one image"), "{seen}");
    assert!(seen.contains("The image: Paper planes"), "{seen}");
}

#[tokio::test]
async fn a_skill_must_be_one_of_codex() {
    let (app, d, bin) = setup("http://127.0.0.1:9");
    skill(d.path(), "imagegen", "Images.");
    script(&bin, "codex", "true");
    script(&bin, "agy", "true");
    let e = generate(app.clone(), Generate { skill: Some("nope".into()), ..ask("A cat") }).await.unwrap_err();
    assert_eq!(e.errors[0].code, "unknown_skill");
    assert_eq!(e.errors[0].path.as_deref(), Some("skill"));
    let e = generate(
        app.clone(),
        Generate { skill: Some("imagegen".into()), provider: Some("agy".into()), ..ask("A cat") },
    )
    .await
    .unwrap_err();
    assert_eq!(e.errors[0].path.as_deref(), Some("skill"));
    assert!(e.errors[0].message.contains("agy does not use skills"), "{}", e.errors[0].message);
}

#[cfg(unix)]
#[tokio::test]
async fn a_hanging_command_is_stopped_at_its_limit() {
    let (app, d, bin) = setup("http://127.0.0.1:9");
    app.images.set_limits(Duration::from_secs(5), Duration::from_secs(3));
    let pid = d.path().join("pid");
    script(&bin, "codex", &format!("echo $$ > '{}'\nsleep 30", pid.display()));
    let job = generate(app.clone(), ask("A cat")).await.unwrap();
    assert_eq!(job.errors[0].code, "image_timeout");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let pid = std::fs::read_to_string(&pid).unwrap();
    let alive = std::process::Command::new("kill").args(["-0", pid.trim()]).status().unwrap().success();
    assert!(!alive, "the command was stopped");
}

// ---- jobs

#[tokio::test]
async fn a_job_can_be_polled_and_a_second_one_waits_its_turn() {
    let (app, _d, bin) = setup("http://127.0.0.1:9");
    script(&bin, "codex", &format!("sleep 1\necho '{MAKE_PNG}' | base64 --decode > image.png"));
    let job =
        generate(app.clone(), Generate { prompt: "A cat".into(), wait: Some(false), ..Default::default() })
            .await
            .unwrap();
    assert_eq!(job.state, JobState::Running);
    assert!(job.typical.contains("1 to 2 minutes"));

    let e = generate(app.clone(), ask("A dog")).await.unwrap_err();
    assert_eq!(e.errors[0].code, "image_busy");
    assert!(e.errors[0].message.contains(&job.id));

    let mut last = job.clone();
    for _ in 0..100 {
        last = app.images.get(&job.id).unwrap();
        if last.state != JobState::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(last.state, JobState::Done, "{last:?}");
    assert!(last.media.is_some());
    // The permit is free again.
    let next = generate(app.clone(), ask("A dog")).await.unwrap();
    assert_eq!(next.state, JobState::Done);

    let e = app.images.get("img_nope").unwrap_err();
    assert_eq!(e.kind, ErrorKind::NotFound);
}

#[tokio::test]
async fn a_waited_failure_is_an_error_of_the_operation() {
    let (app, _d, bin) = setup("http://127.0.0.1:9");
    script(&bin, "agy", "echo 'Image generation failed: HTTP 500'");
    let e = crate::ops::call(app.clone(), "generate-image", json!({"prompt": "A cat"})).await.unwrap_err();
    assert_eq!(e.errors[0].code, "no_image");
    // Returned at once, the same failure is read from the job.
    let job = crate::ops::call(app.clone(), "generate-image", json!({"prompt": "A cat", "wait": false}))
        .await
        .unwrap();
    let id = job["id"].as_str().unwrap().to_string();
    for _ in 0..100 {
        let j = crate::ops::call(app.clone(), "get-image-job", json!({"job_id": id})).await.unwrap();
        if j["state"] != "running" {
            assert_eq!(j["state"], "failed");
            assert_eq!(j["errors"][0]["code"], "no_image");
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the job did not end");
}
