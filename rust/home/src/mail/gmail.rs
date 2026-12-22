//! The user's Gmail, with the client they made for themselves at Google.

#[cfg(test)]
pub(crate) mod fake;
mod letter;
#[cfg(test)]
mod tests;

use std::{cmp::Reverse, sync::Arc};

use base64::{Engine, engine::general_purpose::URL_SAFE};
use futures_util::{StreamExt, TryStreamExt, stream};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Mutex;
use url::Url;
use uuid::Uuid;

use self::letter::Message;
use super::{
    Draft, Heading, Letter, Trouble, Watch,
    browser::Browser,
    draft, hush, is_from,
    web::{self, Token, accepted, answer, grant, http, post, read},
};
use crate::{stand_in, view::Watched};

const SCOPES: [&str; 2] = ["https://www.googleapis.com/auth/gmail.readonly", "https://www.googleapis.com/auth/gmail.send"];
/// How much new mail to look at for each watch.
const MOST_NEW: usize = 20;

hush!(Client, Account, SignIn);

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

impl Client {
    fn fields(&self) -> [(&str, &str); 2] {
        [("client_id", &self.client_id), ("client_secret", &self.client_secret)]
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

/// A signed-in Gmail account. Copies share one access token.
#[derive(Clone)]
pub struct Account(Arc<Inner>);

struct Inner {
    id: Uuid,
    google: Google,
    http: reqwest::Client,
    saved: Saved,
    /// Locked while a new one is on its way, so nobody else asks for another.
    token: Mutex<Option<Token>>,
}

impl Account {
    fn new(id: Uuid, google: Google, http: reqwest::Client, saved: Saved, token: Option<Token>) -> Self {
        Self(Arc::new(Inner { id, google, http, saved, token: Mutex::new(token) }))
    }

    /// Nothing when `saved` isn't what [`Self::saved`] gave.
    pub fn restore(id: Uuid, google: Google, saved: &[u8]) -> Option<Self> {
        let saved: Saved = serde_json::from_slice(saved).ok()?;
        draft::address(&saved.email)?;
        Some(Self::new(id, google, http(), saved, None))
    }

    /// For the vault, and nowhere else.
    pub fn saved(&self) -> Vec<u8> {
        serde_json::to_vec(&self.0.saved).expect("text always fits in JSON")
    }

    /// Whose sign-in a [`super::Drawer`] holds.
    pub fn id(&self) -> Uuid {
        self.0.id
    }

    pub fn client(&self) -> &Client {
        &self.0.saved.client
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

    /// See [`super::Account::arrived`].
    pub async fn arrived(&self, watches: &[Watch], checked: i64) -> Result<Vec<Heading>, Trouble> {
        let mut new = vec![];
        for watch in watches {
            let search = format!("in:inbox -from:me {} after:{}", search_for(&watch.what), watch.start(checked));
            let found = self.headings(&search, MOST_NEW).await?;
            let is_meant = |it: &Heading| !matches!(&watch.what, Watched::From(sender) if !is_from(sender, it));
            new.extend(found.into_iter().filter(|it| it.at >= watch.since && is_meant(it)));
        }
        Ok(new)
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

    /// See [`super::Account::send`].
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

    async fn call(&self, request: RequestBuilder) -> Result<Response, Trouble> {
        web::call(request, async |refused: Option<&str>| self.token(refused).await).await
    }

    /// An access token that still works, other than the `refused` one.
    async fn token(&self, refused: Option<&str>) -> Result<String, Trouble> {
        let Inner { google, http, saved, token, .. } = &*self.0;
        let mut token = token.lock().await;
        if let Some(token) = &*token
            && token.is_fresh()
            && refused != Some(&token.text)
        {
            return Ok(token.text.clone());
        }
        let fields = [("grant_type", "refresh_token"), ("refresh_token", &*saved.refresh_token)];
        let fresh = grant(http, &google.token, &[&saved.client.fields(), &fields[..]].concat()).await?.token();
        Ok(token.insert(fresh).text.clone())
    }
}

/// A sign-in that waits for the user to finish in the browser.
pub struct SignIn {
    google: Google,
    client: Client,
    browser: Browser,
    redirect: String,
    address: Url,
}

impl SignIn {
    pub async fn begin(google: Google, client: Client) -> Result<Self, Trouble> {
        let browser = Browser::wait().await?;
        let redirect = format!("http://127.0.0.1:{}", browser.port()?);
        let more = [("access_type", "offline"), ("prompt", "consent")];
        let address = browser.page(&google.sign_in, &client.client_id, &redirect, &SCOPES.join(" "), &more);
        Ok(Self { google, client, browser, redirect, address })
    }

    /// The page to open in the browser.
    pub fn address(&self) -> &str {
        self.address.as_str()
    }

    pub async fn finish(self) -> Result<Account, Trouble> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Profile {
            email_address: String,
        }
        let Self { google, client, browser, redirect, .. } = self;
        let code = browser.finish().await?;
        let http = http();
        let fields = [
            ("grant_type", "authorization_code"),
            ("code", &*code.code),
            ("redirect_uri", &redirect),
            ("code_verifier", &code.verifier),
        ];
        let granted = grant(&http, &google.token, &[&client.fields(), &fields[..]].concat()).await?;
        let refresh_token = granted.refresh_token.clone().unwrap_or_default();
        let token = if refresh_token.is_empty() { granted.access_token.clone() } else { refresh_token.clone() };
        let email = async {
            let scopes: Vec<_> = granted.scope.iter().flat_map(|it| it.split(' ')).collect();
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
                Ok(Account::new(Uuid::new_v4(), google, http, saved, Some(granted.token())))
            }
            Err(trouble) => {
                // Nothing would ever use it, so Google shouldn't keep it.
                _ = revoke(&google, &http, &token).await;
                Err(trouble)
            }
        }
    }
}

fn search_for(what: &Watched) -> String {
    match what {
        Watched::From(sender) => format!("from:{sender}"),
        Watched::Important => "is:important".into(),
        Watched::Primary => "category:primary".into(),
        Watched::Updates => "category:updates".into(),
        Watched::Promotions => "category:promotions".into(),
        Watched::Social => "category:social".into(),
        Watched::Forums => "category:forums".into(),
    }
}

async fn revoke(google: &Google, http: &reqwest::Client, token: &str) -> Result<(), Trouble> {
    accepted(answer(post(http, &google.revoke, &[("token", token)])).await?).map(drop)
}
