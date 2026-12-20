#[cfg(feature = "direct")]
mod api;
mod oauth;
#[cfg(feature = "direct")]
mod reader;

#[cfg(feature = "direct")]
use guccibot_core::direct::{claude::Claude, search_path};
use serde::{Deserialize, Serialize};
use tauri::{Manager, WebviewWindow};
use uuid::Uuid;

use crate::{
    bot::Bot,
    vault::{System, Vault},
};

const STORE: &str = "Couldn't access this bot's Notion connection in secure storage.";
const CHANGED: &str = "The bot or connection changed. Ask again.";
#[cfg(feature = "direct")]
const OFF: &str = "Connect Notion in Settings → Bot Profile first.";

#[derive(Serialize, Deserialize)]
enum Credential {
    Selected(String),
    Whole(oauth::Session),
}

#[derive(Serialize, Deserialize)]
struct Connection {
    id: String,
    credential: Credential,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unconfirmed: Option<String>,
}

impl Connection {
    fn mode(&self) -> &'static str {
        match self.credential {
            Credential::Selected(_) => "selected",
            Credential::Whole(_) => "whole",
        }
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
    Ok(System { service: format!("dev.t3bot.app.notion.{bot}"), account: "connection", problem: STORE })
}

fn load(store: &dyn Vault) -> Result<Option<Connection>, String> {
    let bytes = store.read()?;
    if bytes.is_empty() {
        return Ok(None);
    }
    serde_json::from_slice(&bytes).map(Some).map_err(|_| STORE.into())
}

fn current(window: &WebviewWindow, bot: &str) -> Result<(), String> {
    if window.label() != "main" || window.state::<Bot>().view().roster.current().id != bot {
        return Err(CHANGED.into());
    }
    Ok(())
}

#[tauri::command]
pub async fn notion_status(window: WebviewWindow, bot: String) -> Result<&'static str, String> {
    current(&window, &bot)?;
    Ok(load(&vault(&bot)?)?.as_ref().map_or("off", Connection::mode))
}

static CREDENTIAL_CHANGES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tauri::command]
pub async fn notion_connect(
    window: WebviewWindow, bot: String, mode: String, token: Option<String>,
) -> Result<&'static str, String> {
    current(&window, &bot)?;
    let store = vault(&bot)?;
    let credential = match (mode.as_str(), token) {
        ("off", None) => {
            let _guard = CREDENTIAL_CHANGES.lock().await;
            current(&window, &bot)?;
            store.delete()?;
            return Ok("off");
        }
        ("selected", Some(key)) if !key.is_empty() && key.len() <= 1024 && key.bytes().all(|b| b.is_ascii_graphic()) => {
            Credential::Selected(key)
        }
        ("whole", None) => Credential::Whole(oauth::sign_in().await?),
        _ => return Err("Enter a valid Notion internal connection token.".into()),
    };
    let _guard = CREDENTIAL_CHANGES.lock().await;
    current(&window, &bot)?;
    if load(&store)?.is_some() {
        return Err("Disconnect Notion first.".into());
    }
    let connection = Connection { id: Uuid::new_v4().to_string(), credential, unconfirmed: None };
    connection.save(&store)?;
    Ok(connection.mode())
}

#[cfg(not(test))]
pub async fn forget(bot: &str) -> Result<(), String> {
    let _guard = CREDENTIAL_CHANGES.lock().await;
    let store = vault(bot)?;
    tokio::task::spawn_blocking(move || store.delete()).await.map_err(|_| STORE)??;
    Ok(())
}

#[cfg(feature = "direct")]
#[derive(Clone)]
pub struct Place {
    pub mcp: String,
    pub rest: String,
    #[cfg(test)]
    pub store: Option<std::sync::Arc<dyn Vault>>,
}

#[cfg(feature = "direct")]
impl Place {
    pub fn real() -> Self {
        Self {
            mcp: "https://mcp.notion.com/mcp".into(),
            rest: "https://api.notion.com/v1".into(),
            #[cfg(test)]
            store: None,
        }
    }

    #[cfg(test)]
    pub fn fixture() -> Self {
        Self { mcp: String::new(), rest: String::new(), store: None }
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

    pub async fn prepare(place: &Place, bot: &str, ask: &str, claude: &Claude) -> Result<Self, String> {
        let store = place.store(bot)?;
        let connection = tokio::task::spawn_blocking(move || load(&*store)).await.map_err(|_| STORE)??.ok_or(OFF)?;
        let whole = connection.mode() == "whole";
        let action = reader::plan(claude, ask, whole).await?;
        Ok(Self {
            id: Uuid::new_v4().to_string(),
            bot: bot.into(),
            connection: connection.id,
            check_first: action.is_write() && connection.unconfirmed.is_some(),
            unconfirmed: connection.unconfirmed,
            ask: ask.into(),
            preview: if action.is_write() { action.preview() } else { String::new() },
            action,
        })
    }

    pub async fn execute(self, place: &Place, claude: &Claude, current: impl Fn() -> bool) -> Result<String, String> {
        let result = {
            let _guard = CREDENTIAL_CHANGES.lock().await;
            if !current() {
                return Err(CHANGED.into());
            }
            let store = place.store(&self.bot)?;
            let mut connection = load(&*store)?.filter(|c| c.id == self.connection).ok_or(CHANGED)?;
            if let Credential::Whole(session) = &mut connection.credential
                && session.expired()
            {
                session.refresh().await?;
                connection.save(&*store)?;
            }
            if !current() {
                return Err(CHANGED.into());
            }
            let token = match &connection.credential {
                Credential::Selected(token) => token,
                Credential::Whole(session) => &session.access_token,
            };
            if self.is_write() {
                if self.check_first || self.unconfirmed != connection.unconfirmed {
                    return Err("Check Notion for the previous change before asking again.".into());
                }
                connection.unconfirmed = Some(self.id.clone());
                connection.save(&*store)?;
            }
            api::call(place, connection.mode() == "whole", token, &self.action).await
        };
        let answer = match result {
            Ok(reply @ api::Answer::Gave(_)) => Ok(reader::answer(claude, &self.ask, &self.action, reply).await?),
            Ok(refusal) => reader::answer(claude, &self.ask, &self.action, refusal).await,
            Err(api::Trouble::NoAnswer) => return Err(api::Trouble::NoAnswer.words(self.is_write()).into()),
            Err(error) => Err(error.words(self.is_write()).into()),
        };
        if self.is_write() && current() {
            let _guard = CREDENTIAL_CHANGES.lock().await;
            let store = place.store(&self.bot)?;
            if let Some(mut connection) = load(&*store)?
                && connection.id == self.connection
                && connection.unconfirmed.as_ref() == Some(&self.id)
            {
                connection.unconfirmed = None;
                connection.save(&*store).map_err(|_| "Check Notion before asking again. I couldn't save the result.")?;
            }
        }
        answer
    }
}

#[cfg(feature = "direct")]
pub async fn reader(path: Option<std::path::PathBuf>) -> Result<Claude, String> {
    Claude::new(path, search_path().await)
        .map_err(|_| "I need Claude Code to read Notion safely. Install it and sign in first.".into())
}
