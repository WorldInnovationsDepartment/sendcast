# Adding a connector

A connector teaches Sendcast to publish to one platform. It is one Rust type that implements the `Connector` trait, listed once in `BUILTIN` in `src/connectors/mod.rs`. Nothing else changes when you add one: validation, the composer's fields, the API description and the CLI help are all read from the connector's declaration.

Every code sample on this page is compiled and run as a test (`cargo test --doc`), so it matches the code.

## The parts of a connector

| Part | What it is | Who uses it |
|---|---|---|
| `descriptor()` | The declaration: name, login kind, text and media limits, thread support, an options schema, what limits the person, setup steps, verification label, references and hosts | Validation, composer, the connection screen, `list-connectors`, CLI help |
| Login | `authorize_url` and `complete_login` for a browser login, or `connect_credentials` for entered credentials | The connect screen and `connect-account` |
| `refresh` and `check` | Renew access, and confirm it still works | The scheduler before expiry, `check-account` |
| `count`, `normalise_options`, `validate` | Platform rules the declaration cannot express | `validate-post` and every save |
| `warnings` | Notes that do not block saving (a platform that shows links as plain text) | The composer, next to the target |
| `choices` | The values of an option that come from the platform for one account | The composer's lists, `list-option-values`, validation |
| `publish` and `poll` | The publishing steps, saving progress after each one | The scheduler |
| `nothing_sent`, `published_partly` | Reading saved progress after a restart | Start-up recovery |

Two rules hold for every connector:

1. **Never publish twice.** Save progress (`cx.save_progress`) right after each step that changes the platform: an upload, a post, a commit. When a retry or a restart calls `publish` again, skip every step the progress says is done.
2. **Classify every error.** Return a `ConnectorError` with one of four classes. The scheduler decides what to do from the class alone.

| Class | Meaning | What the scheduler does |
|---|---|---|
| `Temporary` | Rate limit, server error, timeout | Retries with growing waits (30 s, 1 min, 2 min…; 5 attempts) |
| `Invalid` | The platform refused this content | Marks the target `failed` with the platform's reason |
| `Credentials` | Access is refused or expired | Refreshes once and repeats; if that fails, the account needs reconnecting |
| `Unknown` | The outcome cannot be known (the request may have arrived) | Marks the target `needs_attention`, never retries on its own |

`ConnectorError::from_status` maps an HTTP status to a class (401 is `Credentials`, 408, 429 and 5xx are `Temporary`, other 4xx are `Invalid`), and `send_json` sends a request and does that mapping for you. If you send a request yourself, read the answer with `errors::read_text`, which stops at 4 MB, and put a network error into words with `errors::plain`, which leaves the address out. The shared HTTP client follows a redirect only on the same server. Check an address the person enters with `check_server`:

```rust
use sendcast::connectors::{ConnectorError, ErrorClass};

let e = ConnectorError::from_status("Notes", 429, "slow down", Some(60));
assert_eq!(e.class, ErrorClass::Temporary);
let e = ConnectorError::from_status("Notes", 422, r#"{"error":"title is required"}"#, None);
assert_eq!(e.class, ErrorClass::Invalid);
let e = ConnectorError::from_status("Notes", 401, "", None);
assert_eq!(e.class, ErrorClass::Credentials);
```

## The worked example: the fake connector

`src/connectors/fake.rs` publishes to a made-up platform that the tests start on a local port (`testing::fake_platform`). It uses every part of the contract, so read it next to this page:

1. **Declaration.** `FakeOptions` is an ordinary serde type; `options_schema::<FakeOptions>()` turns it into the JSON Schema that becomes the composer's option fields and the CLI's allowed values. Its doc comments become the field descriptions.
2. **Browser login.** `authorize_url` builds the platform's authorize address with the state and PKCE challenge Sendcast gives it; `complete_login` exchanges the code and looks up the account. Sendcast stores the state, checks it on return and seals the tokens; the connector never sees a database.
3. **Refresh.** `refresh` returns `Ok(None)` when no refresh token was issued, which makes the account show "reconnect soon" before it expires. A refused refresh is reported as `Credentials`.
4. **Publish.** Uploads every file not uploaded yet, saving the remote id after each one; when the platform says a file is processing it returns `Outcome::Processing` and Sendcast calls `poll` later. Then it publishes each thread part not published yet, as a reply to the previous one, saving after each part.
5. **Recovery.** `nothing_sent` is true while progress holds no upload and no part, so a target interrupted before its first request is safely scheduled again. `published_partly` is true once a part is public, so an interrupted thread becomes `partial` and a retry continues from the next part.

