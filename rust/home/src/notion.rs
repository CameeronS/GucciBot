#[cfg(feature = "direct")]
mod api;
mod oauth;
#[cfg(feature = "direct")]
mod reader;
mod token;

#[cfg(feature = "direct")]
pub use reader::Reader;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Notify;
use uuid::Uuid;

use crate::{
    stand_in,
    vault::{System, Vault},
};

const STORE: &str =
    "I couldn't get to this bot's Notion connection in secure storage. Try again. If that doesn't help, connect it again.";
const CHANGED: &str = "The bot or connection changed. Ask again.";
const ENDED: &str = "Notion ended this sign-in. Choose Reconnect.";
const NOT_A_TOKEN: &str = "That isn't a Notion token. Copy the one of your internal connection from Notion and paste it here.";
/// Windows keeps at most 2,560 bytes in one secret, and the sign-in needs most of them.
const LONGEST_NAME: usize = 100;
#[cfg(feature = "direct")]
const OFF: &str = "Connect Notion for this bot in Plugins first.";

#[derive(Serialize, Deserialize)]
enum Credential {
    Selected(String),
    Whole(oauth::Session),
}

#[derive(Serialize, Deserialize)]
struct Connection {
    id: String,
    credential: Credential,
    /// A change Notion didn't confirm. Asking for it again could make it twice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unconfirmed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace: Option<String>,
    /// Notion doesn't accept it any more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    is_over: bool,
}

impl Connection {
    /// Gets a new access token. False when Notion ended the sign-in, or it's a token that can't be renewed.
    #[cfg(feature = "direct")]
    async fn renew(&mut self, place: &Place, store: &dyn Vault) -> Result<bool, String> {
        let Credential::Whole(session) = &mut self.credential else { return Ok(false) };
        match session.refresh(&place.issuer).await {
            Ok(()) => self.save(store).map(|()| true),
            Err(oauth::Trouble::Refused) => Ok(false),
            Err(trouble) => Err(trouble.into()),
        }
    }

    /// Only the user can connect again.
    #[cfg(feature = "direct")]
    fn end(mut self, store: &dyn Vault) -> Result<Result<api::Answer, api::Trouble>, String> {
        self.is_over = true;
        self.save(store)?;
        Ok(Err(api::Trouble::SignedOut))
    }

    fn mode(&self) -> &'static str {
        match self.credential {
            Credential::Selected(_) => "selected",
            Credential::Whole(_) => "whole",
        }
    }

    fn is_over(&self) -> bool {
        self.is_over || matches!(&self.credential, Credential::Whole(session) if session.is_over())
    }

    fn save(&self, store: &dyn Vault) -> Result<(), String> {
        store.write(&serde_json::to_vec(self).map_err(|_| STORE)?)?;
        Ok(())
    }
}

fn vault(bot: &str) -> Result<System, String> {
    if bot != guccibot_core::roster::FIRST_ID && !Uuid::try_parse(bot).is_ok_and(|id| format!("{:X}", id.hyphenated()) == bot) {
        return Err(CHANGED.into());
    }
    Ok(System { service: stand_in::secret(&format!("notion.{bot}")), account: "connection", problem: STORE })
}

fn load(store: &dyn Vault) -> Result<Option<Connection>, String> {
    let bytes = store.read()?;
    if bytes.is_empty() {
        return Ok(None);
    }
    serde_json::from_slice(&bytes).map(Some).map_err(|_| STORE.into())
}

/// Saves a new connection in the place of an older one.
fn replace(store: &dyn Vault, credential: Credential, workspace: Option<String>) -> Result<Connection, String> {
    // Also from one that can't be read any more, as the change may still have arrived.
    let old = serde_json::from_slice::<Value>(&store.read()?).unwrap_or_default();
    let workspace = workspace.map(|name| name.trim().chars().take(LONGEST_NAME).collect::<String>());
    let connection = Connection {
        id: Uuid::new_v4().to_string(),
        credential,
        unconfirmed: old["unconfirmed"].as_str().map(String::from),
        workspace: workspace.filter(|name| !name.is_empty()),
        is_over: false,
    };
    connection.save(store)?;
    Ok(connection)
}

/// What a bot can use of Notion, for Plugins.
#[derive(Debug, PartialEq, Serialize)]
pub struct Access {
    bot: String,
    access: &'static str,
    workspace: Option<String>,
    problem: Option<String>,
}

impl Access {
    #[cfg(feature = "direct")]
    pub fn is_on(&self) -> bool {
        ["selected", "whole"].contains(&self.access)
    }

    pub fn off(bot: String) -> Self {
        Self::new(bot, Ok(None))
    }

    fn new(bot: String, saved: Result<Option<Connection>, String>) -> Self {
        let (access, workspace, problem) = match saved {
            Ok(None) => ("off", None, None),
            Ok(Some(it)) => (it.mode(), it.workspace.clone(), it.is_over().then(|| ENDED.into())),
            Err(why) => ("unknown", None, Some(why)),
        };
        Self { bot, access, workspace, problem }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Selected,
    Whole,
    Off,
}

static CREDENTIAL_CHANGES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static CANCELLED: Notify = Notify::const_new();

/// Away from the window, as the system may ask the user something first.
async fn away<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|_| STORE.into())
}

