use super::{Bots, State, Work, seats::Here};
use crate::{
    notion::{Proposal, Reader},
    view::{Attention, Phase},
};
use guccibot_core::{
    brain::Kind,
    brain_model::BrainModel,
    direct::{antigravity, claude, codex, search_path},
};

const RETRY: &str = "Say “retry Notion” or type /notion retry.";
const CHANGED: &str = "The bot or provider changed. Ask again.";

pub(super) enum Request {
    Pending(Retry),
    Dropped(Retry),
}

#[derive(Clone)]
pub(super) enum Retry {
    Voice(String),
    Order(String),
}

pub(super) fn wants_change(text: &str) -> bool {
    let mut words = text.split(|c: char| !c.is_alphanumeric());
    words.clone().any(|w| w.eq_ignore_ascii_case("notion"))
        && words
            .any(|w| matches!(w.to_ascii_lowercase().as_str(), "create" | "write" | "add" | "make" | "put" | "save" | "update"))
}

impl State {
    fn notion_model(&self, bot: &str) -> Option<&BrainModel> {
        let (id, _) = self.models_for(bot);
        self.models.iter().find(|model| model.id() == id)
    }
}

impl Bots {
    fn keep_notion_for_retry(&self, bot: &str) -> bool {
        let state = &mut *self.state.borrow_mut();
        let Some(request) = state.chats.get_mut(bot).and_then(|chat| chat.notion_request.as_mut()) else { return false };
        let Request::Pending(ask) = request else { return false };
        *request = Request::Dropped(ask.clone());
        true
    }

    pub(super) fn dropped_notion(&self, bot: &str) {
        if self.keep_notion_for_retry(bot) {
            let notice = format!("Notion request stopped before it was sent. {RETRY}");
            self.change().add_line(bot, Kind::Found, &notice, vec![]);
        }
    }

    fn notion_ask_with_context(&self, bot: &str, ask: &str) -> String {
        const MAX_LINES: usize = 4;
        const MAX_CHARS: usize = 12_000;
        let state = self.now();
        let trimmed_ask = ask.trim();
        let mut selected: Vec<(&'static str, &str)> = Vec::new();
        let mut total_chars = 0usize;
        for line in state.lines(bot).iter().rev() {
            if selected.len() >= MAX_LINES {
                break;
            }
            let text = line.text.trim();
            if text.is_empty() {
                continue;
            }
            let role = match line.kind {
                Kind::User => {
                    if text.strip_prefix("/notion ").is_some_and(|rest| rest.trim() == trimmed_ask) || text == trimmed_ask {
                        continue;
                    }
                    "User"
                }
                Kind::Reply => "Assistant",
                _ => continue,
            };
            if total_chars + text.len() > MAX_CHARS && !selected.is_empty() {
                break;
            }
            total_chars += text.len();
            selected.push((role, text));
        }
        if selected.is_empty() {
            return ask.to_owned();
        }
        selected.reverse();
        let mut out = String::from("Recent chat context:\n");
        for (role, text) in selected {
            out.push('[');
            out.push_str(role);
            out.push_str("]:\n");
            let excerpt: String = text.chars().take(MAX_CHARS).collect();
            out.push_str(&excerpt);
            out.push_str("\n\n");
        }
        out.push_str("Current Notion request:\n");
        out.push_str(ask);
        out
    }
}

impl Here {
    /// What this bot thinks with, while its chat is open on any device.
    fn notion_model(&self, bot: &str) -> Option<BrainModel> {
        let is_open = self.seats_at(bot).iter().any(|here| here.phase().is_open());
        self.now().notion_model(bot).cloned().filter(|_| is_open)
    }

    async fn notion_reader(&self, bot: &str) -> Result<Reader, String> {
        let model = self.notion_model(bot).ok_or(CHANGED)?;
        let path = search_path().await;
        match model.provider.as_str() {
            claude::PROVIDER => claude::Claude::new(self.setup.claude.clone(), path).map(Reader::Claude),
            codex::PROVIDER => {
                codex::Codex::new(self.setup.codex.clone(), path).map(|agent| Reader::Planner { agent: Box::new(agent), model })
            }
            antigravity::PROVIDER => antigravity::Antigravity::new(self.setup.antigravity.clone(), path)
                .map(|agent| Reader::Planner { agent: Box::new(agent), model }),
            _ => return Err("Notion needs a Codex, Claude Code or Antigravity model.".into()),
        }
        .map_err(|error| error.to_string())
    }

