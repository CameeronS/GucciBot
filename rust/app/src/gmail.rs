//! The user's own Gmail: signing in, searching, reading, and sending a finished draft.
//! Tokens, addresses and mail never reach a log from here.

mod draft;
#[cfg(test)]
pub(crate) mod fake;
mod letter;
mod sign_in;
#[cfg(test)]
mod tests;

use std::{cmp::Reverse, fmt, sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE};
use futures_util::{StreamExt, TryStreamExt, stream};
use guccibot_core::sign_in::form;
use jiff::{SignedDuration, Timestamp};
use reqwest::{RequestBuilder, Response, StatusCode, redirect::Policy, retry};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use tokio::sync::Mutex;
use url::Url;

use crate::stand_in;

use self::letter::Message;
pub use self::{
    draft::Draft,
    letter::{Heading, Letter},
    sign_in::SignIn,
};

const TIMEOUT: Duration = Duration::from_secs(30);
/// How long before an access token runs out we get the next one.
const MARGIN: SignedDuration = SignedDuration::from_secs(60);

/// A `Debug` that only names the type, since what's inside must never reach a log.
macro_rules! hush {
    ($($secret:ident),+) => {$(
        impl std::fmt::Debug for $secret {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.debug_struct(stringify!($secret)).finish_non_exhaustive()
            }
        }
    )+};
}
use hush;

hush!(Client, Account);

/// Where Google is.
#[derive(Clone)]
pub struct Google {
    sign_in: Url,
    token: Url,
    revoke: Url,
    /// Everything about the signed-in user's mail is under here, so it ends in a slash.
    mail: Url,
}

impl Google {
    pub fn real() -> Self {
        let url = |name, real| Url::parse(&stand_in::address(name, real)).expect("Google has web addresses");
        Self {
            sign_in: url("google/auth", "https://accounts.google.com/o/oauth2/v2/auth"),
            token: url("google/token", "https://oauth2.googleapis.com/token"),
            revoke: url("google/revoke", "https://oauth2.googleapis.com/revoke"),
            mail: url("google/mail/", "https://gmail.googleapis.com/gmail/v1/users/me/"),
        }
    }
}

/// What went wrong, in words that never hold mail, addresses, searches or tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// Google no longer accepts the sign-in.
    SignedOut,
    /// Google said no, and did nothing.
    Refused,
    /// The request never got to Google.
    Unreachable,
    /// There's no telling whether Google did it.
    NoAnswer,
    /// The user said no in the browser.
    Declined,
    /// The user left out reading or sending in the browser.
    Unticked,
    /// The user never finished in the browser.
    TooLate,
    /// This computer wouldn't let us wait for the browser.
    NoPort,
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::SignedOut => "Gmail is signed out. Sign in again in Settings.",
            Self::Refused => "Google refused the request.",
            Self::Unreachable => "Google couldn't be reached.",
            Self::NoAnswer => "Google didn't give a clear answer.",
            Self::Declined => "You didn't let GucciBot use Gmail.",
            Self::Unticked => "GucciBot needs to both read and send mail. Sign in again and tick both boxes.",
            Self::TooLate => "The Google sign-in timed out. Try again.",
            Self::NoPort => "I couldn't wait for the browser's answer.",
        })
    }
}

impl std::error::Error for Trouble {}

/// The OAuth client the user made for themselves at Google.
#[derive(Clone, Serialize, Deserialize)]
pub struct Client {
    client_id: String,
    client_secret: String,
}

impl Client {
    /// Reads the file Google gives for it. The addresses in there are ignored, so a doctored file can't
    /// have the sign-in go elsewhere.
    pub fn read(file: &[u8]) -> Result<Self, &'static str> {
        #[derive(Deserialize)]
        struct File {
            installed: Option<Client>,
            web: Option<serde::de::IgnoredAny>,
        }
        const UNREADABLE: &str = "That isn't the JSON file Google gives for a Desktop app client.";
        let file: File = serde_json::from_slice(file).map_err(|_| UNREADABLE)?;
        match file.installed {
            Some(client) if !client.client_id.is_empty() && !client.client_secret.is_empty() => Ok(client),
            None if file.web.is_some() => {
                Err("That file is for a web application. Make a client of the type Desktop app at Google and use its file.")
            }
            _ => Err(UNREADABLE),
        }
    }
}