/// Does this unless the user gives up on it.
async fn unless_cancelled<T>(work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::select! {
        done = work => done,
        () = CANCELLED.notified() => Err("Cancelled.".into()),
    }
}

fn rest() -> String {
    stand_in::address("notion/v1", "https://api.notion.com/v1")
}

async fn with_token(rest: &str, token: Option<String>) -> Result<(Credential, Option<String>), String> {
    let token = token.unwrap_or_default().trim().to_string();
    if token.is_empty() || token.len() > 1024 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(NOT_A_TOKEN.into());
    }
    let workspace = token::check(rest, &token).await?;
    Ok((Credential::Selected(token), workspace))
}

pub async fn connections(bots: Vec<String>) -> Result<Vec<Access>, String> {
    let look = |bot: String| {
        let saved = vault(&bot).and_then(|store| load(&store));
        Access::new(bot, saved)
    };
    away(move || bots.into_iter().map(look).collect()).await
}

/// `check` says whether the user may still change this bot.
pub async fn connect(
    bot: String, mode: Mode, token: Option<String>, check: impl Fn(&str) -> Result<(), String>,
) -> Result<Access, String> {
    check(&bot)?;
    let new = match mode {
        Mode::Off => None,
        Mode::Selected => Some(unless_cancelled(with_token(&rest(), token)).await?),
        Mode::Whole => {
            let sign_in = async { oauth::sign_in().await.map(|(session, name)| (Credential::Whole(session), name)) };
            Some(unless_cancelled(sign_in).await?)
        }
    };
    let _guard = CREDENTIAL_CHANGES.lock().await;
    // It may have been deleted while the user was in the browser.
    check(&bot)?;
    away(move || {
        let store = vault(&bot)?;
        let saved = match new {
            Some((credential, workspace)) => Some(replace(&store, credential, workspace)?),
            None => store.delete().map(|()| None)?,
        };
        Ok(Access::new(bot, Ok(saved)))
    })
    .await?
}

/// The user gave up on the browser.
pub fn cancel() {
    CANCELLED.notify_waiters();
}

#[cfg(not(test))]
pub async fn forget(bot: &str) -> Result<(), String> {
    let _guard = CREDENTIAL_CHANGES.lock().await;
    let store = vault(bot)?;
    Ok(away(move || store.delete()).await??)
}

#[cfg(feature = "direct")]
#[derive(Clone)]
pub struct Place {
    pub mcp: String,
    pub rest: String,
    pub issuer: String,
    #[cfg(test)]
    pub store: Option<std::sync::Arc<dyn Vault>>,
}

#[cfg(feature = "direct")]
impl Place {
    pub fn real() -> Self {
        Self {
            mcp: stand_in::address("notion/mcp", "https://mcp.notion.com/mcp"),
            rest: rest(),
            issuer: oauth::issuer(),
            #[cfg(test)]
            store: None,
        }
    }

    #[cfg(test)]
    pub fn fixture() -> Self {
        Self { mcp: String::new(), rest: String::new(), issuer: String::new(), store: None }
    }

    fn store(&self, bot: &str) -> Result<std::sync::Arc<dyn Vault>, String> {
        #[cfg(test)]
        {
            _ = bot;
            self.store.clone().ok_or_else(|| OFF.into())
        }
        #[cfg(not(test))]
        Ok(std::sync::Arc::new(vault(bot)?))
    }
}

#[cfg(feature = "direct")]
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Proposal {
    pub id: String,
    pub bot: String,
    preview: String,
    pub check_first: bool,
    /// The user has to choose one of these first. Until then `action` changes nothing.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<api::Match>,
    #[serde(skip)]
    pub provider: &'static str,
    #[serde(skip)]
    unconfirmed: Option<String>,
    #[serde(skip)]
    connection: String,
    #[serde(skip)]
    ask: String,
    #[serde(skip)]
    action: api::Action,
}

#[cfg(feature = "direct")]
impl Proposal {
    pub fn is_write(&self) -> bool {
        self.action.is_write()
    }

    pub async fn prepare(
        place: &Place, bot: &str, ask: &str, reader: &Reader, current: impl Fn() -> bool,
    ) -> Result<Self, String> {
        let store = place.store(bot)?;
        let connection = tokio::task::spawn_blocking(move || load(&*store)).await.map_err(|_| STORE)??.ok_or(OFF)?;
        if connection.is_over() {
            return Err(api::Trouble::SignedOut.words(false).into());
        }
        let whole = connection.mode() == "whole";
        let action = reader::plan(reader, ask, whole).await?;
        let proposal = Self {
            id: Uuid::new_v4().to_string(),
            bot: bot.into(),
            provider: reader.provider(),
            connection: connection.id,
            check_first: action.is_write() && connection.unconfirmed.is_some(),
            unconfirmed: connection.unconfirmed,
            ask: ask.into(),
            preview: if action.is_write() { action.preview() } else { String::new() },
            pages: vec![],
            action,
        };
        proposal.find_page(place, current).await
    }

