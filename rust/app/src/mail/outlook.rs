//! The user's Outlook, for work, school or at home, through Microsoft Graph. `docs/outlook.md` says where Microsoft
//! documents what this counts on. The app is a public client there: it has an id and no secret.

mod calendar;
#[cfg(test)]
pub(crate) mod fake;
mod letter;
#[cfg(test)]
mod tests;

use std::{
    cmp::Reverse,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
};

use base64::{Engine, engine::general_purpose::STANDARD};
use jiff::Timestamp;
use reqwest::{RequestBuilder, Response};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use url::Url;
use uuid::Uuid;

use self::{calendar::Happening, letter::Message};
use super::{
    Access, Draft, Drawer, Heading, Letter, NewEvent, Trouble, Watch,
    browser::Browser,
    draft,
    event::Days,
    hush,
    web::{self, Token, accepted, answer, grant, http, read},
};
use crate::stand_in;

pub use self::calendar::Agenda;

/// What reading takes. The first has Microsoft hand out refresh tokens, and the second lets the app ask whose account it is.
const READ: [&str; 4] = ["offline_access", "User.Read", "Mail.Read", "Calendars.Read"];
/// What sending and adding take on top of that.
const WRITE: [&str; 2] = ["Mail.Send", "Calendars.ReadWrite"];
/// How much new mail to look at, also after the computer was off for a while.
const MOST_NEW: usize = 500;
const MOST_EVENTS: usize = 100;

hush!(Account, SignIn);

/// Where Microsoft is.
#[derive(Clone)]
pub struct Microsoft {
    sign_in: Url,
    token: Url,
    /// Ends in a slash.
    graph: Url,
    /// The app as Microsoft knows it, in builds that bring it along.
    pub client: Option<String>,
}

impl Microsoft {
    pub fn real() -> Self {
        let oauth = stand_in::address("microsoft/oauth2/v2.0", "https://login.microsoftonline.com/common/oauth2/v2.0");
        let graph = stand_in::address("graph", "https://graph.microsoft.com/v1.0");
        let url = |address: String| Url::parse(&address).expect("Microsoft has web addresses");
        Self {
            sign_in: url(format!("{oauth}/authorize")),
            token: url(format!("{oauth}/token")),
            graph: url(format!("{graph}/")),
            client: option_env!("GUCCIBOT_OUTLOOK_CLIENT_ID").and_then(client_id),
        }
    }
}

/// An Application (client) ID from what the user typed.
pub fn client_id(typed: &str) -> Option<String> {
    Uuid::try_parse(typed.trim()).ok().map(|id| id.to_string())
}

/// What to ask Microsoft for.
fn scopes(access: Access) -> String {
    let more = if access == Access::Write { &WRITE[..] } else { &[] };
    [&READ, more].concat().join(" ")
}

/// Whether what Microsoft gave is enough. The names may come back with Graph's address in front.
fn covers(granted: &str, access: Access) -> bool {
    let granted: Vec<_> = granted.split(' ').map(|it| it.rsplit('/').next().unwrap_or(it)).collect();
    let has = |name: &str| granted.iter().any(|it| it.eq_ignore_ascii_case(name));
    let can_read = has("Mail.Read") && (has("Calendars.Read") || has("Calendars.ReadWrite"));
    can_read && (access == Access::Read || WRITE.iter().all(|it| has(it)))
}

/// What outlives the app, in the vault.
#[derive(Serialize, Deserialize)]
struct Saved {
    client_id: String,
    refresh_token: String,
    email: String,
}

/// A signed-in account. Copies share its tokens.
#[derive(Clone)]
pub struct Account(Arc<Inner>);

struct Inner {
    id: Uuid,
    microsoft: Microsoft,
    http: reqwest::Client,
    drawer: Drawer,
    client: String,
    email: String,
    /// Whether the user lets it send and add. Off, it also asks Microsoft for tokens that can't.
    may_write: AtomicBool,
    /// Locked while new ones are on their way, so nobody else asks for others.
    tokens: Mutex<Tokens>,
}

struct Tokens {
    /// Microsoft gives another one each time it's used.
    refresh: String,
    is_kept: bool,
    access: Option<Token>,
    /// What `access` was asked for.
    access_for: Access,
}

impl Account {
    /// Nothing when `saved` isn't what [`Self::keep`] kept.
    pub fn restore(id: Uuid, microsoft: Microsoft, drawer: Drawer, saved: &[u8], access: Access) -> Option<Self> {
        let saved: Saved = serde_json::from_slice(saved).ok()?;
        draft::address(&saved.email)?;
        let tokens = Tokens { refresh: saved.refresh_token, is_kept: true, access: None, access_for: access };
        Some(Self(Arc::new(Inner {
            id,
            microsoft,
            http: http(),
            drawer,
            client: saved.client_id,
            email: saved.email,
            may_write: (access == Access::Write).into(),
            tokens: tokens.into(),
        })))
    }

    pub fn email(&self) -> &str {
        &self.0.email
    }

    /// Whose sign-in a [`Drawer`] holds.
    pub fn id(&self) -> Uuid {
        self.0.id
    }