/// What outlives the app, in the vault.
#[derive(Clone, Serialize, Deserialize)]
struct Saved {
    #[serde(flatten)]
    client: Client,
    refresh_token: String,
    email: String,
}

/// What stays in memory.
struct Access {
    token: String,
    until: Timestamp,
}

/// A signed-in Gmail account. Copies share one access token.
#[derive(Clone)]
pub struct Account(Arc<Inner>);

struct Inner {
    google: Google,
    http: reqwest::Client,
    saved: Saved,
    /// Locked while a new one is on its way, so nobody else asks for another.
    access: Mutex<Option<Access>>,
}

impl Account {
    fn new(google: Google, http: reqwest::Client, saved: Saved, access: Option<Access>) -> Self {
        Self(Arc::new(Inner { google, http, saved, access: Mutex::new(access) }))
    }

    /// Nothing when `saved` isn't what [`Self::saved`] gave.
    pub fn restore(google: Google, saved: &[u8]) -> Option<Self> {
        let saved: Saved = serde_json::from_slice(saved).ok()?;
        draft::address(&saved.email)?;
        Some(Self::new(google, http(), saved, None))
    }

    /// For the vault, and nowhere else.
    pub fn saved(&self) -> Vec<u8> {
        serde_json::to_vec(&self.0.saved).expect("text always fits in JSON")
    }

    pub fn email(&self) -> &str {
        &self.0.saved.email
    }

    /// The letters Gmail finds for `search`, newest first.
    pub async fn search(&self, search: &str, most: usize) -> Result<Vec<Letter>, Trouble> {
        Ok(self.find(search, most, &[("format", "full")]).await?.iter().map(Message::letter).collect())
    }

    /// The same, without fetching what they say.
    pub async fn headings(&self, search: &str, most: usize) -> Result<Vec<Heading>, Trouble> {
        let only = [("format", "metadata"), ("metadataHeaders", "From"), ("metadataHeaders", "Subject")];
        Ok(self.find(search, most, &only).await?.iter().map(Message::heading).collect())
    }

    async fn find(&self, search: &str, most: usize, how: &[(&str, &str)]) -> Result<Vec<Message>, Trouble> {
        #[derive(Deserialize)]
        struct Found {
            #[serde(default)]
            messages: Vec<Id>,
        }
        #[derive(Deserialize)]
        struct Id {
            id: String,
        }
        if most == 0 {
            return Ok(vec![]);
        }
        let most = most.min(500);
        let found = self.get(&["messages"], &[("q", search), ("maxResults", &most.to_string())]).await?;
        let found: Found = read(found).await?;
        let fetch = async |it: Id| {
            let response = self.get(&["messages", &it.id], how).await?;
            // Deleted just now.
            if response.status() == StatusCode::NOT_FOUND { Ok(None) } else { read(response).await.map(Some) }
        };
        let messages = stream::iter(found.messages.into_iter().take(most).map(fetch)).buffered(5);
        let messages: Vec<Option<Message>> = messages.try_collect().await?;
        let mut messages: Vec<Message> = messages.into_iter().flatten().collect();
        messages.sort_by_key(|message| Reverse(message.at()));
        Ok(messages)
    }

    /// Sends it once. After [`Trouble::NoAnswer`] it may have gone out, and after any other trouble it surely didn't.
    pub async fn send(&self, draft: &Draft) -> Result<(), Trouble> {
        let mut letter = json!({"raw": URL_SAFE.encode(draft.mime(self.email()))});
        if let Some(thread) = draft.thread() {
            letter["threadId"] = thread.into();
        }
        let request = self.0.http.post(self.page(&["messages", "send"]));
        let request = request.header("Content-Type", "application/json").body(letter.to_string());
        accepted(self.call(request).await?).map(drop)
    }

    /// Has Google forget the sign-in.
    pub async fn revoke(&self) -> Result<(), Trouble> {
        revoke(&self.0.google, &self.0.http, &self.0.saved.refresh_token).await
    }

    fn page(&self, path: &[&str]) -> Url {
        let mut page = self.0.google.mail.clone();
        page.path_segments_mut().expect("Google has web addresses").pop_if_empty().extend(path);
        page
    }

