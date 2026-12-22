use std::time::Duration;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jiff::Timestamp;
use reqwest::{Client, RequestBuilder, redirect::Policy};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::{net::TcpListener, time::timeout};
use url::Url;

use crate::stand_in;

// Pinned from https://mcp.notion.com/.well-known/oauth-authorization-server.
const ISSUER: &str = "https://mcp.notion.com";
const RESOURCE: &str = "https://mcp.notion.com/mcp";
const RECONNECT: &str = "Please reconnect Notion in GucciBot.";
const LISTEN_ERROR: &str = "I couldn't wait for the browser's answer.";

#[derive(Serialize, Deserialize)]
pub(super) struct Session {
    client_id: String,
    pub(super) access_token: String,
    refresh_token: Option<String>,
    expires_at: Option<i64>,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
}

impl Session {
    pub(super) fn expired(&self) -> bool {
        self.expires_at.is_some_and(|end| end <= Timestamp::now().as_second() + 60)
    }

    pub(super) async fn refresh(&mut self) -> Result<(), String> {
        self.refresh_at(&stand_in::address("notion", ISSUER)).await
    }

    async fn refresh_at(&mut self, issuer: &str) -> Result<(), String> {
        let request = client()?.post(format!("{issuer}/token")).form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", self.refresh_token.as_deref().ok_or(RECONNECT)?),
            ("client_id", self.client_id.as_str()),
            ("resource", RESOURCE),
        ]);
        self.update(fetch(request).await?)
    }

    fn update(&mut self, tokens: Tokens) -> Result<(), String> {
        if tokens.access_token.trim().is_empty() {
            return Err(RECONNECT.into());
        }
        self.access_token = tokens.access_token;
        self.expires_at = tokens.expires_in.map(|seconds| Timestamp::now().as_second().saturating_add(seconds));
        if tokens.refresh_token.is_some() {
            self.refresh_token = tokens.refresh_token;
        }
        Ok(())
    }
}

fn client() -> Result<Client, String> {
    let builder = Client::builder();
    #[cfg(test)]
    let builder = builder.no_proxy();
    builder
        .redirect(Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| "I couldn't start the Notion connection.".into())
}

async fn fetch<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, String> {
    let response = request.send().await.map_err(|_| "I couldn't reach Notion.")?;
    if !response.status().is_success() {
        return Err("Notion refused the sign-in. Please reconnect Notion in GucciBot.".into());
    }
    response.json().await.map_err(|_| "I couldn't read Notion's sign-in response.".into())
}

fn random() -> Result<String, String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| "I couldn't start a secure Notion sign-in.")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) async fn sign_in() -> Result<Session, String> {
    authorize(&stand_in::address("notion", ISSUER), |url| stand_in::open(url.as_str()).map_err(String::from)).await
}

async fn authorize(issuer: &str, open: impl FnOnce(Url) -> Result<(), String>) -> Result<Session, String> {
    #[derive(Deserialize)]
    struct Registration {
        client_id: String,
    }

    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|_| LISTEN_ERROR)?;
    let redirect = format!("http://{}/callback", listener.local_addr().map_err(|_| LISTEN_ERROR)?);
    let http = client()?;
    let registration = json!({
        "client_name": "GucciBot",
        "redirect_uris": [redirect],
        "token_endpoint_auth_method": "none",
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"]
    });
    let Registration { client_id } = fetch(http.post(format!("{issuer}/register")).json(&registration)).await?;
    let state = random()?;
    let verifier = random()?;
    let mut url = Url::parse(&format!("{issuer}/authorize")).expect("fixed OAuth endpoint");
    url.query_pairs_mut().extend_pairs([
        ("response_type", "code"),
        ("client_id", client_id.as_str()),
        ("redirect_uri", &redirect),
        ("state", &state),
        ("code_challenge", &URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier))),
        ("code_challenge_method", "S256"),
        ("resource", RESOURCE),
    ]);
    open(url)?;
    let code = timeout(Duration::from_secs(300), callback(listener, state)).await.map_err(|_| "Notion sign-in timed out.")??;
    let request = http.post(format!("{issuer}/token")).form(&[
        ("grant_type", "authorization_code"),
        ("client_id", client_id.as_str()),
        ("redirect_uri", &redirect),
        ("code", &code),
        ("code_verifier", &verifier),
        ("resource", RESOURCE),
    ]);
    let mut session = Session { client_id, access_token: String::new(), refresh_token: None, expires_at: None };
    session.update(fetch(request).await?)?;
    Ok(session)
}

