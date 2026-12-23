use std::sync::{Arc, Mutex};

use axum::{Json, Router, http::StatusCode, routing::post};
use serde_json::json;
use tokio::net::TcpListener;

use super::*;

/// Stands in for Keychain or Credential Manager. None can't be read.
struct Safe(Mutex<Option<Vec<u8>>>);

impl Vault for Safe {
    fn read(&self) -> Result<Vec<u8>, &'static str> {
        self.0.lock().unwrap().clone().ok_or(STORE)
    }

    fn write(&self, secret: &[u8]) -> Result<(), &'static str> {
        *self.0.lock().unwrap() = Some(secret.into());
        Ok(())
    }

    fn delete(&self) -> Result<(), &'static str> {
        *self.0.lock().unwrap() = Some(vec![]);
        Ok(())
    }
}

fn safe(saved: &Value) -> Arc<Safe> {
    Arc::new(Safe(Mutex::new(Some(saved.to_string().into_bytes()))))
}

fn saved(store: &Safe) -> Value {
    serde_json::from_slice(&store.read().unwrap()).unwrap()
}

/// What Plugins shows of it.
fn shown(store: &Safe) -> Value {
    json!(Access::new("first".into(), load(store)))
}

fn access(access: &str, workspace: Option<&str>, problem: Option<&str>) -> Value {
    json!({"bot": "first", "access": access, "workspace": workspace, "problem": problem})
}

fn whole(session: Value) -> Value {
    let mut whole = json!({"client_id": "test", "access_token": "old-token", "refresh_token": "first", "expires_at": 4e9 as i64});
    whole.as_object_mut().unwrap().extend(session.as_object().unwrap().clone());
    json!({"id": "original", "credential": {"Whole": whole}})
}

/// Notion, which answers a new sign-in and a call with these.
async fn notion(store: &Arc<Safe>, token: (u16, Value), call: (u16, Value)) -> Place {
    let answer = |(status, body): (u16, Value)| post(move || async move { (StatusCode::from_u16(status).unwrap(), Json(body)) });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://{}", listener.local_addr().unwrap());
    let router =
        Router::new().route("/token", answer(token)).route("/mcp", answer(call.clone())).route("/v1/search", answer(call));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let (mcp, rest) = (format!("{issuer}/mcp"), format!("{issuer}/v1"));
    Place { mcp, rest, issuer, store: Some(store.clone()) }
}

fn proposal(action: Value, unconfirmed: Option<&str>) -> Proposal {
    Proposal {
        id: "change".into(),
        bot: "first".into(),
        preview: String::new(),
        check_first: false,
        pages: vec![],
        provider: "codex",
        unconfirmed: unconfirmed.map(String::from),
        connection: "original".into(),
        ask: String::new(),
        action: serde_json::from_value(action).unwrap(),
    }
}

fn search() -> Proposal {
    proposal(json!({"tool": "search", "query": "Trip"}), None)
}

fn found() -> (u16, Value) {
    (200, json!({"id": 1, "result": {"content": [{"type": "text", "text": "Trip"}]}}))
}

const DOWN: (u16, Value) = (503, Value::Null);

#[test]
fn connections_from_before_are_still_there() {
    let selected = json!({"id": "a", "credential": {"Selected": "secret"}, "unconfirmed": "change"});
    assert_eq!(shown(&safe(&selected)), access("selected", None, None));
    for session in [
        json!({"client_id": "test", "access_token": "secret"}),
        json!({"client_id": "test", "access_token": "secret", "refresh_token": null, "expires_at": null}),
        // It gets a new one the next time it's used.
        json!({"client_id": "test", "access_token": "secret", "refresh_token": "first", "expires_at": 1}),
    ] {
        let store = safe(&json!({"id": "b", "credential": {"Whole": session}}));
        assert_eq!(shown(&store), access("whole", None, None));
        // And an earlier version can still read what this one saves.
        load(&*store).unwrap().unwrap().save(&*store).unwrap();
        assert_eq!(saved(&store).as_object().unwrap().len(), 2);
    }
    let lapsed = json!({"client_id": "test", "access_token": "secret", "expires_at": 1});
    let lapsed = safe(&json!({"id": "c", "credential": {"Whole": lapsed}}));
    assert_eq!(shown(&lapsed), access("whole", None, Some(ENDED)));
}

#[test]
fn nothing_saved_is_off_and_what_cannot_be_read_is_unknown() {
    assert_eq!(shown(&Safe(Mutex::new(Some(vec![])))), access("off", None, None));
    for store in [Safe(Mutex::new(None)), Safe(Mutex::new(Some(b"secret".to_vec())))] {
        let shown = shown(&store);
        assert_eq!(shown, access("unknown", None, Some(STORE)));
        assert!(STORE.contains("Try again") && !shown.to_string().contains("secret\""));
    }
}