    fn notion_current(&self, bot: &str, provider: &str) -> bool {
        self.notion_model(bot).is_some_and(|model| model.provider == provider)
    }

    pub(super) async fn ask_notion(&self, bot: &str, ask: &str, aloud: bool) {
        if self.now().writing_notion.contains(bot) {
            self.notion_answer(bot, "Wait for the current Notion change to finish before asking again.", aloud);
            return;
        }
        if self.now().chats.get(bot).is_some_and(|chat| chat.notion.is_some()) {
            self.notion_answer(bot, "Approve or cancel the pending Notion change before asking again.", aloud);
            return;
        }
        self.change().chat(bot).notion_request = Some(Request::Pending(Retry::Order(ask.to_owned())));
        self.works(bot, Work::Thinking);
        let planner_ask = self.notion_ask_with_context(bot, ask);
        let run = async {
            let reader = self.notion_reader(bot).await?;
            let current = || self.notion_current(bot, reader.provider());
            let proposal = Proposal::prepare(&self.setup.notion, bot, &planner_ask, &reader, current).await?;
            if !self.notion_current(bot, proposal.provider) {
                return Err(CHANGED.into());
            }
            self.change().chat(bot).notion_request = None;
            let is_choice = !proposal.pages.is_empty();
            if is_choice || proposal.is_write() {
                self.change().chat(bot).notion = Some(proposal);
                self.notice(bot, Attention::Question);
                let next = if is_choice {
                    "Several pages have that title. Choose one in chat."
                } else {
                    "Review the Notion change in chat."
                };
                return Ok(next.to_owned());
            }
            proposal.execute(&self.setup.notion, &reader, current).await
        };
        let answer = match run.await {
            Err(why) if self.keep_notion_for_retry(bot) => format!("{why} {RETRY}"),
            Ok(answer) | Err(answer) => answer,
        };
        self.notion_answer(bot, &answer, aloud);
    }

    pub(super) fn choose_notion_page(&self, id: &str, page: &str) {
        let bot = self.current();
        if let Some(proposal) = self.change().chat(&bot).notion.as_mut().filter(|p| p.id == id) {
            proposal.choose(page);
        }
    }

    pub(super) fn decide_notion(&self, id: &str, approve: bool) {
        let bot = self.current();
        let pending = self.change().chat(&bot).notion.take_if(|p| p.id == id && (!approve || p.pages.is_empty()));
        let Some(mut proposal) = pending else { return };
        if !approve {
            self.notion_answer(&bot, "Cancelled. I didn't send this change to Notion.", false);
            return;
        }
        if proposal.check_first {
            proposal.check_first = false;
            proposal.id = uuid::Uuid::new_v4().to_string();
            self.change().chat(&bot).notion = Some(proposal);
            return;
        }
        self.change().writing_notion.insert(bot.clone());
        let this = self.clone();
        self.spawn(async move {
            let run = async {
                if !this.notion_current(&bot, proposal.provider) {
                    return Err(CHANGED.into());
                }
                let reader = this.notion_reader(&bot).await?;
                proposal.execute(&this.setup.notion, &reader, || this.notion_current(&bot, reader.provider())).await
            };
            let answer = run.await.unwrap_or_else(|why| why);
            this.change().writing_notion.remove(&bot);
            let aloud = this.phase() == Phase::Listening && !this.own().is_hearing_speech();
            this.notion_answer(&bot, &answer, aloud);
        });
    }

    pub(super) fn notion_answer(&self, bot: &str, words: &str, aloud: bool) {
        self.change().add_line(bot, Kind::Found, words, vec![]);
        if aloud && self.own().talks_with(bot) {
            self.say_private(words);
        }
    }
}