async fn callback(listener: TcpListener, state: String) -> Result<String, String> {
    use axum::{Router, extract::Query, http::StatusCode, routing::get};

    #[derive(Deserialize)]
    struct Answer {
        state: String,
        iss: Option<String>,
        code: Option<String>,
        error: Option<String>,
    }

    let (send, mut receive) = tokio::sync::mpsc::channel(1);
    let route = get(move |Query(answer): Query<Answer>| async move {
        if answer.state != state || answer.iss.is_some_and(|issuer| issuer != ISSUER) {
            return Err(StatusCode::BAD_REQUEST);
        }
        let code = answer.code.filter(|code| !code.is_empty() && answer.error.is_none());
        let _ = send.try_send(code);
        Ok((
            [("cache-control", "no-store"), ("referrer-policy", "no-referrer")],
            "You can close this tab and return to GucciBot.",
        ))
    });
    let server = axum::serve(listener, Router::new().route("/callback", route));
    tokio::select! {
        _ = server => Err(LISTEN_ERROR.into()),
        answer = receive.recv() => answer.flatten().ok_or_else(|| "Notion sign-in wasn't approved.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::Form, response::Redirect, routing::post};
    use std::{
        collections::HashMap,
        sync::{Arc, OnceLock},
    };

    #[tokio::test]
    async fn denial_ignores_code_and_does_not_echo_provider_errors() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let browser = async {
            let url = format!("http://{address}/callback?state=test&error=access_denied&error_description=private&code=ignored");
            client().unwrap().get(url).send().await.unwrap()
        };
        let (answer, response) = tokio::join!(callback(listener, "test".into()), browser);
        assert!(response.status().is_success());
        assert!(answer.is_err_and(|message| !message.contains("private")));
    }

    #[tokio::test]
    async fn sign_in_and_refresh() {
        let challenge = Arc::new(OnceLock::new());
        let expected = challenge.clone();
        let routes = Router::new()
            .route(
                "/register",
                post(|Json(body): Json<serde_json::Value>| async move {
                    assert_eq!(body["token_endpoint_auth_method"], "none");
                    assert!(body["redirect_uris"][0].as_str().unwrap().starts_with("http://127.0.0.1:"));
                    Json(json!({"client_id":"test"}))
                }),
            )
            .route(
                "/token",
                post(move |Form(fields): Form<HashMap<String, String>>| async move {
                    assert_eq!(fields["resource"], RESOURCE);
                    assert_eq!(fields["client_id"], "test");
                    if fields["grant_type"] == "authorization_code" {
                        assert!(fields["code"] == "test");
                        assert!(expected.get() == Some(&URL_SAFE_NO_PAD.encode(Sha256::digest(&fields["code_verifier"]))));
                        Json(json!({"access_token":"initial","refresh_token":"first","expires_in":0}))
                    } else {
                        assert_eq!(fields["grant_type"], "refresh_token");
                        assert!(fields["refresh_token"] == "first");
                        Json(json!({"access_token":"updated","refresh_token":"second","expires_in":3600}))
                    }
                }),
            )
            .route("/redirect", post(|| async { Redirect::temporary("/register") }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });

        let (start, page) = tokio::sync::oneshot::channel();
        let flow = authorize(&issuer, |url| start.send(url).map_err(|_| "Browser closed".into()));
        let browser = async {
            let url = page.await.unwrap();
            let query = url.query_pairs().collect::<HashMap<_, _>>();
            assert_eq!(query["code_challenge_method"], "S256");
            challenge.set(query["code_challenge"].to_string()).unwrap();
            let redirect = query["redirect_uri"].to_string();
            let state = query["state"].to_string();
            let browser = Client::builder().no_proxy().build().unwrap();
            for (value, issuer) in [("wrong", ISSUER), (&*state, "wrong"), (&*state, ISSUER)] {
                let mut page = Url::parse(&redirect).unwrap();
                page.query_pairs_mut().extend_pairs([("state", value), ("iss", issuer), ("code", "test")]);
                let status = browser.get(page).send().await.unwrap().status();
                assert_eq!(status.is_success(), value == state && issuer == ISSUER);
            }
        };
        let (session, ()) = timeout(Duration::from_secs(5), async { tokio::join!(flow, browser) }).await.unwrap();
        let mut session = session.unwrap();
        assert!(session.expired());
        session.refresh_at(&issuer).await.unwrap();
        assert!(!session.expired());
        assert!(session.access_token == "updated");
        assert!(session.refresh_token.as_deref() == Some("second"));
        let response = client().unwrap().post(format!("{issuer}/redirect")).send().await.unwrap();
        assert!(response.status().is_redirection());
    }
}
