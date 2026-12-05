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
    let after = http.get(format!("{base}/")).header("cookie", &cookie).send().await.unwrap();
    assert_eq!(after.status(), 303, "the old session no longer opens pages");
    assert_eq!(after.headers()["location"], "/signin");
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
        "second sign-in factor",
        "No built-in `https`",
        "secret key",
        "full control",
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
    assert!(page.contains("Keys are saved (client ID id)"));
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
        assert!(page.contains(&format!("<strong>Page {i}</strong>")), "{page}");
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