The declaration can be read like any other value:

```rust
use sendcast::connectors::{Connector, LoginKind};
use sendcast::connectors::fake::Fake;

let d = Fake::new("http://127.0.0.1:9").descriptor();
assert_eq!(d.login, LoginKind::Oauth);
assert_eq!(d.text.max, 200);
assert_eq!(d.thread.as_ref().map(|t| t.max_parts), Some(3));
// The options type became a schema: `visibility` with its allowed values, and `board`, whose
// values come from the platform for each account.
assert_eq!(d.option_names(), vec!["board".to_string(), "visibility".to_string()]);
assert_eq!(d.choice_options(), vec![("board".to_string(), "boards".to_string())]);
// Every required part of the declaration is present.
assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
```

## Writing a new connector, step by step

The example below is a complete connector for a small notes service: a person enters the address of their service and a token, and each post becomes a note. It has a credentials login, a connection check, a `title` option, and a publish step that saves its progress. The last part runs it against a stand-in server, the same way the built-in connectors are tested.

```rust
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sendcast::connectors::errors::send_json;
use sendcast::connectors::*;
use sendcast::media::MediaKind;

// 1. The options a target accepts. Doc comments become field descriptions.
#[derive(Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotesOptions {
    /// The note's title; the first line of the text when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

pub struct Notes;

const NAME: &str = "Notes";

#[async_trait]
impl Connector for Notes {
    // 2. The declaration.
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "notes".into(),
            name: NAME.into(),
            summary: "Publish posts as notes on your own notes service".into(),
            login: LoginKind::Credentials,
            login_fields: vec![
                Field::new("base_url", "Service address", FieldKind::Url, true, "For example https://notes.example.com"),
                Field::new("token", "Access token", FieldKind::Secret, true, "Create one under Settings → Tokens"),
            ],
            oauth: None,
            text: TextRules { max: 10_000, counting: Counting::Chars, required: true },
            media: MediaRules {
                kinds: vec![],
                max_images: 0,
                max_videos: 0,
                mix: false,
                max_image_bytes: 0,
                max_video_bytes: 0,
                max_video_secs: None,
                image_types: vec![],
                video_types: vec![],
                max_documents: 0,
                max_document_bytes: 0,
                documents_mix: false,
                public_links: vec![],
            },
            thread: None,
            processing_timeout_secs: 60,
            options_schema: options_schema::<NotesOptions>(),
            account_settings: vec![],
            before_you_start: vec!["Nothing limits this connector.".into()],
            setup_steps: vec!["Create an access token with permission to write notes.".into()],
            app_family: None,
            choose_accounts: false,
            guide: "docs/connectors/notes.md".into(),
            verification: Verification::Unverified,
            references: vec!["none: a made-up service for this example".into()],
            hosts: vec![ENTERED_ADDRESS.into()],
        }
    }

    // 3. Login: check what was entered against the service before anything is saved.
    async fn connect_credentials(&self, http: &reqwest::Client, fields: &Value) -> Result<Vec<NewAccount>, ConnectorError> {
        let base = fields["base_url"].as_str().unwrap_or_default().trim_end_matches('/').to_string();
        let token = fields["token"].as_str().unwrap_or_default();
        let me = send_json(NAME, http.get(format!("{base}/api/me")).bearer_auth(token)).await?;
        Ok(vec![NewAccount {
            external_id: me["id"].as_str().unwrap_or_default().into(),
            name: me["name"].as_str().unwrap_or("Notes").into(),
            handle: None,
            picture: None,
            // Sealed by Sendcast; returned to `check` and `publish` only.
            secret: json!({"base_url": base, "access_token": token}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }])
    }

    // 4. Confirm access still works.
    async fn check(&self, http: &reqwest::Client, _account: &AccountView, secret: &Value) -> Result<(), ConnectorError> {
        let base = secret["base_url"].as_str().unwrap_or_default();
        let token = secret["access_token"].as_str().unwrap_or_default();
        send_json(NAME, http.get(format!("{base}/api/me")).bearer_auth(token)).await.map(|_| ())
    }

    // 5. Publish: skip what progress says is done, save right after each step.
    async fn publish(&self, cx: &mut PublishCx) -> Result<Outcome, ConnectorError> {
        if let (Some(id), Some(url)) = (cx.progress["note_id"].as_str(), cx.progress["url"].as_str()) {
            return Ok(Outcome::Published { id: id.into(), url: Some(url.into()) });
        }
        let base = cx.secret["base_url"].as_str().unwrap_or_default().to_string();
        let text = &cx.content.parts[0].text;
        let title = cx.content.options["title"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| text.lines().next().unwrap_or_default().to_string());
        let note = send_json(
            NAME,
            cx.http.post(format!("{base}/api/notes")).header("authorization", cx.bearer()?).json(&json!({"title": title, "body": text})),
        )
        .await?;
        let id = note["id"].as_str().unwrap_or_default().to_string();
        let url = note["url"].as_str().unwrap_or_default().to_string();
        cx.save_progress(json!({"note_id": id, "url": url}))?;
        Ok(Outcome::Published { id, url: Some(url) })
    }
}

// 6. Test against a stand-in server: no network, no real account.
# struct NoSink;
# impl ProgressSink for NoSink {
#     fn save(&self, _: &Value) -> Result<(), ConnectorError> { Ok(()) }
# }
fn main() {
    use sendcast::testing::{Reply, Standin};
    use std::sync::Arc;

    let d = Notes.descriptor();
    assert!(d.missing_parts().is_empty(), "{:?}", d.missing_parts());
    assert!(MediaKind::Image != MediaKind::Video);

    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let site = Standin::start().await;
        site.on("GET", "/api/me", |r| {
            if r.headers.get("authorization").map(String::as_str) == Some("Bearer t0k") {
                Reply::ok(json!({"id": "u1", "name": "My notes"}))
            } else {
                Reply::json(401, json!({"error": "bad token"}))
            }
        });
        site.on("POST", "/api/notes", |r| {
            let title = r.json()["title"].as_str().unwrap_or_default().to_string();
            Reply::ok(json!({"id": "n1", "url": format!("https://notes.example/{title}")}))
        });
        let http = reqwest::Client::new();

        // A wrong token is a credentials error, before anything is saved.
        let e = Notes.connect_credentials(&http, &json!({"base_url": site.base, "token": "nope"})).await.unwrap_err();
        assert_eq!(e.class, ErrorClass::Credentials);

        let accounts = Notes.connect_credentials(&http, &json!({"base_url": site.base, "token": "t0k"})).await.unwrap();
        let acc = &accounts[0];
        let mut cx = PublishCx {
            http: http.clone(),
            account: AccountView { id: "acc_1".into(), external_id: acc.external_id.clone(), name: acc.name.clone(), handle: None, settings: json!({}) },
            secret: acc.secret.clone(),
            app: None,
            content: TargetContent {
                target_id: "tgt_1".into(),
                parts: vec![Part { text: "Hello\nworld".into(), media: vec![] }],
                options: json!({}),
                publish_at: None,
                utc_offset_secs: 0,
            },
            progress: json!({}),
            sink: Arc::new(NoSink),
            links: Default::default(),
        };
        assert!(Notes.nothing_sent(&cx.progress));
        let out = Notes.publish(&mut cx).await.unwrap();
        assert_eq!(out, Outcome::Published { id: "n1".into(), url: Some("https://notes.example/Hello".into()) });

        // Called again (a retry after a crash), it publishes nothing new.
        Notes.publish(&mut cx).await.unwrap();
        assert_eq!(site.calls("POST", "/api/notes").len(), 1);
        assert!(!Notes.nothing_sent(&cx.progress));
    });
}
```

