use std::time::Duration;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jiff::Timestamp;
use reqwest::{Client, RequestBuilder, StatusCode, redirect::Policy};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::{net::TcpListener, time::timeout};
use url::Url;

use crate::stand_in;

// Pinned from https://mcp.notion.com/.well-known/oauth-authorization-server.
const ISSUER: &str = "https://mcp.notion.com";
const RESOURCE: &str = "https://mcp.notion.com/mcp";
const LISTEN_ERROR: &str = "I couldn't wait for the browser's answer. Try again.";
const TOO_LATE: &str = "The Notion sign-in took too long. Try again.";
const UNREADABLE: Trouble = Trouble::Other("I couldn't read Notion's answer. Try again in a moment.");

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
    workspace_name: Option<String>,
}

/// Why Notion gave no tokens.
#[derive(Debug, PartialEq)]
pub(super) enum Trouble {
    /// It doesn't accept the sign-in, so only a new one helps.
    Refused,
    /// This may pass.
    Other(&'static str),
}

impl From<Trouble> for String {
    fn from(trouble: Trouble) -> Self {
        match trouble {
            Trouble::Refused => "Notion refused the sign-in. Try connecting again.",
            Trouble::Other(words) => words,
        }
        .into()
    }
}

pub(super) fn issuer() -> String {
    stand_in::address("notion", ISSUER)
}

impl Session {
    pub(super) fn expired(&self) -> bool {
        self.expires_at.is_some_and(|end| end <= Timestamp::now().as_second() + 60)
    }

    /// Whether it ran out for good.
    pub(super) fn is_over(&self) -> bool {
        self.expired() && self.refresh_token.is_none()
    }

    #[cfg(any(feature = "direct", test))]
    pub(super) async fn refresh(&mut self, issuer: &str) -> Result<(), Trouble> {
        let request = client().map_err(Trouble::Other)?.post(format!("{issuer}/token")).form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", self.refresh_token.as_deref().ok_or(Trouble::Refused)?),
            ("client_id", self.client_id.as_str()),
            ("resource", RESOURCE),
        ]);
        self.update(fetch(request).await?)
    }

    fn update(&mut self, tokens: Tokens) -> Result<(), Trouble> {
        if tokens.access_token.trim().is_empty() {
            return Err(UNREADABLE);
        }
        self.access_token = tokens.access_token;
        self.expires_at = tokens.expires_in.map(|seconds| Timestamp::now().as_second().saturating_add(seconds));
        if tokens.refresh_token.is_some() {
            self.refresh_token = tokens.refresh_token;
        }
        Ok(())
    }
}

pub(super) fn client() -> Result<Client, &'static str> {
    let builder = Client::builder();
    #[cfg(test)]
    let builder = builder.no_proxy();
    builder
        .redirect(Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| "I couldn't start the Notion connection. Restart GucciBot and try again.")
}

async fn fetch<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, Trouble> {
    let unreachable = "I couldn't reach Notion. Check your internet connection and try again.";
    let response = request.send().await.map_err(|_| Trouble::Other(unreachable))?;
    match response.status() {
        StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED => Err(Trouble::Refused),
        status if status.is_success() => response.json().await.map_err(|_| UNREADABLE),
        _ => Err(Trouble::Other("Notion isn't answering right now. Try again in a minute.")),
    }
}

fn random() -> Result<String, String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| "I couldn't start a secure Notion sign-in.")?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// The new sign-in, with the name of its workspace if Notion says.
pub(super) async fn sign_in() -> Result<(Session, Option<String>), String> {
    authorize(&issuer(), |url| stand_in::open(url.as_str()).map_err(String::from)).await
}

async fn authorize(issuer: &str, open: impl FnOnce(Url) -> Result<(), String>) -> Result<(Session, Option<String>), String> {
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
    let code = timeout(Duration::from_secs(300), callback(listener, state)).await.map_err(|_| TOO_LATE)??;
    let request = http.post(format!("{issuer}/token")).form(&[
        ("grant_type", "authorization_code"),
        ("client_id", client_id.as_str()),
        ("redirect_uri", &redirect),
        ("code", &code),
        ("code_verifier", &verifier),
        ("resource", RESOURCE),
    ]);
    let mut session = Session { client_id, access_token: String::new(), refresh_token: None, expires_at: None };
    let mut tokens: Tokens = fetch(request).await?;
    let workspace = tokens.workspace_name.take();
    session.update(tokens)?;
    Ok((session, workspace))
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
        answer = receive.recv() => answer.flatten().ok_or_else(|| "You didn't approve GucciBot in Notion.".into()),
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
                        Json(json!({"access_token":"initial","refresh_token":"first","expires_in":0,"workspace_name":"Ada's Notion"}))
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
        let (mut session, workspace) = session.unwrap();
        assert_eq!(workspace.as_deref(), Some("Ada's Notion"));
        assert!(session.expired() && !session.is_over());
        session.refresh(&issuer).await.unwrap();
        assert!(!session.expired());
        assert!(session.access_token == "updated");
        assert!(session.refresh_token.as_deref() == Some("second"));
        let response = client().unwrap().post(format!("{issuer}/redirect")).send().await.unwrap();
        assert!(response.status().is_redirection());
    }

    #[cfg(feature = "direct")]
    #[tokio::test]
    async fn only_a_refusal_ends_a_sign_in() {
        let old = || Session {
            client_id: "test".into(),
            access_token: "old".into(),
            refresh_token: Some("first".into()),
            expires_at: Some(0),
        };
        let refresh = async |status: u16| {
            let answer = move || async move { (StatusCode::from_u16(status).unwrap(), "{\"error\":\"private\"}") };
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let issuer = format!("http://{}", listener.local_addr().unwrap());
            let router = Router::new().route("/token", post(answer));
            tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
            let mut session = old();
            let done = session.refresh(&issuer).await.unwrap_err();
            assert!(session.access_token == "old" && session.refresh_token.as_deref() == Some("first"));
            done
        };
        for status in [400, 401] {
            assert_eq!(refresh(status).await, Trouble::Refused);
        }
        for status in [200, 429, 500, 503] {
            assert!(matches!(refresh(status).await, Trouble::Other(words) if !words.contains("private")), "{status}");
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let nowhere = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        assert!(matches!(old().refresh(&nowhere).await, Err(Trouble::Other(_))));
        let mut last = Session { refresh_token: None, ..old() };
        assert!(last.is_over());
        assert_eq!(last.refresh(&nowhere).await, Err(Trouble::Refused));
    }
}
