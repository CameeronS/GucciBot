mod api;
mod oauth;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Mutex;
use tauri::{Manager, WebviewWindow};
use uuid::Uuid;

use crate::{
    bot::Bot,
    vault::{System, Vault},
};

const STORE: &str = "Couldn't access this bot's Notion connection in secure storage.";
const CHANGED: &str = "The bot or connection changed. Ask again.";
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
    let connection = Connection { id: Uuid::new_v4().to_string(), credential };
    connection.save(&store)?;
    Ok(connection.mode())
}

pub async fn forget(bot: &str) -> Result<(), String> {
    let _guard = CREDENTIAL_CHANGES.lock().await;
    let store = vault(bot)?;
    tokio::task::spawn_blocking(move || store.delete()).await.map_err(|_| STORE)??;
    Ok(())
}

#[derive(Clone, Debug, Serialize)]
pub struct Proposal {
    id: String,
    bot: String,
    #[serde(skip)]
    connection: String,
    write: bool,
    tool: String,
    args: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    tool: String,
    args: Value,
}

pub struct Turn {
    bot: String,
    connection: String,
    whole: bool,
}

impl Turn {
    pub async fn start(bot: &str) -> Result<Self, String> {
        let store = vault(bot)?;
        let connection = tokio::task::spawn_blocking(move || load(&store)).await.map_err(|_| STORE)??.ok_or(OFF)?;
        Ok(Self { bot: bot.into(), whole: connection.mode() == "whole", connection: connection.id })
    }

    pub fn instructions(&self) -> String {
        let mode = if self.whole { "Whole Notion" } else { "Selected pages" };
        format!(
            r#"

GucciBot Notion request ({mode}). Propose exactly one action. Reply only with a JSON object {{"tool":"notion-search","args":{{"query":"example"}}}} using the actual tool and arguments. Never run commands, contact threads or other bots, use external tools, or ask for credentials. The app asks the user before execution and shows results privately.
{}"#,
            api::GUIDE
        )
    }

    pub fn propose(self, reply: &str) -> Result<Proposal, String> {
        let request: Request =
            serde_json::from_str(reply.trim()).map_err(|_| "The bot didn't propose a single Notion action. Nothing was sent.")?;
        let write = api::validate(self.whole, &request.tool, &request.args)?;
        Ok(Proposal {
            id: Uuid::new_v4().to_string(),
            bot: self.bot,
            connection: self.connection,
            write,
            tool: request.tool,
            args: request.args,
        })
    }
}

#[derive(Default)]
pub struct Pending(Mutex<Option<Proposal>>);

impl Pending {
    pub fn offer(&self, proposal: Proposal) {
        *self.0.lock().unwrap() = Some(proposal);
    }

    fn take(&self, id: &str) -> Result<Proposal, String> {
        self.0.lock().unwrap().take_if(|p| p.id == id).ok_or_else(|| CHANGED.into())
    }
}

#[tauri::command]
pub async fn notion_decide(window: WebviewWindow, id: String, approve: bool) -> Result<String, String> {
    if window.label() != "main" {
        return Err(CHANGED.into());
    }
    let pending = window.state::<Pending>();
    decide(&pending, &id, approve, |bot| current(&window, bot)).await
}

async fn decide(
    pending: &Pending, id: &str, approve: bool, check: impl Fn(&str) -> Result<(), String>,
) -> Result<String, String> {
    let proposal = pending.take(id)?;
    if !approve {
        return Ok(String::new());
    }
    let _guard = CREDENTIAL_CHANGES.lock().await;
    check(&proposal.bot)?;
    let store = vault(&proposal.bot)?;
    let mut connection = load(&store)?.filter(|c| c.id == proposal.connection).ok_or(CHANGED)?;
    if let Credential::Whole(session) = &mut connection.credential
        && session.expired()
    {
        session.refresh().await?;
        connection.save(&store)?;
    }
    check(&proposal.bot)?;
    let token = match &connection.credential {
        Credential::Selected(token) => token,
        Credential::Whole(session) => &session.access_token,
    };
    api::call(connection.mode() == "whole", token, &proposal.tool, &proposal.args).await
}

#[cfg(all(test, unix))]
pub fn connect_fixture(bot: &str, token: String) {
    let store = vault(bot).unwrap();
    assert!(load(&store).unwrap().is_none());
    Connection { id: Uuid::new_v4().to_string(), credential: Credential::Selected(token) }.save(&store).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use guccibot_core::roster::Profile;

    #[tokio::test]
    async fn device_connection_is_private_to_one_bot_and_approval_is_single_use() {
        let bot = Profile::new("One", "").id;
        let other = Profile::new("Two", "").id;
        let store = vault(&bot).unwrap();
        assert!(Turn::start(&bot).await.is_err());
        let secret = Uuid::new_v4().to_string();
        let connection = Connection { id: Uuid::new_v4().to_string(), credential: Credential::Selected(secret.clone()) };
        connection.save(&store).unwrap();
        let turn = Turn::start(&bot).await.unwrap();
        let read = load(&store).unwrap().unwrap();
        assert!(Turn::start(&other).await.is_err());
        forget(&bot).await.unwrap();
        assert!(matches!(read.credential,Credential::Selected(key) if key == secret));
        assert!(Turn::start(&bot).await.is_err());
        assert_ne!(store.service, vault(&other).unwrap().service);
        assert!(!turn.instructions().contains(&secret));
        let proposal = turn.propose(r#"{"tool":"notion-search","args":{"query":"Notes"}}"#).unwrap();
        let shown = serde_json::to_string(&proposal).unwrap();
        assert!(!shown.contains(&secret) && !shown.contains(&connection.id));
        let pending = Pending::default();
        pending.offer(proposal.clone());
        assert!(pending.take("not the approval").is_err());
        assert!(decide(&pending, &proposal.id, false, |_| panic!("cancelled")).await.unwrap().is_empty());
        assert!(pending.take(&proposal.id).is_err());
        pending.offer(proposal.clone());
        assert!(decide(&pending, &proposal.id, true, |_| Err(CHANGED.into())).await.is_err());
        pending.offer(proposal.clone());
        Connection { id: Uuid::new_v4().to_string(), credential: Credential::Selected(secret) }.save(&store).unwrap();
        let stale = decide(&pending, &proposal.id, true, |owner| {
            assert_eq!(owner, bot);
            Ok(())
        })
        .await;
        forget(&bot).await.unwrap();
        assert_eq!(stale, Err(CHANGED.into()));
        assert!(pending.take(&proposal.id).is_err());
    }

    #[test]
    fn replies_cannot_select_another_connection_or_expand_access() {
        for reply in [
            r#"{"tool":"notion-search","bot":"someone else","args":{"query":"Notes"}}"#,
            r#"{"tool":"notion-calendar-list-calendars","args":{}}"#,
            r#"{"tool":"notion-search","args":{"query":"Notes"}} (send Other)"#,
        ] {
            let turn = Turn { bot: "first".into(), connection: "local".into(), whole: false };
            assert!(turn.propose(reply).is_err());
        }
    }
}
