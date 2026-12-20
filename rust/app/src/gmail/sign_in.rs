use std::time::Duration;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{StreamExt, stream::FuturesUnordered};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::{sleep, timeout},
};
use url::{Url, form_urlencoded};
use uuid::Uuid;

use super::{Account, Client, Google, Saved, Trouble, answer, draft, grant, http, hush, read, revoke};

const SCOPES: [&str; 2] = ["https://www.googleapis.com/auth/gmail.readonly", "https://www.googleapis.com/auth/gmail.send"];
const PATIENCE: Duration = Duration::from_secs(300);

/// A sign-in that waits for the user to finish in the browser. Dropping it closes the port.
pub struct SignIn {
    google: Google,
    client: Client,
    listener: TcpListener,
    redirect: String,
    address: Url,
    /// Proves to Google that whoever brings the code also asked for it.
    verifier: String,
    /// Comes back with the browser, so no other page can slip in an answer.
    state: String,
}

hush!(SignIn);

impl SignIn {
    pub async fn begin(google: Google, client: Client) -> Result<Self, Trouble> {
        let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|_| Trouble::NoPort)?;
        let redirect = format!("http://{}", listener.local_addr().map_err(|_| Trouble::NoPort)?);
        let (verifier, state) = (random(), random());
        let mut address = google.sign_in.clone();
        address.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", &client.client_id),
            ("redirect_uri", &redirect),
            ("scope", &SCOPES.join(" ")),
            ("state", &state),
            ("code_challenge", &URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier))),
            ("code_challenge_method", "S256"),
            ("access_type", "offline"),
            ("prompt", "consent"),
        ]);
        Ok(Self { google, client, listener, redirect, address, verifier, state })
    }

    /// The page to open in the browser.
    pub fn address(&self) -> &str {
        self.address.as_str()
    }

    /// Waits for the user, at most five minutes.
    pub async fn finish(self) -> Result<Account, Trouble> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Profile {
            email_address: String,
        }
        let code = timeout(PATIENCE, self.code()).await.map_err(|_| Trouble::TooLate)??;
        let Self { google, client, listener, redirect, verifier, .. } = self;
        drop(listener);
        let http = http();
        let fields =
            [("grant_type", "authorization_code"), ("code", &*code), ("redirect_uri", &redirect), ("code_verifier", &verifier)];
        let granted = grant(&google, &http, &client, &fields).await?;
        let refresh_token = granted.refresh_token.clone().unwrap_or_default();
        let token = if refresh_token.is_empty() { granted.access_token.clone() } else { refresh_token.clone() };
        let email = async {
            let scopes: Vec<_> = granted.scope.split(' ').collect();
            if !SCOPES.iter().all(|scope| scopes.contains(scope)) {
                return Err(Trouble::Unticked);
            }
            if refresh_token.is_empty() {
                return Err(Trouble::Refused);
            }
            let profile = google.mail.join("profile").expect("Google has web addresses");
            let profile: Profile = read(answer(http.get(profile).bearer_auth(&granted.access_token)).await?).await?;
            draft::address(&profile.email_address).map(String::from).ok_or(Trouble::NoAnswer)
        };
        match email.await {
            Ok(email) => {
                let saved = Saved { client, refresh_token, email };
                Ok(Account::new(google, http, saved, Some(granted.access())))
            }
            Err(trouble) => {
                // Nothing would ever use it, so Google shouldn't keep it.
                _ = revoke(&google, &http, &token).await;
                Err(trouble)
            }
        }
    }

    /// What the browser brings back from Google.
    async fn code(&self) -> Result<String, Trouble> {
        // A browser may open connections it doesn't use yet, so none of them may hold up the next.
        let mut browsers = FuturesUnordered::new();
        loop {
            tokio::select! {
                browser = self.listener.accept(), if browsers.len() < 16 => match browser {
                    Ok((browser, _)) => browsers.push(timeout(Duration::from_secs(5), self.greet(browser))),
                    Err(_) => sleep(Duration::from_millis(100)).await,
                },
                Some(heard) = browsers.next() => if let Ok(Some(heard)) = heard {
                    return heard;
                }
            }
        }
    }

    /// Answers one request of the browser. Gives what it says if it comes from Google's page.
    async fn greet(&self, browser: TcpStream) -> Option<Result<String, Trouble>> {
        let mut browser = BufReader::new(browser).take(16_384);
        let mut request = String::new();
        // All of it, since closing with a part unread would cut the browser off before it has the page.
        while !request.ends_with("\r\n\r\n") {
            if browser.read_line(&mut request).await.ok()? == 0 {
                return None;
            }
        }
        let heard = self.hear(&request);
        let (status, words) = match heard {
            Some(_) => ("200 OK", "You can close this tab and go back to GucciBot."),
            None => ("404 Not Found", "Nothing here."),
        };
        let page = format!(
            "<!doctype html><meta charset=utf-8><title>GucciBot</title><body style='font:18px system-ui;padding:3em'>{words}"
        );
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let mut browser = browser.into_inner();
        _ = browser.write_all(reply.as_bytes()).await;
        _ = browser.shutdown().await;
        heard
    }

    fn hear(&self, request: &str) -> Option<Result<String, Trouble>> {
        let query = request.strip_prefix("GET /?")?.split(' ').next()?;
        let field = |name| form_urlencoded::parse(query.as_bytes()).find(|(it, _)| it == name).map(|(_, value)| value);
        if field("state")? != self.state {
            return None;
        }
        match (field("code"), field("error")) {
            (Some(code), None) => Some(Ok(code.into())),
            (_, Some(error)) if error == "access_denied" => Some(Err(Trouble::Declined)),
            (_, Some(_)) => Some(Err(Trouble::Refused)),
            (None, None) => None,
        }
    }
}

/// 32 random bytes, less the few bits that mark a UUID.
fn random() -> String {
    URL_SAFE_NO_PAD.encode([Uuid::new_v4().into_bytes(), Uuid::new_v4().into_bytes()].concat())
}