    async fn get(&self, path: &[&str], query: &[(&str, &str)]) -> Result<Response, Trouble> {
        let mut page = self.page(path);
        page.query_pairs_mut().extend_pairs(query);
        self.call(self.0.http.get(page)).await
    }

    /// Makes a request as the user. It only goes out a second time when Google turned the first away
    /// for its access token.
    async fn call(&self, request: RequestBuilder) -> Result<Response, Trouble> {
        let again = request.try_clone();
        let unsent = |trouble| if trouble == Trouble::NoAnswer { Trouble::Unreachable } else { trouble };
        let token = self.token(None).await.map_err(unsent)?;
        let response = answer(request.bearer_auth(&token)).await?;
        match again {
            Some(again) if response.status() == StatusCode::UNAUTHORIZED => {
                let token = self.token(Some(&token)).await.map_err(unsent)?;
                answer(again.bearer_auth(token)).await
            }
            _ => Ok(response),
        }
    }

    /// An access token that still works, other than the `refused` one.
    async fn token(&self, refused: Option<&str>) -> Result<String, Trouble> {
        let Inner { google, http, saved, access } = &*self.0;
        let mut access = access.lock().await;
        if let Some(access) = &*access
            && access.until > Timestamp::now() + MARGIN
            && refused != Some(&access.token)
        {
            return Ok(access.token.clone());
        }
        let fields = [("grant_type", "refresh_token"), ("refresh_token", &saved.refresh_token)];
        let fresh = grant(google, http, &saved.client, &fields).await?.access();
        Ok(access.insert(fresh).token.clone())
    }
}

fn http() -> reqwest::Client {
    // A redirect could take a token elsewhere, and a retry could send a letter twice.
    let http = reqwest::Client::builder().timeout(TIMEOUT).redirect(Policy::none()).retry(retry::never());
    http.build().expect("the web client has no unusual settings")
}

async fn answer(request: RequestBuilder) -> Result<Response, Trouble> {
    // The error itself may quote the address, and with it a search.
    request.send().await.map_err(|error| if error.is_connect() { Trouble::Unreachable } else { Trouble::NoAnswer })
}

fn accepted(response: Response) -> Result<Response, Trouble> {
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED => Err(Trouble::SignedOut),
        StatusCode::REQUEST_TIMEOUT => Err(Trouble::NoAnswer),
        status if status.is_client_error() => Err(Trouble::Refused),
        _ => Err(Trouble::NoAnswer),
    }
}

async fn read<T: DeserializeOwned>(response: Response) -> Result<T, Trouble> {
    let body = accepted(response)?.bytes().await.map_err(|_| Trouble::NoAnswer)?;
    serde_json::from_slice(&body).map_err(|_| Trouble::NoAnswer)
}

/// What Google's token address hands out.
#[derive(Deserialize)]
struct Grant {
    access_token: String,
    /// In seconds.
    expires_in: u32,
    #[serde(default)]
    scope: String,
    refresh_token: Option<String>,
}

impl Grant {
    fn access(self) -> Access {
        Access { token: self.access_token, until: Timestamp::now() + SignedDuration::from_secs(self.expires_in.into()) }
    }
}

async fn grant(google: &Google, http: &reqwest::Client, client: &Client, fields: &[(&str, &str)]) -> Result<Grant, Trouble> {
    #[derive(Deserialize)]
    struct Refusal {
        error: String,
    }
    let ours = [("client_id", &*client.client_id), ("client_secret", &client.client_secret)];
    let response = answer(post(http, &google.token, &[&ours, fields].concat())).await?;
    if response.status() != StatusCode::BAD_REQUEST {
        return read(response).await;
    }
    let refusal = response.bytes().await.ok().and_then(|body| serde_json::from_slice::<Refusal>(&body).ok());
    Err(if refusal.is_some_and(|it| it.error == "invalid_grant") { Trouble::SignedOut } else { Trouble::Refused })
}

async fn revoke(google: &Google, http: &reqwest::Client, token: &str) -> Result<(), Trouble> {
    accepted(answer(post(http, &google.revoke, &[("token", token)])).await?).map(drop)
}

fn post(http: &reqwest::Client, address: &Url, fields: &[(&str, &str)]) -> RequestBuilder {
    http.post(address.clone()).header("Content-Type", "application/x-www-form-urlencoded").body(form(fields))
}
