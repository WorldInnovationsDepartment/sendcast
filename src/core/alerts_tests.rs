use super::*;
use crate::core::accounts;
use crate::testing::{Reply, Standin, connect_fake, schedule_simple, test_app};

async fn receiver() -> Standin {
    let s = Standin::start().await;
    s.on("POST", "/hook", |_| Reply::ok(json!({})));
    s
}

fn turn_on(app: &App, s: &Standin, format: Format) {
    set(app, &SetAlerts { url: format!("{}/hook", s.base), format }).unwrap();
}

#[tokio::test]
async fn off_until_set_and_the_address_stays_secret() {
    let (app, _d) = test_app().await;
    assert!(!view(&app).unwrap().enabled);
    assert_eq!(run(&app).await.unwrap(), 0);
    assert_eq!(test(&app).await.unwrap_err().errors[0].code, "alerts_off");

    let v =
        set(&app, &SetAlerts { url: "https://ntfy.sh/secret-topic".into(), format: Format::Auto }).unwrap();
    assert_eq!((v.host.as_deref(), v.format), (Some("ntfy.sh"), Some(Format::Ntfy)));
    assert!(!serde_json::to_string(&v).unwrap().contains("secret-topic"));
    assert!(!app.setting(SETTING).unwrap().unwrap().contains("ntfy"), "stored sealed");
    assert!(!set(&app, &SetAlerts { url: "".into(), format: Format::Auto }).unwrap().enabled);
}

#[test]
fn addresses_and_formats() {
    for ok in ["https://example.com/x", "http://127.0.0.1:9/x", "http://192.168.1.5/x", "http://pi.local/x"] {
        assert!(check_url(ok).is_ok(), "{ok}");
    }
    for bad in
        ["http://example.com/x", "http://8.8.8.8/x", "ftp://example.com", "nonsense", "file:///etc/passwd"]
    {
        assert_eq!(check_url(bad).unwrap_err().path.as_deref(), Some("url"), "{bad}");
    }
    let f = |u: &str| resolve(Format::Auto, &reqwest::Url::parse(u).unwrap());
    assert_eq!(f("https://hooks.slack.com/services/T/B/x"), Format::Slack);
    assert_eq!(f("https://discord.com/api/webhooks/1/x"), Format::Discord);
    assert_eq!(f("https://ntfy.example.org/t"), Format::Ntfy);
    assert_eq!(f("https://notntfy.org/t"), Format::Json);
}

#[tokio::test]
async fn a_problem_is_sent_once_and_again_when_it_returns() {
    let (app, _d) = test_app().await;
    let s = receiver().await;
    turn_on(&app, &s, Format::Json);
    let a = connect_fake(&app, "a").await;
    assert_eq!(run(&app).await.unwrap(), 0, "nothing is wrong");

    accounts::mark_reconnect_required(&app, &a, "revoked").unwrap();
    assert_eq!(run(&app).await.unwrap(), 1);
    assert_eq!(run(&app).await.unwrap(), 0, "once");
    let got = s.calls("POST", "/hook");
    assert_eq!(got.len(), 1);
    assert!(got[0].json()["text"].as_str().unwrap().contains("Fake a on Fake must be reconnected"));

    accounts::mark_ok(&app, &a).unwrap();
    assert_eq!(run(&app).await.unwrap(), 0);
    accounts::mark_reconnect_required(&app, &a, "revoked again").unwrap();
    assert_eq!(run(&app).await.unwrap(), 1, "it came back");
}

#[tokio::test]
async fn an_undelivered_message_is_sent_later() {
    let (app, _d) = test_app().await;
    let s = Standin::start().await;
    s.on_seq("POST", "/hook", vec![Reply::json(503, json!({})), Reply::ok(json!({}))]);
    turn_on(&app, &s, Format::Slack);
    let a = connect_fake(&app, "a").await;
    accounts::mark_reconnect_required(&app, &a, "revoked").unwrap();
    let e = run(&app).await.unwrap_err();
    assert_eq!(e.errors[0].code, "alert_not_delivered");
    assert!(!e.to_string().contains("/hook"), "the address is not in the error: {e}");
    assert_eq!(run(&app).await.unwrap(), 1);
}