    pub fn access(&self) -> Access {
        if self.0.may_write.load(SeqCst) { Access::Write } else { Access::Read }
    }

    /// From now on it only reads, whatever Microsoft would let it do.
    pub fn only_read(&self) {
        self.0.may_write.store(false, SeqCst);
    }

    /// See [`super::Account::keep`].
    pub async fn keep(&self, drawer: &Drawer) -> Result<(), &'static str> {
        // No new token can come in between.
        let mut tokens = self.0.tokens.lock().await;
        drawer.put(self.0.id, self.saved(&tokens)).await?;
        tokens.is_kept = true;
        Ok(())
    }

    /// For the vault, and nowhere else.
    fn saved(&self, tokens: &Tokens) -> Vec<u8> {
        let Inner { client, email, .. } = &*self.0;
        let saved = Saved { client_id: client.clone(), refresh_token: tokens.refresh.clone(), email: email.clone() };
        serde_json::to_vec(&saved).expect("text always fits in JSON")
    }

    /// The letters Outlook finds for `search`, newest first.
    pub async fn search(&self, search: &str, most: usize) -> Result<Vec<Letter>, Trouble> {
        const FIELDS: &str = "id,conversationId,receivedDateTime,subject,from,toRecipients,replyTo,internetMessageId,\
            internetMessageHeaders,body";
        let search = format!("\"{}\"", search.replace('\\', "\\\\").replace('"', "\\\""));
        // Microsoft takes no other order along with a search.
        let query = [("$search", &*search), ("$top", &most.to_string()), ("$select", FIELDS)];
        let mut found: Vec<Message> = self.list("me/messages", &query).await?.value;
        found.truncate(most);
        found.sort_by_key(|message| Reverse(message.at()));
        Ok(found.into_iter().map(Message::letter).collect())
    }

    /// See [`super::Account::arrived`].
    pub async fn arrived(&self, watches: &[Watch], checked: i64) -> Result<Vec<Heading>, Trouble> {
        const FIELDS: &str = "id,receivedDateTime,subject,from,importance,inferenceClassification";
        let Some(start) = watches.iter().map(|watch| watch.start(checked)).min() else { return Ok(vec![]) };
        let start = Timestamp::from_second(start).unwrap_or_default();
        let query = [
            ("$filter", &*format!("receivedDateTime ge {start}")),
            ("$orderby", "receivedDateTime desc"),
            ("$top", &MOST_NEW.to_string()),
            ("$select", FIELDS),
        ];
        let found: Vec<Message> = self.list("me/mailFolders/inbox/messages", &query).await?.value;
        let is_new = |it: &&Message| {
            !it.is_from(self.email()) && watches.iter().any(|watch| it.at() >= watch.since && it.is_about(&watch.what))
        };
        Ok(found.iter().filter(is_new).map(Message::heading).collect())
    }

    /// What's on the calendar in these days, the earliest first.
    pub async fn agenda(&self, days: Days) -> Result<Agenda, Trouble> {
        const FIELDS: &str = "id,subject,start,end,isAllDay,isCancelled,location,organizer,attendees,body";
        let (start, end) = days.times().ok_or(Trouble::Refused)?;
        let query = [
            ("startDateTime", &*start.to_string()),
            ("endDateTime", &end.to_string()),
            ("$orderby", "start/dateTime"),
            ("$top", &MOST_EVENTS.to_string()),
            ("$select", FIELDS),
        ];
        let found = self.list::<Happening>("me/calendarView", &query).await?;
        Ok(Agenda::new(found.value, found.next.is_some(), days, self.email()))
    }

    /// See [`super::Account::send`].
    pub async fn send(&self, draft: &Draft) -> Result<(), Trouble> {
        // The same bytes that Gmail would get, so what goes out is what the card says there too.
        let letter = STANDARD.encode(draft.mime(self.email()));
        self.write("me/sendMail", "text/plain", letter).await
    }

    /// Adds it and has Microsoft invite the guests. After [`Trouble::NoAnswer`] it may be there, and after any other
    /// trouble it surely isn't.
    pub async fn add(&self, event: &NewEvent) -> Result<(), Trouble> {
        let add = async |event| self.write("me/events", "application/json", event).await;
        match add(calendar::written(event, true)).await {
            // Microsoft doesn't know every time zone by the name that this computer has for it.
            Err(Trouble::Refused) => add(calendar::written(event, false)).await,
            done => done,
        }
    }

    async fn write(&self, page: &str, kind: &str, body: String) -> Result<(), Trouble> {
        if self.access() != Access::Write {
            return Err(Trouble::ReadOnly);
        }
        let request = self.0.http.post(self.page(page)).header("Content-Type", kind).body(body);
        accepted(self.call(request).await?).map(drop)
    }

    async fn list<T: for<'a> Deserialize<'a>>(&self, page: &str, query: &[(&str, &str)]) -> Result<List<T>, Trouble> {
        let mut page = self.page(page);
        page.query_pairs_mut().extend_pairs(query);
        // Times come in UTC unless another zone is asked for.
        let request = self.0.http.get(page).header("Prefer", "outlook.body-content-type=\"text\"");
        read(self.call(request).await?).await
    }

    fn page(&self, page: &str) -> Url {
        self.0.microsoft.graph.join(page).expect("Microsoft has web addresses")
    }

    async fn call(&self, request: RequestBuilder) -> Result<Response, Trouble> {
        web::call(request, async |refused: Option<&str>| self.token(refused).await).await
    }

    /// An access token that still works, other than the `refused` one.
    async fn token(&self, refused: Option<&str>) -> Result<String, Trouble> {
        let (this, refused) = (self.clone(), refused.map(String::from));
        // A new refresh token may come along, which has to be kept even if nobody waits for this any more.
        tokio::spawn(async move { this.renew(refused).await }).await.unwrap_or(Err(Trouble::NoAnswer))
    }

    async fn renew(&self, refused: Option<String>) -> Result<String, Trouble> {
        let Inner { id, microsoft, http, drawer, client, .. } = &*self.0;
        let mut tokens = self.0.tokens.lock().await;
        let access = self.access();
        if let Some(token) = &tokens.access
            && token.is_fresh()
            && tokens.access_for == access
            && refused.as_ref() != Some(&token.text)
        {
            return Ok(token.text.clone());
        }
        let scopes = scopes(access);
        let fields =
            [("client_id", &**client), ("grant_type", "refresh_token"), ("refresh_token", &tokens.refresh), ("scope", &scopes)];
        let mut granted = grant(http, &microsoft.token, &fields).await?;
        if let Some(next) = granted.refresh_token.take().filter(|it| !it.is_empty()) {
            (tokens.refresh, tokens.is_kept) = (next, false);
        }
        if !tokens.is_kept {
            match drawer.renew(*id, self.saved(&tokens)).await {
                Ok(()) => tokens.is_kept = true,
                // It's still in memory, and goes there along with the next one.
                Err(why) => log::warn!("Couldn't keep the renewed Outlook sign-in: {why}"),
            }
        }
        tokens.access_for = access;
        Ok(tokens.access.insert(granted.token()).text.clone())
    }
}