#[test]
fn a_new_connection_takes_over_the_change_to_check() {
    let mut before = whole(json!({}));
    before.as_object_mut().unwrap().extend([("unconfirmed".into(), "change".into()), ("is_over".into(), true.into())]);
    // Also from a connection this version can't read.
    for before in [before, json!({"credential": "newer", "unconfirmed": "change"})] {
        let store = safe(&before);
        let name = format!("  {}", "Ada ".repeat(100));
        replace(&*store, Credential::Selected("new-token".into()), Some(name.clone())).unwrap();
        let after = saved(&store);
        assert_eq!((&after["unconfirmed"], &after["credential"]), (&json!("change"), &json!({"Selected": "new-token"})));
        assert!(after["id"] != "original" && after["is_over"].is_null());
        assert_eq!(after["workspace"].as_str().unwrap().len(), LONGEST_NAME);
    }
    let store = Safe(Mutex::new(Some(vec![])));
    replace(&store, Credential::Selected("new-token".into()), Some(" ".into())).unwrap();
    assert_eq!(shown(&store), access("selected", None, None));
    assert!(saved(&store).get("unconfirmed").is_none());

    // What it had can't be seen, so it isn't written over.
    let locked = Safe(Mutex::new(None));
    assert!(replace(&locked, Credential::Selected("new-token".into()), None).is_err());
    assert!(locked.0.lock().unwrap().is_none());
}

#[tokio::test]
async fn only_what_looks_like_a_token_goes_to_notion() {
    for typed in [None, Some(""), Some("  "), Some("two words"), Some("schlüssel"), Some(&*"x".repeat(1025))] {
        let refusal = with_token("no address", typed.map(String::from)).await.err().unwrap();
        assert_eq!(refusal, NOT_A_TOKEN);
    }
}

#[tokio::test]
async fn an_ended_sign_in_stays_ended_until_the_user_connects_again() {
    let refused = || (400, json!({"error": "invalid_grant", "error_description": "private"}));
    let signed_out = || (401, json!({"message": "private"}));
    let expired = whole(json!({"expires_at": 1}));
    let selected = json!({"id": "original", "credential": {"Selected": "old-token"}});
    for (before, token, call) in
        [(expired, refused(), found()), (whole(json!({})), refused(), signed_out()), (selected, DOWN, signed_out())]
    {
        let store = safe(&before);
        let place = notion(&store, token, call).await;
        assert_eq!(shown(&store)["problem"], Value::Null);
        assert_eq!(search().ask(&place, || true).await, Ok(Err(api::Trouble::SignedOut)));
        assert_eq!(shown(&store)["problem"], ENDED);
        assert_eq!(saved(&store)["credential"], before["credential"], "nothing else changed");

        replace(&*store, Credential::Selected("new-token".into()), Some("Ada's Notion".into())).unwrap();
        assert_eq!(shown(&store), access("selected", Some("Ada's Notion"), None));
        // What the user saw before is for the old connection.
        assert_eq!(search().ask(&place, || true).await, Err(CHANGED.into()));
        assert_eq!(shown(&store)["problem"], Value::Null);
    }
}

#[tokio::test]
async fn an_outage_does_not_end_a_sign_in() {
    let expired = whole(json!({"expires_at": 1}));
    for (before, call) in [(&expired, found()), (&whole(json!({})), DOWN), (&whole(json!({})), (429, json!({})))] {
        let store = safe(before);
        let place = notion(&store, DOWN, call).await;
        let done = search().ask(&place, || true).await;
        assert!(!matches!(done, Ok(Ok(_) | Err(api::Trouble::SignedOut))), "{done:?}");
        assert_eq!((shown(&store), saved(&store)), (access("whole", None, None), before.clone()));
    }
    let renewed = || (200, json!({"access_token": "new-token", "expires_in": 3600}));
    // Also when Notion doesn't take a token that should still be good: one more try, with a new one.
    let store = safe(&whole(json!({})));
    let place = notion(&store, renewed(), (401, json!({}))).await;
    assert_eq!(search().ask(&place, || true).await, Ok(Err(api::Trouble::SignedOut)));
    assert_eq!(saved(&store)["credential"]["Whole"]["access_token"], "new-token");
    let store = safe(&expired);
    let place = notion(&store, renewed(), found()).await;
    assert_eq!(search().ask(&place, || true).await, Ok(Ok(api::Answer::Gave("Trip".into()))));
    assert_eq!(saved(&store)["credential"]["Whole"]["access_token"], "new-token");
    assert_eq!(saved(&store)["credential"]["Whole"]["refresh_token"], "first");
}

#[tokio::test]
async fn a_change_is_only_left_to_check_when_it_may_have_arrived() {
    for (call, unconfirmed) in [((401, json!({})), Some("earlier")), (DOWN, Some("change"))] {
        let mut before = whole(json!({}));
        before["unconfirmed"] = "earlier".into();
        let store = safe(&before);
        let place = notion(&store, DOWN, call).await;
        let write = proposal(json!({"tool": "createPage", "title": "Trip", "text": "Pack boots."}), Some("earlier"));
        assert!(!matches!(write.ask(&place, || true).await, Ok(Ok(_))));
        assert_eq!(saved(&store)["unconfirmed"].as_str(), unconfirmed);
    }
}

#[tokio::test]
async fn giving_up_on_the_browser_ends_the_wait() {
    let waiting = tokio::spawn(unless_cancelled(std::future::pending::<Result<(), String>>()));
    tokio::task::yield_now().await;
    cancel();
    assert_eq!(waiting.await.unwrap(), Err("Cancelled.".into()));
    assert_eq!(unless_cancelled(async { Ok(1) }).await, Ok(1), "only what was waiting then");
}
