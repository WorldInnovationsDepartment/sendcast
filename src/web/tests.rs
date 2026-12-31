use std::collections::BTreeSet;

use reqwest::redirect::Policy;

use super::*;
use crate::testing::{connect_fake, test_app};

async fn serve(app: Arc<App>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = crate::server::router(app);
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    base
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().redirect(Policy::none()).build().unwrap()
}

fn token_of(link: &str) -> String {
    link.split("token=").nth(1).unwrap().to_string()
}

fn cookie_of(r: &reqwest::Response) -> String {
    let c = r.headers().get("set-cookie").expect("a session cookie").to_str().unwrap().to_string();
    c.split(';').next().unwrap().to_string()
}

/// The value of a session cookie (`name=value`).
fn session_of(cookie: &str) -> &str {
    cookie.split_once('=').unwrap().1
}

/// Finish setup and return a session cookie (`name=value`).
async fn signed_in(app: &App) -> String {
    let link = auth::setup_link(app).unwrap().unwrap();
    let session =
        auth::complete_setup(app, &token_of(&link), "correct horse battery", "Europe/Kyiv").unwrap();
    format!("{SESSION_COOKIE}={session}")
}

#[tokio::test]
async fn first_start_second_start_and_setup_without_the_link() {
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    let http = client();

    // First start: a one-time link is made, and every page asks for setup.
    let link = auth::setup_link(&app).unwrap().expect("first start prints a setup link");
    assert!(link.contains("/setup?token="));
    let home = http.get(format!("{base}/")).send().await.unwrap().text().await.unwrap();
    assert!(home.contains("Finish setup first"));

    // Setup without the link is refused.
    let r = http.get(format!("{base}/setup")).send().await.unwrap();
    assert_eq!(r.status(), 403);
    assert!(r.text().await.unwrap().contains("one-time link"));
    let r = http.get(format!("{base}/setup?token=wrong")).send().await.unwrap();
    assert_eq!(r.status(), 403);

    // With the link: the form, then a session and the accounts screen.
    let token = token_of(&link);
    let page = http.get(format!("{base}/setup?token={token}")).send().await.unwrap();
    assert_eq!(page.status(), 200);
    let page = page.text().await.unwrap();
    assert!(page.contains("name=\"password\"") && page.contains("name=\"time_zone\""));
    let r = http
        .post(format!("{base}/setup"))
        .header("origin", &base)
        .form(&[
            ("token", token.as_str()),
            ("password", "correct horse battery"),
            ("time_zone", "Europe/Kyiv"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 303);
    assert_eq!(r.headers()["location"], "/accounts");
    let cookie = cookie_of(&r);
    assert!(r.headers()["set-cookie"].to_str().unwrap().contains("HttpOnly; SameSite=Strict"));
    let accounts = http.get(format!("{base}/accounts")).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(accounts.status(), 200);
    assert_eq!(app.time_zone().name(), "Europe/Kyiv");

    // The link works once; a second start prints no link.
    let r = http.get(format!("{base}/setup?token={token}")).send().await.unwrap();
    assert_eq!(r.status(), 403);
    assert!(auth::setup_link(&app).unwrap().is_none(), "a second start does not print a setup link");
}

#[tokio::test]
async fn wrong_password_and_sign_out() {
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    signed_in(&app).await;
    let http = client();

    let r = http
        .post(format!("{base}/signin"))
        .header("origin", &base)
        .form(&[("password", "nope")])
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    assert!(r.headers().get("set-cookie").is_none());
    assert!(r.text().await.unwrap().contains("class=\"error\""));

    let r = http
        .post(format!("{base}/signin"))
        .header("origin", &base)
        .form(&[("password", "correct horse battery")])
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 303);
    let cookie = cookie_of(&r);
    assert_eq!(http.get(format!("{base}/")).header("cookie", &cookie).send().await.unwrap().status(), 200);

    let r = http
        .post(format!("{base}/signout"))
        .header("origin", &base)
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(r.headers()["location"], "/signin");
    let after = http.get(format!("{base}/calendar")).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(after.status(), 303, "the old session no longer opens pages");
    assert_eq!(after.headers()["location"], "/signin");
    let front = http.get(format!("{base}/")).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(front.status(), 200, "signed out, the front page is the public one");
    let front = front.text().await.unwrap();
    assert!(front.contains("href=\"/signin\"") && !front.contains("action=\"/signout\""));
}

#[tokio::test]
async fn privacy_policy_terms_and_front_page_are_public() {
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    let http = client();

    // Before setup: the legal pages are public, the front page still asks for setup.
    for path in ["/privacy", "/terms"] {
        let r = http.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(r.status(), 200, "{path} needs no session");
    }
    let cookie = signed_in(&app).await;

    let front = http.get(format!("{base}/")).send().await.unwrap();
    assert_eq!(front.status(), 200);
    let front = front.text().await.unwrap();
    for link in ["href=\"/privacy\"", "href=\"/terms\"", "href=\"/signin\""] {
        assert!(front.contains(link), "the front page links {link} without a menu");
    }

    let about = http.get(format!("{base}/about")).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(about.status(), 200, "/about is the front page for everyone");
    assert!(about.text().await.unwrap().contains("Write once, post everywhere"));

    let privacy = http.get(format!("{base}/privacy")).send().await.unwrap().text().await.unwrap();
    assert!(privacy.contains("Privacy policy") && privacy.contains("video.publish"));
    assert!(privacy.contains("the owner of this Sendcast instance"), "no operator set: the role is named");
    let terms = http.get(format!("{base}/terms")).send().await.unwrap().text().await.unwrap();
    assert!(terms.contains("Terms of service") && terms.contains("tiktok.com/legal/terms-of-service"));
    assert!(!terms.contains("action=\"/signout\""), "signed out: no app navigation");

    // Signed in, the legal pages keep the app's navigation, and the footer links them.
    let terms = http
        .get(format!("{base}/terms"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(terms.contains("action=\"/signout\""));
    let home =
        http.get(format!("{base}/")).header("cookie", &cookie).send().await.unwrap().text().await.unwrap();
    assert!(home.contains("href=\"/privacy\"") && !home.contains("Write once, post everywhere"));
}

#[test]
fn the_operator_and_contact_come_from_the_settings() {
    assert_eq!(contact_link("me@example.com"), ("mailto:me@example.com".into(), "me@example.com".into()));
    assert_eq!(contact_link("mailto:me@example.com").1, "me@example.com");
    assert_eq!(contact_link("https://example.com/contact").0, "https://example.com/contact");
    assert_eq!(contact_link("example.com/contact").0, "https://example.com/contact");

    let vars = std::collections::HashMap::from([
        ("SENDCAST_OPERATOR".to_string(), "Ada Example".to_string()),
        ("SENDCAST_CONTACT".to_string(), "ada@example.com".to_string()),
        ("SENDCAST_PUBLIC_URL".to_string(), "https://sendcast.example.com/".to_string()),
    ]);
    let c = crate::config::Config::from_map(&vars).unwrap();
    assert_eq!(c.operator.as_deref(), Some("Ada Example"));
    assert_eq!(c.contact.as_deref(), Some("ada@example.com"));
}

#[tokio::test]
async fn forged_form_posts_are_refused() {
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    let cookie = signed_in(&app).await;
    let http = client();
    let r = http
        .post(format!("{base}/settings/tokens"))
        .header("origin", "https://evil.example")
        .header("cookie", &cookie)
        .form(&[("name", "stolen")])
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(auth::list_tokens(&app).unwrap().is_empty());
    // A browser API call with a session from another site is refused too.
    let r = http
        .post(format!("{base}/api/v1/create-group"))
        .header("origin", "https://evil.example")
        .header("cookie", &cookie)
        .json(&json!({"name": "x"}))
        .send()
        .await
        .unwrap();
    assert!(r.status() == 401 || r.status() == 403, "{}", r.status());
    assert!(groups::list(&app).unwrap().is_empty());
}

#[tokio::test]
async fn settings_screen_links_the_limits_and_shows_both_addresses() {
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    let cookie = signed_in(&app).await;
    let page = client()
        .get(format!("{base}/settings"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("href=\"/security\""));
    assert!(page.contains(&format!("<code id=\"listen\">{}</code>", app.config.listen)));
    assert!(page.contains("does not use https"));
    let doc = reqwest::get(format!("{base}/security")).await.unwrap().text().await.unwrap();
    for limit in [
        "One owner",
        "second factor, in the browser only",
        "No built-in `https`",
        "secret key",
        "full control",
        "other programs can read",
        "outside review",
    ] {
        assert!(doc.contains(limit), "security.md lacks {limit}");
    }
}

#[tokio::test]
async fn tokens_are_shown_once_and_revocable_from_the_settings_screen() {
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    let cookie = signed_in(&app).await;
    let http = client();
    let r = http
        .post(format!("{base}/settings/tokens"))
        .header("origin", &base)
        .header("cookie", &cookie)
        .form(&[("name", "hermes")])
        .send()
        .await
        .unwrap();
    let page = r.text().await.unwrap();
    let token = page.split("<code id=\"new-token\">").nth(1).unwrap().split('<').next().unwrap().to_string();
    assert!(token.starts_with("sct_"));
    let again = http
        .get(format!("{base}/settings"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(again.contains("hermes") && !again.contains(&token), "the token is shown once");
    let id = auth::list_tokens(&app).unwrap()[0].id.clone();
    http.post(format!("{base}/settings/tokens/{id}/revoke"))
        .header("origin", &base)
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap();
    let r =
        http.post(format!("{base}/api/v1/status")).bearer_auth(&token).json(&json!({})).send().await.unwrap();
    assert_eq!(r.status(), 401);
}

#[tokio::test]
async fn every_page_renders_and_loads_nothing_from_elsewhere() {
    let (app, _d) = test_app().await;
    let acc = connect_fake(&app, "a").await;
    let post = crate::testing::schedule_simple(&app, &[&acc], "hello", app.clock.now() + 3600).await;
    let base = serve(app.clone()).await;
    let cookie = signed_in(&app).await;
    let http = client();
    let pages = [
        "/".to_string(),
        "/compose".into(),
        format!("/compose/{post}"),
        "/calendar".into(),
        "/calendar?view=list".into(),
        "/accounts".into(),
        "/accounts/connect/fake".into(),
        "/groups".into(),
        "/settings".into(),
    ];
    for p in pages {
        let r = http.get(format!("{base}{p}")).header("cookie", &cookie).send().await.unwrap();
        assert_eq!(r.status(), 200, "{p}");
        let csp = r.headers()["content-security-policy"].to_str().unwrap().to_string();
        assert!(csp.contains("default-src 'self'"), "{p}: {csp}");
        let html = r.text().await.unwrap();
        for attr in ["src=\"http", "src=\"//", "@import"] {
            assert!(!html.contains(attr), "{p} loads something from elsewhere ({attr})");
        }
        // Links people follow (a guide) may point elsewhere; stylesheets and icons may not.
        for tag in html.split('<').filter(|t| t.starts_with("link ")) {
            assert!(!tag.contains("href=\"http") && !tag.contains("href=\"//"), "{p} loads {tag}");
        }
        assert!(!html.contains("style=\""), "{p} has an inline style, which the policy blocks");
        assert!(!html.contains("<script>"), "{p} has an inline script, which the policy blocks");
    }
    for s in [APP_CSS, APP_JS, COMPOSER_JS] {
        assert!(!s.contains("http://") && !s.contains("https://") && !s.contains("@import"));
    }
}

/// Operations named by the scripts and templates, plus the upload route (which stages media).
fn ops_named_by_the_screens() -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let templates: Vec<String> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/templates"))
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    let sources = [APP_JS, COMPOSER_JS].into_iter().map(String::from).chain(templates);
    for s in sources {
        for marker in ["api('", "data-op=\"", "op === '", "save('"] {
            for piece in s.split(marker).skip(1) {
                let name: String =
                    piece.chars().take_while(|c| c.is_ascii_lowercase() || *c == '-').collect();
                if !name.is_empty() {
                    found.insert(name);
                }
            }
        }
        if s.contains("/api/v1/media/upload") {
            found.insert("stage-media".into());
        }
        if s.contains("/api/v1/analytics/import") {
            found.insert("analytics-import".into());
        }
    }
    found
}

#[test]
fn every_screen_action_has_an_operation_and_none_is_missing() {
    let listed: BTreeSet<String> = ACTIONS.iter().filter_map(|(_, op)| op.map(String::from)).collect();
    // Every listed operation exists.
    for op in &listed {
        assert!(crate::ops::find(op).is_some(), "ACTIONS names '{op}', which is not an operation");
    }
    // Every operation the screens call is listed.
    let called = ops_named_by_the_screens();
    for op in &called {
        assert!(listed.contains(op), "the screens call '{op}', which ACTIONS does not list");
    }
    // Every listed write is really offered by a screen (reads are rendered on the server).
    for op in &listed {
        if crate::ops::find(op).unwrap().writes {
            assert!(called.contains(op), "ACTIONS lists '{op}', but no screen offers it");
        }
    }
    // Each web-only action says why it is not an operation (checked by reading the source).
    let src = include_str!("mod.rs");
    for (name, op) in ACTIONS {
        if op.is_none() {
            let line = src.lines().find(|l| l.contains(&format!("(\"{name}\", None)"))).unwrap();
            assert!(line.contains("//"), "the web-only action '{name}' needs a reason");
        }
    }
}

#[tokio::test]
async fn the_login_callback_works_without_the_session_cookie() {
    // The platform redirects back from its own site, so a `SameSite=Strict` cookie is not sent.
    let platform = crate::testing::fake_platform().await;
    let (app, _d) = crate::testing::test_app_with(&platform.base).await;
    let base = serve(app.clone()).await;
    signed_in(&app).await;
    accounts::save_app_keys(&app, "fake", "id-1", "secret-1").unwrap();
    let oauth::Started::Browser { url, .. } = oauth::start(&app, "fake", None).await.unwrap() else {
        panic!("a browser login")
    };
    let state =
        reqwest::Url::parse(&url).unwrap().query_pairs().find(|(k, _)| k == "state").unwrap().1.to_string();

    // A made-up state is refused and connects nothing.
    let r = client().get(format!("{base}/connect/fake/callback?code=c&state=forged")).send().await.unwrap();
    assert_eq!(r.status(), 400);
    assert!(accounts::list(&app).unwrap().is_empty());

    let r =
        client().get(format!("{base}/connect/fake/callback?code=code-1&state={state}")).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert!(r.text().await.unwrap().contains("Connected: Fake Person"));
    // The state works once.
    let r =
        client().get(format!("{base}/connect/fake/callback?code=code-1&state={state}")).send().await.unwrap();
    assert_eq!(r.status(), 400);
}

#[tokio::test]
async fn the_verification_label_and_limits_come_first() {
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    let http = client();
    let cookie = signed_in(&app).await;

    // The connection screen: the label, then "Before you start", then the setup steps.
    let page = http
        .get(format!("{base}/accounts/connect/fake"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let label = page.find("Not yet verified in Sendcast").expect("the label is shown");
    let limits = page.find("Nothing limits this stand-in platform.").expect("the limits are shown");
    let steps = page.find("Create an app in the fake developer portal.").expect("the steps are shown");
    assert!(label < limits && limits < steps, "label, then limits, then steps");

    // The connector list and an account of an unverified connector say so, with the guide.
    let id = connect_fake(&app, "acct").await;
    let page = http
        .get(format!("{base}/accounts"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("Fake connector: Not yet verified in Sendcast"));
    assert!(page.contains(&crate::connectors::guide_url("docs/connectors/authoring.md")));

    // The API and CLI carry the same label.
    let acc = crate::ops::call(app.clone(), "get-account", json!({"account_id": id})).await;
    let acc = match acc {
        Ok(v) => v,
        Err(_) => crate::ops::call(app.clone(), "list-accounts", json!({})).await.unwrap()[0].clone(),
    };
    assert_eq!(acc["connector_verification"], "unverified");
    let list = crate::ops::call(app.clone(), "list-connectors", json!({})).await.unwrap();
    for c in list.as_array().unwrap() {
        assert!(c["verification"]["label"].is_string(), "{} has no label", c["id"]);
        assert!(c["references"].is_array() && c["hosts"].is_array());
    }
}

#[tokio::test]
async fn shared_app_keys_name_every_connector_before_saving() {
    use crate::connectors::fake::Fake;
    struct Meta(&'static str, &'static str);
    #[async_trait::async_trait]
    impl crate::connectors::Connector for Meta {
        fn descriptor(&self) -> crate::connectors::Descriptor {
            let mut d = Fake::new("http://127.0.0.1:9").descriptor();
            d.id = self.0.into();
            d.name = self.1.into();
            d.app_family = Some("meta".into());
            d
        }
        async fn check(
            &self,
            _: &reqwest::Client,
            _: &crate::connectors::AccountView,
            _: &Value,
        ) -> std::result::Result<(), crate::connectors::ConnectorError> {
            Ok(())
        }
        async fn publish(
            &self,
            _: &mut crate::connectors::PublishCx,
        ) -> std::result::Result<crate::connectors::Outcome, crate::connectors::ConnectorError> {
            unreachable!()
        }
    }
    let (app, _d) = crate::testing::test_app_using(vec![
        Arc::new(Meta("facebook_page", "Facebook Page")),
        Arc::new(Meta("threads", "Threads")),
    ])
    .await;
    let base = serve(app.clone()).await;
    let cookie = signed_in(&app).await;
    let page = client()
        .get(format!("{base}/accounts/connect/threads"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("shared by: Facebook Page, Threads. Changing them affects all of them."), "{page}");
    // Keys saved from the Facebook screen count for Threads.
    accounts::save_app_keys(&app, "facebook_page", "id", "secret").unwrap();
    let page = client()
        .get(format!("{base}/accounts/connect/threads"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("Keys are saved (client ID <code>id</code>)"));
}

#[tokio::test]
async fn a_login_that_finds_five_pages_lists_them_and_saves_the_chosen_two() {
    let platform = crate::testing::fake_platform().await;
    let (app, _d) =
        crate::testing::test_app_using(vec![Arc::new(crate::testing::Pages::new(5, &platform.base))]).await;
    let base = serve(app.clone()).await;
    let cookie = signed_in(&app).await;
    accounts::save_app_keys(&app, "pages", "c", "s").unwrap();
    let crate::core::oauth::Started::Browser { url, .. } =
        crate::core::oauth::start(&app, "pages", None).await.unwrap()
    else {
        panic!()
    };
    let back = client().get(&url).send().await.unwrap().headers()["location"].to_str().unwrap().to_string();
    let back = back.replace(&app.config.public_url, &base);
    // The callback (without the session cookie) shows the five Pages to choose from.
    let page = client().get(&back).send().await.unwrap().text().await.unwrap();
    for i in 1..=5 {
        assert!(page.contains(&format!("<span class=\"name\">Page {i}</span>")), "{page}");
    }
    assert!(page.contains("id=\"pick-accounts\"") && !page.contains("PAGE-TOKEN"));
    // The accounts screen offers the waiting choice too.
    let list = client()
        .get(format!("{base}/accounts"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(list.contains("Pages: 5 accounts found"));
    // The form's submit calls pick-accounts with the selected two.
    let token = page.split("data-pending=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let saved = crate::ops::call(
        app.clone(),
        "pick-accounts",
        json!({"pending": token, "accounts": ["page-1", "page-5"]}),
    )
    .await
    .unwrap();
    assert_eq!(saved.as_array().unwrap().len(), 2);
    assert_eq!(accounts::list(&app).unwrap().len(), 2);
}

// ---------------------------------------------------------------------------------------------
// The visual identity (redesign-web-ui): brand assets, fonts, footer, target strip and freshness.

#[tokio::test]
async fn brand_files_and_fonts_are_served_with_their_types() {
    let (app, _d) = test_app().await;
    let base = serve(app).await;
    let http = client();
    let mut paths: Vec<(String, &str)> =
        BRAND.iter().map(|(name, ty, _)| (format!("/static/brand/{name}"), *ty)).collect();
    paths.push(("/favicon.ico".into(), "image/x-icon"));
    for (name, ty, _) in FONTS {
        paths.push((format!("/static/fonts/{name}"), *ty));
    }
    for (path, ty) in paths {
        let r = http.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(r.status(), 200, "{path}");
        assert_eq!(r.headers()["content-type"], ty, "{path}");
        if path.ends_with(".woff2") {
            assert!(r.headers()["cache-control"].to_str().unwrap().contains("max-age=31536000"), "{path}");
        }
        assert!(!r.bytes().await.unwrap().is_empty(), "{path}");
    }
    let r = http.get(format!("{base}/static/brand/nothing.png")).send().await.unwrap();
    assert_eq!(r.status(), 404);
    let manifest: Value =
        http.get(format!("{base}/static/brand/site.webmanifest")).send().await.unwrap().json().await.unwrap();
    for icon in manifest["icons"].as_array().unwrap() {
        let src = icon["src"].as_str().unwrap();
        assert!(src.starts_with("/static/brand/"), "{src}");
        let r = http.get(format!("{base}{src}")).send().await.unwrap();
        assert_eq!(r.status(), 200, "{src}");
    }
}

#[test]
fn uptime_reads_in_the_largest_two_units() {
    assert_eq!(uptime_label(40), "40 s");
    assert_eq!(uptime_label(12 * 60 + 5), "12 min");
    assert_eq!(uptime_label(4 * 3600 + 12 * 60), "4 h 12 min");
    assert_eq!(uptime_label(3 * 86_400 + 4 * 3600 + 59), "3 d 4 h");
}

#[test]
fn resident_memory_comes_from_vm_rss() {
    let status = "Name:\tsendcast\nVmPeak:\t  40000 kB\nVmRSS:\t   14336 kB\nThreads:\t5\n";
    assert_eq!(vm_rss_mb(status), Some(14));
    assert_eq!(vm_rss_mb("VmRSS:\t 1500 kB\n"), Some(1));
    assert_eq!(vm_rss_mb("Name:\tsendcast\n"), None);
    assert_eq!(vm_rss_mb("VmRSS:\tlots\n"), None);
}

fn target(name: &str, state: TState, published_at: Option<&str>) -> posts::Target {
    serde_json::from_value(json!({
        "id": format!("tgt_{name}"), "account_id": format!("acc_{name}"), "account_name": name,
        "connector": "fake", "state": state, "options": {}, "attempts": 0,
        "published_at": published_at, "progress": {}, "history": [],
    }))
    .unwrap()
}

#[test]
fn target_states_map_to_four_grains() {
    use TState::*;
    for (s, g) in [
        (Draft, "queued"),
        (Scheduled, "queued"),
        (Publishing, "queued"),
        (Processing, "queued"),
        (Published, "sent"),
        (Partial, "failed"),
        (Failed, "failed"),
        (NeedsAttention, "failed"),
        (Cancelled, "empty"),
    ] {
        assert_eq!(grain_state(s), g, "{s:?}");
    }
}

#[test]
fn a_partial_post_strip_keeps_the_target_order_and_names_each_state() {
    let ts = [
        target("LinkedIn", TState::Published, Some("2026-12-05T10:00:00+00:00")),
        target("Fake a", TState::Published, Some("2026-12-05T10:00:01+00:00")),
        target("X", TState::Failed, None),
        target("Fake c", TState::Cancelled, None),
    ];
    let s = strip(&ts, None);
    assert_eq!(s.grains.iter().map(|g| g.state).collect::<Vec<_>>(), ["sent", "sent", "failed", "empty"]);
    assert!(s.grains.iter().all(|g| !g.fresh), "with no last visit nothing is fresh");
    assert_eq!(s.label, "LinkedIn: published, Fake a: published, X: failed, Fake c: cancelled");
    // Seen between the two publishes: only the later one is fresh.
    let seen = chrono::DateTime::parse_from_rfc3339("2026-12-05T10:00:00+00:00").unwrap().timestamp();
    let s = strip(&ts, Some(seen));
    assert_eq!(s.grains.iter().map(|g| g.fresh).collect::<Vec<_>>(), [false, true, false, false]);
}

/// A post whose only target was published `ago` seconds before now.
async fn published_post(app: &App, ago: i64) -> String {
    let acc = connect_fake(app, "a").await;
    let post = crate::testing::schedule_simple(app, &[&acc], "Out already", app.now() + 3600).await;
    let at = app.now() - ago;
    app.store
        .write(|tx| {
            tx.execute(
                "UPDATE targets SET state = 'published', published_at = ?2, due_at = ?2 WHERE post_id = ?1",
                rusqlite::params![post, at],
            )?;
            tx.execute("UPDATE posts SET scheduled_at = ?2 WHERE id = ?1", rusqlite::params![post, at])?;
            Ok(())
        })
        .unwrap();
    post
}

fn seen_cookie(r: &reqwest::Response) -> Option<String> {
    r.headers()
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .find(|c| c.starts_with("sc_seen="))
}

#[tokio::test]
async fn fresh_sends_follow_the_last_visit_cookie() {
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    let http = client();
    let session = signed_in(&app).await;
    published_post(&app, 60).await;
    let list = format!("{base}/calendar?view=list");

    // No cookie (first visit, new browser): the send shows as sent, not fresh, and the cookie is set.
    let r = http.get(&list).header("cookie", &session).send().await.unwrap();
    let set = seen_cookie(&r).expect("the last visit is recorded");
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Lax") && set.contains("Path=/"), "{set}");
    let html = r.text().await.unwrap();
    assert!(html.contains("class=\"grain sent\""), "the published target is displaced");
    assert!(!html.contains("fresh"), "nothing is fresh without a last visit");

    // A last visit before the publish: the grain plays the leave.
    let older = format!("{session}; sc_seen={}", app.now() - 3600);
    let r = http.get(&list).header("cookie", &older).send().await.unwrap();
    let now_cookie = seen_cookie(&r).unwrap();
    assert!(r.text().await.unwrap().contains("class=\"grain sent fresh\""));

    // Reload with the cookie that view set: shown displaced, without the motion.
    let again = format!("{session}; {}", now_cookie.split(';').next().unwrap());
    let html = http.get(&list).header("cookie", &again).send().await.unwrap().text().await.unwrap();
    assert!(html.contains("class=\"grain sent\"") && !html.contains("fresh"));
}

#[tokio::test]
async fn signed_in_screens_end_with_the_instance_footer() {
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    let session = signed_in(&app).await;
    let html = client()
        .get(format!("{base}/"))
        .header("cookie", &session)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains(&format!("sendcast {}", env!("CARGO_PKG_VERSION"))));
    assert!(html.contains("<footer class=\"foot\">") && html.contains(">up "));
    assert!(html.contains("aria-label=\"Sendcast\""), "the header symbol is labelled");
    assert_eq!(html.contains(" MB</span>"), cfg!(target_os = "linux"));
    let signin = client().get(format!("{base}/signin")).send().await.unwrap().text().await.unwrap();
    assert!(
        !signin.contains("class=\"foot\"") && !signin.contains(">up "),
        "only signed-in screens carry the instance footer"
    );
    assert!(
        signin.contains("class=\"foot public\"") && signin.contains("href=\"/privacy\""),
        "signed out: only the legal links"
    );
}

// ---------------------------------------------------------------------------------------------
// Scheduling from the calendar

fn kyiv() -> chrono_tz::Tz {
    "Europe/Kyiv".parse().unwrap()
}

fn wall(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
}

fn date(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn slot(day: &str, now: &str, taken: &[u32]) -> Option<String> {
    let now = kyiv().from_local_datetime(&wall(now)).earliest().unwrap();
    default_compose_at(date(day), now, taken).map(|t| t.format("%Y-%m-%d %H:%M").to_string())
}

#[test]
fn default_compose_at_past_and_future_days() {
    assert_eq!(slot("2027-01-14", "2027-01-15 10:00", &[]), None);
    assert_eq!(slot("2027-01-20", "2027-01-15 10:00", &[]).as_deref(), Some("2027-01-20 09:00"));
    // A day in the next month on the same grid.
    assert_eq!(slot("2027-02-03", "2027-01-15 23:59", &[]).as_deref(), Some("2027-02-03 09:00"));
}

#[test]
fn default_compose_at_today_leaves_half_an_hour() {
    let today = |now: &str| slot("2027-01-15", &format!("2027-01-15 {now}"), &[]);
    assert_eq!(today("14:20").as_deref(), Some("2027-01-15 15:00"));
    assert_eq!(today("14:30").as_deref(), Some("2027-01-15 15:00"));
    assert_eq!(today("14:40").as_deref(), Some("2027-01-15 16:00"));
    assert_eq!(today("22:30").as_deref(), Some("2027-01-15 23:00"));
    assert_eq!(today("22:31"), None);
    assert_eq!(today("23:10"), None);
}

#[test]
fn default_compose_at_skips_taken_hours() {
    assert_eq!(slot("2027-01-20", "2027-01-15 10:00", &[9]).as_deref(), Some("2027-01-20 10:00"));
    assert_eq!(slot("2027-01-20", "2027-01-15 10:00", &[9, 10]).as_deref(), Some("2027-01-20 11:00"));
    assert_eq!(slot("2027-01-15", "2027-01-15 14:20", &[15]).as_deref(), Some("2027-01-15 16:00"));
    assert_eq!(slot("2027-01-15", "2027-01-15 21:20", &[22, 23]), None);
}

#[test]
fn default_compose_at_steps_over_clock_changes() {
    // Kyiv springs forward at 03:00 on 28 March 2027: 03:00 to 03:59 does not exist.
    assert_eq!(slot("2027-03-28", "2027-03-28 02:10", &[]).as_deref(), Some("2027-03-28 04:00"));
    // At 02:59 the wall-clock 04:00 is one real minute away: the lead pushes it to 05:00.
    assert_eq!(slot("2027-03-28", "2027-03-28 02:59", &[]).as_deref(), Some("2027-03-28 05:00"));
    // And falls back at 04:00 on 31 October 2027: 04:00 is unambiguous again.
    assert_eq!(slot("2027-10-31", "2027-10-31 03:20", &[]).as_deref(), Some("2027-10-31 04:00"));
}

#[tokio::test]
async fn month_days_link_to_the_composer() {
    use crate::testing::{T0, manual_clock, schedule_simple};
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    let http = client();
    let session = signed_in(&app).await; // Europe/Kyiv; T0 is 2027-01-15 10:00 there.
    let acc = connect_fake(&app, "a").await;
    let other = connect_fake(&app, "b").await;
    let day = 86_400;
    // 2027-01-20 09:00 Kyiv, a busy future day.
    let busy = schedule_simple(&app, &[&acc], "Busy day", T0 + 5 * day - 3600).await;
    // 2027-01-22 09:00 Kyiv, a day whose only post is cancelled.
    let gone = schedule_simple(&app, &[&acc], "Called off", T0 + 7 * day - 3600).await;
    posts::cancel(&app, &gone).unwrap();
    // 2027-01-13, a past day with a post.
    published_post(&app, 2 * day).await;
    let page = |q: &str| {
        let url = format!("{base}/calendar?month={q}");
        let req = http.get(url).header("cookie", &session);
        async move { req.send().await.unwrap().text().await.unwrap() }
    };

    let html = page("2027-01").await;
    // Empty days: the whole date is the link; today leaves half an hour.
    assert!(html.contains(
        "class=\"date add\" href=\"/compose?at=2027-01-15T11:00\" aria-current=\"date\" aria-label=\"Schedule a post on Friday 15 January\""
    ));
    assert!(html.contains(
        "class=\"date add\" href=\"/compose?at=2027-01-21T09:00\" aria-label=\"Schedule a post on Thursday 21 January\""
    ));
    // Past days, empty or not, offer nothing.
    assert!(!html.contains("compose?at=2027-01-14T"));
    assert!(!html.contains("compose?at=2027-01-13T"));
    assert!(!html.contains("compose?at=2026-12-31T"), "leading days of December are past");
    // A busy day keeps its post and offers the next free hour, in the cell and in its sheet.
    assert!(html.contains(&format!("href=\"/compose/{busy}\"")));
    assert!(!html.contains("class=\"date add\" href=\"/compose?at=2027-01-20"));
    assert!(html.contains(
        "class=\"add-more\" href=\"/compose?at=2027-01-20T10:00\" aria-label=\"Schedule another post on Wednesday 20 January\""
    ));
    assert!(html.contains(
        "<a href=\"/compose?at=2027-01-20T10:00\" aria-label=\"Schedule another post on Wednesday 20 January\">Schedule another post</a>"
    ));
    // A day whose only post is cancelled still shows it and still takes a new one.
    assert!(html.contains(&format!("href=\"/compose/{gone}\"")));
    assert!(html.contains("class=\"add-more\" href=\"/compose?at=2027-01-22T09:00\""));

    // Filtered to an account with no posts, the busy day looks empty and is offered whole.
    let html = page(&format!("2027-01&account={other}")).await;
    assert!(html.contains("class=\"date add\" href=\"/compose?at=2027-01-20T09:00\""));

    // Trailing days of the next month on the grid.
    let html = page("2027-03").await;
    assert!(html.contains("class=\"date add\" href=\"/compose?at=2027-04-01T09:00\""));

    // 22:40 in Kyiv: no whole hour with half an hour of lead is left today.
    manual_clock(&app).set(T0 + 12 * 3600 + 40 * 60);
    let html = page("2027-01").await;
    assert!(!html.contains("compose?at=2027-01-15T"));
    assert!(html.contains("class=\"date add\" href=\"/compose?at=2027-01-16T09:00\""));
}

#[tokio::test]
async fn the_composer_renders_the_time_it_was_opened_with() {
    use crate::testing::{T0, schedule_simple};
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    let session = signed_in(&app).await;
    let page = |path: String| {
        let req = client().get(format!("{base}{path}")).header("cookie", &session);
        async move { req.send().await.unwrap().text().await.unwrap() }
    };
    let html = page("/compose?at=2027-01-20T09:00".into()).await;
    assert!(html.contains("id=\"when\" value=\"2027-01-20T09:00\""));
    let html = page("/compose?at=%22%3E%3Cscript%3E".into()).await;
    assert!(html.contains("id=\"when\" value=\"\""), "a malformed time is dropped, not echoed");
    // A scheduled post keeps its own time, whatever the link says.
    let acc = connect_fake(&app, "a").await;
    let post = schedule_simple(&app, &[&acc], "Mine", T0 + 86_400).await; // 2027-01-16 10:00 Kyiv
    let html = page(format!("/compose/{post}?at=2027-01-20T09:00")).await;
    assert!(html.contains("id=\"when\" value=\"2027-01-16T10:00\""));
}

#[tokio::test]
async fn settings_screen_shows_the_mcp_switch_and_client_configs() {
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    let cookie = signed_in(&app).await;
    let http = client();
    let page = |http: reqwest::Client, base: String, cookie: String| async move {
        http.get(format!("{base}/settings"))
            .header("cookie", &cookie)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
    };
    let p = page(http.clone(), base.clone(), cookie.clone()).await;
    assert!(p.contains(r#"<span id="mcp-state" class="badge ok">on</span>"#), "on by default");
    assert!(p.contains(r#"id="mcp-toggle" data-enabled="true">Turn off</button>"#));
    assert!(p.contains(r#""command": "sendcast","#) && p.contains(r#""args": ["mcp"],"#));
    assert!(p.contains(&format!("<code id=\"mcp-url\">{}/mcp</code>", app.config.public_url)));
    // The URL is one quoted shell word (askama writes the quote as an entity).
    let quoted = p
        .contains(&format!("--transport http sendcast \\\n  &#39;{}/mcp&#39; \\", app.config.public_url))
        || p.contains(&format!(
            "--transport http sendcast \\\n  &#x27;{}/mcp&#x27; \\",
            app.config.public_url
        ));
    assert!(quoted, "{p}");

    // The button calls the operation from the page; the badge follows.
    let r = http
        .post(format!("{base}/api/v1/set-mcp-server"))
        .header("cookie", &cookie)
        .header("origin", &base)
        .json(&json!({"enabled": false}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let p = page(http, base, cookie).await;
    assert!(p.contains(r#"<span id="mcp-state" class="badge caution">off</span>"#));
    assert!(p.contains(r#"data-enabled="false">Turn on</button>"#));
}

#[tokio::test]
async fn account_filters_name_the_platform() {
    // Two accounts can share a name on different platforms; each filter says which is which.
    let (app, _d) = test_app().await;
    let acc = connect_fake(&app, "a").await;
    let platform = super::platform_name(&app, "fake");
    let base = serve(app.clone()).await;
    let cookie = signed_in(&app).await;
    let http = client();
    for p in ["/calendar", "/calendar?view=list", "/performance"] {
        let html = http
            .get(format!("{base}{p}"))
            .header("cookie", &cookie)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(
            html.contains(&format!("<option value=\"{acc}\" >Fake a · {platform}</option>")),
            "{p} does not name the platform in the account filter"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Two-step sign-in

async fn sign_in_password(http: &reqwest::Client, base: &str) -> (reqwest::Response, String) {
    let r = http
        .post(format!("{base}/signin"))
        .header("origin", base)
        .form(&[("password", "correct horse battery")])
        .send()
        .await
        .unwrap();
    let c = cookie_of(&r);
    (r, c)
}

async fn send_code(http: &reqwest::Client, base: &str, cookie: &str, code: &str) -> reqwest::Response {
    http.post(format!("{base}/signin/two-factor"))
        .header("origin", base)
        .header("cookie", cookie)
        .form(&[("code", code)])
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn setup_requires_an_authenticator_before_anything_opens() {
    let (app, _d) = crate::testing::test_app_two_factor().await;
    let base = serve(app.clone()).await;
    let http = client();
    let link = auth::setup_link(&app).unwrap().unwrap();
    let token = token_of(&link);
    let r = http
        .post(format!("{base}/setup"))
        .header("origin", &base)
        .form(&[
            ("token", token.as_str()),
            ("password", "correct horse battery"),
            ("time_zone", "Europe/Kyiv"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(r.headers()["location"], "/signin/two-factor");
    let cookie = cookie_of(&r);

    // The password alone opens no screen and no API call.
    for path in ["/", "/calendar", "/settings"] {
        let r = http.get(format!("{base}{path}")).header("cookie", &cookie).send().await.unwrap();
        assert_eq!(r.headers()["location"], "/signin/two-factor", "{path}");
    }
    let api = http
        .post(format!("{base}/api/v1/list-accounts"))
        .header("origin", &base)
        .header("cookie", &cookie)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(api.status(), 401, "the API needs the second step too");

    // The enrollment screen: a QR code, the key to type, and the same secret on reload.
    let page = http.get(format!("{base}/signin/two-factor")).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(page.headers()["cache-control"], "no-store");
    let page = page.text().await.unwrap();
    assert!(
        page.contains("Set up two-step sign-in")
            && page.contains("<svg")
            && page.contains("otpauth://totp/Sendcast:")
    );
    let again = http
        .get(format!("{base}/signin/two-factor"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let key = |p: &str| p.split("class=\"key\">").nth(1).unwrap().split('<').next().unwrap().to_string();
    assert_eq!(key(&page), key(&again), "reloading keeps the QR code already scanned");

    let wrong = send_code(&http, &base, &cookie, "000000").await;
    assert_eq!(wrong.status(), 401);
    assert!(wrong.text().await.unwrap().contains("The code is not right"));
    assert!(!two_factor::enrolled(&app).unwrap());

    // Another session that knows the password waits with its own secret, not this one's.
    let (_, stranger) = sign_in_password(&http, &base).await;
    let theirs =
        http.get(format!("{base}/signin/two-factor")).header("cookie", &stranger).send().await.unwrap();
    assert_ne!(key(&page), key(&theirs.text().await.unwrap()));

    let code = two_factor::pending_code(&app, session_of(&cookie));
    let r = send_code(&http, &base, &cookie, &code).await;
    assert_eq!(r.status(), 303);
    assert_eq!(r.headers()["location"], "/");
    assert!(two_factor::enrolled(&app).unwrap());
    let full = cookie_of(&r);
    let home = http.get(format!("{base}/calendar")).header("cookie", &full).send().await.unwrap();
    assert_eq!(home.status(), 200, "the new session opens the instance");
    for ended in [&cookie, &stranger] {
        let r = http.get(format!("{base}/calendar")).header("cookie", ended).send().await.unwrap();
        assert_eq!(r.headers()["location"], "/signin", "a session from before the code opens nothing");
    }
}

#[tokio::test]
async fn each_sign_in_asks_for_a_fresh_code() {
    let (app, _d) = crate::testing::test_app_two_factor().await;
    let base = serve(app.clone()).await;
    let http = client();
    let link = auth::setup_link(&app).unwrap().unwrap();
    let first = auth::complete_setup(&app, &token_of(&link), "correct horse battery", "Europe/Kyiv").unwrap();
    two_factor::pending(&app, &first).unwrap();
    two_factor::enroll(&app, &first, &two_factor::pending_code(&app, &first), None).unwrap();

    let (r, cookie) = sign_in_password(&http, &base).await;
    assert_eq!(r.headers()["location"], "/signin/two-factor");
    let page = http
        .get(format!("{base}/signin/two-factor"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("Enter your code") && !page.contains("<svg"), "no QR code once set up");

    // The code used at enrollment cannot be used again; the next one can.
    let used = two_factor::code_now(&app);
    assert_eq!(send_code(&http, &base, &cookie, &used).await.status(), 401);
    crate::testing::manual_clock(&app).advance(two_factor::STEP);
    let r = send_code(&http, &base, &cookie, &two_factor::code_now(&app)).await;
    assert_eq!(r.headers()["location"], "/");
    let cookie = cookie_of(&r);
    assert_eq!(
        http.get(format!("{base}/calendar")).header("cookie", &cookie).send().await.unwrap().status(),
        200
    );

    // A password-only session ends after ten minutes.
    let (_, waiting) = sign_in_password(&http, &base).await;
    crate::testing::manual_clock(&app).advance(two_factor::PASSWORD_SESSION_SECS + 1);
    let r = http.get(format!("{base}/signin/two-factor")).header("cookie", &waiting).send().await.unwrap();
    assert_eq!(r.headers()["location"], "/signin");
}

#[tokio::test]
async fn sessions_from_before_two_step_sign_in_must_set_it_up() {
    let (app, _d) = crate::testing::test_app_two_factor().await;
    let base = serve(app.clone()).await;
    let http = client();
    let link = auth::setup_link(&app).unwrap().unwrap();
    auth::complete_setup(&app, &token_of(&link), "correct horse battery", "Europe/Kyiv").unwrap();
    // Two sessions as an older version left them: 30 days long, no second step.
    let old: Vec<String> = (0..2).map(|_| auth::random_token(32)).collect();
    let now = app.now();
    app.store
        .write(|tx| {
            for t in &old {
                tx.execute(
                    "INSERT INTO sessions (hash, created_at, expires_at) VALUES (?1, ?2, ?3)",
                    rusqlite::params![auth::sha256_hex(t), now, now + 30 * 86_400],
                )?;
            }
            Ok(())
        })
        .unwrap();
    let cookie = format!("{SESSION_COOKIE}={}", old[0]);
    let r = http.get(format!("{base}/compose")).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(r.headers()["location"], "/signin/two-factor", "an old session is sent to set it up");
    let page = http
        .get(format!("{base}/signin/two-factor"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("Set up two-step sign-in"));

    let r = send_code(&http, &base, &cookie, &two_factor::pending_code(&app, &old[0])).await;
    assert_eq!(r.headers()["location"], "/");
    let cookie = cookie_of(&r);
    assert_eq!(
        http.get(format!("{base}/compose")).header("cookie", &cookie).send().await.unwrap().status(),
        200
    );
    let other = format!("{SESSION_COOKIE}={}", old[1]);
    let r = http.get(format!("{base}/compose")).header("cookie", &other).send().await.unwrap();
    assert_eq!(r.headers()["location"], "/signin", "setting it up ends every other session");
}

#[tokio::test]
async fn reset_removes_the_authenticator_and_every_session() {
    let (app, _d) = crate::testing::test_app_two_factor().await;
    let base = serve(app.clone()).await;
    let http = client();
    let link = auth::setup_link(&app).unwrap().unwrap();
    let s = auth::complete_setup(&app, &token_of(&link), "correct horse battery", "Europe/Kyiv").unwrap();
    two_factor::pending(&app, &s).unwrap();
    let s = two_factor::enroll(&app, &s, &two_factor::pending_code(&app, &s), None).unwrap();
    assert!(auth::session_valid(&app, &s).unwrap());

    assert!(two_factor::reset(&app).unwrap());
    assert!(!auth::session_valid(&app, &s).unwrap());
    let (_, cookie) = sign_in_password(&http, &base).await;
    let page = http
        .get(format!("{base}/signin/two-factor"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("Set up two-step sign-in"), "a new authenticator is set up at the next sign-in");
}

#[tokio::test]
async fn wrong_codes_are_delayed_and_the_password_does_not_forget_them() {
    let (app, _d) = crate::testing::test_app_two_factor().await;
    let base = serve(app.clone()).await;
    let http = client();
    let link = auth::setup_link(&app).unwrap().unwrap();
    auth::complete_setup(&app, &token_of(&link), "correct horse battery", "Europe/Kyiv").unwrap();
    let (_, cookie) = sign_in_password(&http, &base).await;
    http.get(format!("{base}/signin/two-factor")).header("cookie", &cookie).send().await.unwrap();
    for _ in 0..auth::FREE_FAILURES {
        assert_eq!(send_code(&http, &base, &cookie, "123456").await.status(), 401);
    }
    let right = two_factor::pending_code(&app, session_of(&cookie));
    let r = send_code(&http, &base, &cookie, &right).await;
    assert_eq!(r.status(), 429, "after five wrong codes even the right one waits");

    // Typing the password again gives a new session, but no new guesses.
    let (r, again) = sign_in_password(&http, &base).await;
    assert_eq!(r.status(), 303);
    http.get(format!("{base}/signin/two-factor")).header("cookie", &again).send().await.unwrap();
    assert_eq!(send_code(&http, &base, &again, "123456").await.status(), 429);
}

#[test]
fn two_step_sign_in_is_on_unless_turned_off() {
    let on = crate::config::Config::from_map(&std::collections::HashMap::new()).unwrap();
    assert!(on.two_factor);
    let off = std::collections::HashMap::from([("SENDCAST_TWO_FACTOR".to_string(), "off".to_string())]);
    assert!(!crate::config::Config::from_map(&off).unwrap().two_factor);
    let bad = std::collections::HashMap::from([("SENDCAST_TWO_FACTOR".to_string(), "maybe".to_string())]);
    assert_eq!(crate::config::Config::from_map(&bad).unwrap_err().var, "SENDCAST_TWO_FACTOR");
}

#[tokio::test]
async fn the_list_shows_a_comment_with_its_state_and_a_retry_button() {
    let (app, _d) = test_app().await;
    let base = serve(app.clone()).await;
    let session = signed_in(&app).await;
    let post = published_post(&app, 60).await;
    let target: String = app
        .store
        .read(|c| Ok(c.query_row("SELECT id FROM targets WHERE post_id = ?1", [&post], |r| r.get(0))?))
        .unwrap();
    app.store
        .write(|tx| {
            crate::core::comments::store(tx, &target, Some("Full story: {link:fake}"), app.now())?;
            tx.execute(
                "UPDATE comments SET state = 'failed', reason = 'Fake answered 400: comments are closed' WHERE target_id = ?1",
                [&target],
            )?;
            Ok(())
        })
        .unwrap();
    let html = client()
        .get(format!("{base}/calendar?view=list"))
        .header("cookie", &session)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("data-comment-state=\"failed\""), "{html}");
    assert!(html.contains("comment failed"));
    assert!(html.contains(&format!("data-op=\"retry-comment\" data-target-id=\"{target}\"")));
    assert!(html.contains("comments are closed"));

    // The composer is told which connectors take comments.
    let compose = client()
        .get(format!("{base}/compose/{post}"))
        .header("cookie", &session)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        compose.contains("\"comments\":{\"counting\":\"chars\",\"max\":200}"),
        "the fake connector's rules"
    );
}

#[test]
fn boot_json_never_leaves_the_script_block_and_stays_json() {
    let v = json!({"a": "<!-- <script> </script>"});
    let s = boot_json(&v);
    assert!(!s.contains('<'), "{s}");
    assert_eq!(serde_json::from_str::<Value>(&s).unwrap(), v);
}