    /// Looks up the page of an `AddByTitle`, so that the user gets to approve one exact change.
    async fn find_page(mut self, place: &Place, current: impl Fn() -> bool) -> Result<Self, String> {
        let api::Action::AddByTitle { title, text } = &self.action else { return Ok(self) };
        let found = match self.ask(place, current).await? {
            Ok(api::Answer::Gave(answer)) => api::matches(&answer, title),
            Ok(api::Answer::Refused(_)) => return Err("Notion refused to look for that page. Nothing changed.".into()),
            Err(trouble) => return Err(trouble.words(false).into()),
        };
        let mut pages = found.ok_or("I couldn't read Notion's search results, so nothing was changed.")?;
        match pages.len() {
            0 => {
                let found = format!("I found no page called “{title}”.");
                let new = api::Action::CreatePage { title: title.clone(), text: text.to_string(), under: None };
                self.write(new, &found);
            }
            1 => self.add_to(pages.remove(0)),
            _ => {
                self.preview = self.action.preview();
                self.pages = pages;
            }
        }
        Ok(self)
    }

    /// The user chose one of `pages`, and still has to approve the change.
    pub fn choose(&mut self, page: &str) {
        let Ok(page) = api::Page::try_from(page.to_owned()) else { return };
        let Some(at) = self.pages.iter().position(|it| it.page == page) else { return };
        let page = self.pages.swap_remove(at);
        self.id = Uuid::new_v4().to_string();
        self.add_to(page);
    }

    fn add_to(&mut self, found: api::Match) {
        let api::Action::AddByTitle { title, text } = &self.action else { return };
        let place = if found.place.is_empty() { String::new() } else { format!(" ({})", found.place) };
        let about = format!("Found “{title}”{place}.");
        let add = api::Action::AddToPage { page: found.page, text: text.clone() };
        self.write(add, &about);
    }

    fn write(&mut self, action: api::Action, about: &str) {
        self.preview = format!("{about}\n{}", action.preview());
        self.check_first = self.unconfirmed.is_some();
        self.pages.clear();
        self.action = action;
    }

    /// Has Notion do it, unless something changed since the user saw it.
    async fn ask(&self, place: &Place, current: impl Fn() -> bool) -> Result<Result<api::Answer, api::Trouble>, String> {
        let _guard = CREDENTIAL_CHANGES.lock().await;
        if !current() {
            return Err(CHANGED.into());
        }
        let store = place.store(&self.bot)?;
        let mut connection = load(&*store)?.filter(|c| c.id == self.connection).ok_or(CHANGED)?;
        if matches!(&connection.credential, Credential::Whole(session) if session.expired())
            && !connection.renew(place, &*store).await?
        {
            return connection.end(&*store);
        }
        if !current() {
            return Err(CHANGED.into());
        }
        if self.is_write() && (self.check_first || self.unconfirmed != connection.unconfirmed) {
            return Err("Check Notion for the previous change before asking again.".into());
        }
        // A token can end before its time, or this computer's clock is off. Then a new one still helps.
        for is_first in [true, false] {
            let token = match &connection.credential {
                Credential::Selected(token) => token.clone(),
                Credential::Whole(session) => session.access_token.clone(),
            };
            if self.is_write() {
                connection.unconfirmed = Some(self.id.clone());
                connection.save(&*store)?;
            }
            let result = api::call(place, connection.mode() == "whole", &token, &self.action).await;
            if !matches!(result, Err(api::Trouble::SignedOut)) {
                return Ok(result);
            }
            if self.is_write() {
                // It did nothing, so there's nothing to check.
                connection.unconfirmed = self.unconfirmed.clone();
                connection.save(&*store)?;
            }
            if !is_first || !connection.renew(place, &*store).await? {
                break;
            }
        }
        connection.end(&*store)
    }

    pub async fn execute(self, place: &Place, reader: &Reader, current: impl Fn() -> bool) -> Result<String, String> {
        let result = self.ask(place, || self.provider == reader.provider() && current()).await?;
        let answer = match result {
            Ok(reply @ api::Answer::Gave(_)) => Ok(reader::answer(reader, &self.ask, &self.action, reply).await?),
            Ok(refusal) => reader::answer(reader, &self.ask, &self.action, refusal).await,
            Err(api::Trouble::NoAnswer) => return Err(api::Trouble::NoAnswer.words(self.is_write()).into()),
            Err(error) => Err(error.words(self.is_write()).into()),
        };
        if self.is_write() && current() {
            let _guard = CREDENTIAL_CHANGES.lock().await;
            let store = place.store(&self.bot)?;
            if let Some(mut connection) = load(&*store)?
                // Also when the user connected again meanwhile, which carries this over.
                && connection.unconfirmed.as_ref() == Some(&self.id)
            {
                connection.unconfirmed = None;
                connection.save(&*store).map_err(|_| "Check Notion before asking again. I couldn't save the result.")?;
            }
        }
        answer
    }
}

#[cfg(all(test, feature = "direct"))]
mod tests;