/// What Graph lists.
#[derive(Deserialize)]
struct List<T> {
    value: Vec<T>,
    #[serde(rename = "@odata.nextLink")]
    next: Option<serde::de::IgnoredAny>,
}

/// A sign-in that waits for the user to finish in the browser.
pub struct SignIn {
    microsoft: Microsoft,
    client: String,
    access: Access,
    drawer: Drawer,
    browser: Browser,
    redirect: String,
    address: Url,
}

impl SignIn {
    pub async fn begin(microsoft: Microsoft, drawer: Drawer, client: String, access: Access) -> Result<Self, Trouble> {
        let browser = Browser::wait().await?;
        // Microsoft takes any port for this name, and not for 127.0.0.1.
        let redirect = format!("http://localhost:{}", browser.port()?);
        let more = [("response_mode", "query"), ("prompt", "select_account")];
        let address = browser.page(&microsoft.sign_in, &client, &redirect, &scopes(access), &more);
        Ok(Self { microsoft, client, access, drawer, browser, redirect, address })
    }

    /// The page to open in the browser.
    pub fn address(&self) -> &str {
        self.address.as_str()
    }

    pub async fn finish(self) -> Result<Account, Trouble> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Me {
            mail: Option<String>,
            user_principal_name: Option<String>,
        }
        let Self { microsoft, client, access, drawer, browser, redirect, .. } = self;
        let code = browser.finish().await?;
        let (http, scopes) = (http(), scopes(access));
        let fields = [
            ("client_id", &*client),
            ("grant_type", "authorization_code"),
            ("code", &code.code),
            ("redirect_uri", &redirect),
            ("code_verifier", &code.verifier),
            ("scope", &scopes),
        ];
        // There's no sign-in yet that could have run out.
        let refused = |trouble| if trouble == Trouble::SignedOut { Trouble::Refused } else { trouble };
        let mut granted = grant(&http, &microsoft.token, &fields).await.map_err(refused)?;
        if granted.scope.as_ref().is_some_and(|scope| !covers(scope, access)) {
            return Err(Trouble::Unticked);
        }
        let refresh = granted.refresh_token.take().filter(|it| !it.is_empty()).ok_or(Trouble::Refused)?;
        let mut me = microsoft.graph.join("me").expect("Microsoft has web addresses");
        me.query_pairs_mut().append_pair("$select", "mail,userPrincipalName");
        let me: Me = read(answer(http.get(me).bearer_auth(&granted.access_token)).await?).await.map_err(refused)?;
        let email = [me.mail, me.user_principal_name].into_iter().flatten().find(|it| draft::address(it).is_some());
        let tokens = Tokens { refresh, is_kept: false, access: Some(granted.token()), access_for: access };
        Ok(Account(Arc::new(Inner {
            id: Uuid::new_v4(),
            microsoft,
            http,
            drawer,
            client,
            email: email.ok_or(Trouble::NoAnswer)?,
            may_write: (access == Access::Write).into(),
            tokens: tokens.into(),
        })))
    }
}