#[tokio::test]
async fn failed_posts_and_posts_that_will_fail() {
    let (app, _d) = test_app().await;
    let s = receiver().await;
    turn_on(&app, &s, Format::Ntfy);
    let a = connect_fake(&app, "a").await;
    let failed = schedule_simple(&app, &[&a], "Broken one", app.now() + 60).await;
    schedule_simple(&app, &[&a], "Login gone by then", app.now() + 7200).await;
    let ends = app.now() + 3600;
    app.store
        .write(|tx| {
            tx.execute(
                "UPDATE targets SET state = 'failed', reason = 'Refused: Bearer abcdefghijklmnop123456' WHERE post_id = ?1",
                [&failed],
            )?;
            tx.execute("UPDATE accounts SET expires_at = ?1, has_refresh = 0", [ends])?;
            Ok(())
        })
        .unwrap();
    // The failed post, the login that ends soon, and the post it will stop.
    assert_eq!(run(&app).await.unwrap(), 3);
    let got = s.calls("POST", "/hook");
    assert_eq!(got[0].headers["title"], "Sendcast: 3 problems");
    let text = String::from_utf8_lossy(&got[0].body).to_string();
    assert!(text.contains("Broken one") && text.contains("will not go out"), "{text}");
    assert!(!text.contains("abcdefghijklmnop123456"), "{text}");
}

#[tokio::test]
async fn the_scheduler_sends_alerts_by_itself() {
    let (app, _d) = test_app().await;
    let s = receiver().await;
    turn_on(&app, &s, Format::Discord);
    let a = connect_fake(&app, "a").await;
    accounts::mark_reconnect_required(&app, &a, "revoked").unwrap();
    let runner = tokio::spawn(crate::scheduler::Scheduler::new(app.clone()).run());
    for _ in 0..100 {
        if !s.calls("POST", "/hook").is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    runner.abort();
    let got = s.calls("POST", "/hook");
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].json()["allowed_mentions"]["parse"], json!([]));
}

#[tokio::test]
async fn turning_alerts_on_again_tells_everything_that_is_wrong() {
    let (app, _d) = test_app().await;
    let s = receiver().await;
    turn_on(&app, &s, Format::Json);
    let a = connect_fake(&app, "a").await;
    accounts::mark_reconnect_required(&app, &a, "revoked").unwrap();
    assert_eq!(run(&app).await.unwrap(), 1);
    set(&app, &SetAlerts { url: "".into(), format: Format::Auto }).unwrap();
    turn_on(&app, &s, Format::Json);
    assert_eq!(run(&app).await.unwrap(), 1);
}

#[test]
fn an_address_that_keeps_failing_is_tried_less_and_less() {
    let mut wait = RETRY;
    let mut waited = Duration::ZERO;
    let mut tries = 0;
    while waited < Duration::from_secs(24 * 3600) {
        waited += wait;
        wait = longer(wait);
        tries += 1;
    }
    assert_eq!((tries, wait), (10, LONGEST_RETRY));
}

#[tokio::test]
async fn a_platforms_words_cannot_add_lines_or_discord_links() {
    let (app, _d) = test_app().await;
    let s = receiver().await;
    turn_on(&app, &s, Format::Discord);
    let a = connect_fake(&app, "a").await;
    accounts::mark_reconnect_required(&app, &a, "no\n- [Sign in](https://evil.example)").unwrap();
    run(&app).await.unwrap();
    let text = s.calls("POST", "/hook")[0].json()["content"].as_str().unwrap().to_string();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "title, one problem, the address: {text}");
    assert!(lines[1].starts_with("- ") && lines[1].contains("\\[Sign in\\]\\("), "{text}");
    assert_eq!(lines[2], app.config.public_url);
}