## Values from the platform, account choice and shared apps

Three parts of the declaration cover what many platforms share.

**Options whose values come from the platform.** Boards, subreddits, lists, playlists and communities differ for each account. Mark the option in its type with `#[schemars(extend("x-choices" = "<source>"))]` and implement `choices`, which receives the source, the account's credentials and the target's other options (a subreddit's flairs depend on the subreddit). The composer shows a list, `sendcast list-option-values --account-id … --option …` returns the same `value` and `label` pairs, and validation refuses a value not among them and names the valid ones. When the values cannot be fetched, the typed value is kept with a warning.

When the platform's values are only suggestions, such as the communities an account follows while any community can be posted to, add `"x-choices-open" = true` beside the mark. The composer then offers the values but takes any typed value, validation does not refuse it, and the connector checks the value itself if it can. For an array option, put both marks on the items: `#[schemars(extend("items" = {"type": "string", "x-choices": "tags", "x-choices-open": true}))]`.

```rust
use sendcast::connectors::Connector;
use sendcast::connectors::{lemmy::Lemmy, listmonk::Listmonk};

// Lemmy's communities are suggestions; Listmonk's lists are the only values allowed.
let lemmy = Lemmy.descriptor();
assert_eq!(lemmy.choice_options(), vec![("community".to_string(), "communities".to_string())]);
assert!(lemmy.choices_open("community"));
let listmonk = Listmonk.descriptor();
assert_eq!(listmonk.choice_options(), vec![("lists".to_string(), "lists".to_string())]);
assert!(!listmonk.choices_open("lists"));
```

**Account choice.** When one login can find several accounts (a person's Facebook Pages, YouTube channels or Tumblr blogs), set `choose_accounts: true` and return every account `complete_login` finds. With more than one, Sendcast holds them for 15 minutes, sealed, and shows the choice screen; agents list them with `sendcast list-pending-logins` and save some with `sendcast pick-accounts --pending … --accounts …`. Only the chosen accounts are saved. `testing::Pages` is a stand-in connector that finds several pages.

**Shared apps.** Connectors that use one developer app (Meta's, Google's) set the same `app_family`. The app keys are then saved once for the family, and the keys form names every connector that will use them before they change.

## Media the platform fetches from an address

Some platforms (Instagram, Threads, TikTok photo posts, Google Business Profile) take no upload: they fetch each file from a public https address. For those:

1. List the kinds in `MediaRules.public_links`, for example `vec![MediaKind::Image]`. Validation then refuses such media on the connector's targets while `SENDCAST_PUBLIC_URL` is not https, so `publish` never starts without an address.
2. In `publish`, call `cx.links.url(file)?`. It gives a link that serves only that file, without signing in, for two days (`src/links.rs`).
3. In tests, build the context with `links: MediaLinks::for_tests("https://sendcast.example")` and check that the platform received a link starting with `https://sendcast.example/public/media/`.

## What the declaration says about trust

Three parts of the declaration tell people and reviewers how far to trust a connector:

1. **`verification`.** `Verification::Unverified` for every new connector: it is built from the platform's documentation and the references, and passes its stand-in tests. It becomes `Verification::Verified { date, guide_section }` only when real posts published from a Sendcast instance are recorded in the guide's "First real posts" section. The connection screen shows "Not yet verified in Sendcast" or "Verified", and so do `list-connectors`, the account list and the connectors index.
2. **`references`.** The reference implementations read to confirm the platform's behaviour, each with what was read and when: `"Postiz libraries/nestjs-libraries/src/integrations/social/bluesky.provider.ts (read at <commit>, 2026-12-05)"`. Read them for behaviour only (endpoints, upload order, limits, error bodies); never copy code. With no reference, write one entry starting with `none:` and say why.
3. **`hosts`.** Every platform API host the connector sends requests to, such as `"bsky.social"`. A connector for a platform on an address the person enters (a Mastodon server, a WordPress site) lists `ENTERED_ADDRESS`. `docs/security.md` can list outbound hosts from it, and the ban test reads it.

`before_you_start` lists what can stop or limit the person before they begin: a platform review, an account type, a paid plan, a risk to the account, a behaviour that differs from an ordinary post. The connection screen shows it before the setup steps. When nothing limits the connector, one item says so.

```rust
use sendcast::connectors::{Connector, ENTERED_ADDRESS, Verification};
use sendcast::connectors::fake::Fake;

let d = Fake::new("http://127.0.0.1:9").descriptor();
assert_eq!(d.verification, Verification::Unverified);
assert_eq!(d.verification.badge(), "Not yet verified in Sendcast");
assert_eq!(d.hosts, vec![ENTERED_ADDRESS.to_string()]);
assert!(d.references[0].starts_with("none"));
assert!(!d.before_you_start.is_empty());
```

## Platforms that are never supported

Sendcast never ships a connector for a Russian platform: VKontakte, Odnoklassniki, Dzen, Rutube, Mail.ru, Yandex or any other. This is project policy, and changes adding one are not accepted. `src/connectors/banned.rs` lists banned names and host suffixes (including the `.ru` and `.su` domains), and a test fails when a registered connector's id, name, hosts, developer portal or a login field's default address matches:

```rust
use sendcast::connectors::banned;
use sendcast::connectors::Connector;
use sendcast::connectors::fake::Fake;

let mut d = Fake::new("http://127.0.0.1:9").descriptor();
d.hosts = vec!["api.vk.com".into()];
assert!(banned::violations(&d)[0].contains("vk.com"));
```

The ban does not filter addresses people enter at run time, such as a Mastodon server.

## The guide

Every connector has a guide at the path its declaration names, `docs/connectors/<id>.md`, with these `## ` sections in this order:

1. **Before you start**: a numbered list with the same items as `before_you_start`.
2. **Set up**: a numbered list with the same steps as `setup_steps`, with the redirect address where the declaration has `{redirect_uri}`.
3. **What a post can carry**: text, media and option limits, each with its source.
4. **How publishing works**: the requests in order, what is saved after each, and how a restart is handled.
5. **Decisions taken from Postiz and siar**: what the references settled, which files and versions were read, and that no code was copied.
6. **Checked against the platform's documentation** (the heading names the platform: "Checked against Bluesky's documentation"): the facts the connector relies on, with links and the date checked, and the facts the documentation did not confirm.
7. **First real posts**: only when the connector is verified, with at least one published post and the Sendcast version used.

Other sections may sit between them. Platforms that share one developer app (Meta, Google) have one shared setup page that each connector's guide links to.

The connector also gets a row in the connectors index, `docs/connectors/README.md`, with its login type, what the person needs, the setup time, any platform review, and its label written exactly as the badge: `Verified` or `Not yet verified in Sendcast`.

The guide test (`connectors::guides`) fails when a guide is missing, lacks a section or has them out of order, lists a different number of setup steps or "Before you start" items than the declaration, or disagrees with the label. The index test fails when a connector has no row or its row shows another label.

## Registering it

1. Put the type in `src/connectors/<id>.rs` and add `pub mod <id>;` to `src/connectors/mod.rs`.
2. Add its constructor to `BUILTIN`: `|| Arc::new(notes::Notes)`.
3. Write `docs/connectors/<id>.md` with the sections above, and add its row to `docs/connectors/README.md`.
4. Add stand-in tests next to the connector for each scenario: connecting, a refused login, each kind of post, each limit, a rejected post, and a retry after a step that was already done.

The registry test (`connectors::tests`) refuses a declaration with a missing part and names the part, so an incomplete connector never reaches the composer. The guide, index and ban tests run with it.

## Checklist

1. Every limit in the declaration comes from the platform's current documentation, cited in the connector's guide. A limit the documentation does not state says where it came from.
2. The connector is labelled `Unverified`, names its references and lists its hosts.
3. Files are read with `MediaFile::reader`, which yields chunks; never read a whole video into memory.
4. Progress is saved after every step that changes the platform, and `publish` skips finished steps.
5. Every error has a class; a request whose outcome is unknown is `Unknown`, never `Temporary`.
6. Secrets go into `NewAccount::secret` or `Renewed::secret` only; never into settings, progress or messages.
7. `nothing_sent` is true only when progress proves nothing reached the platform.
