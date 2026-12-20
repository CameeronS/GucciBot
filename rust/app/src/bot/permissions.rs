//! What a bot may do without asking, when Claude Code or Codex runs it. See `t3bot_core::permissions`.
//!
//! The gate runs away from the app's own thread, so it works from a copy of what it needs, which `Bots::save` keeps
//! up to date. What the user said to a bot and denied it since goes into the copy as it happens. A thread is a bot's
//! by its folder, which it has from its first turn on.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::future::{BoxFuture, FutureExt};
use jiff::Timestamp;
use t3bot_core::{
    direct::{Agent, Errand, Gate, Reply, Request, threads::Waiting},
    permissions::{self, Allowance, Choices, Computer, DENIED, NEVER_ALLOWED, Rules, Screened},
    rules::{self, Rule},
};
use tokio::time::timeout;

use super::{Bots, direct::written};
use crate::view::Answer;

/// How long the check may take before the user is asked instead.
const CHECK: Duration = Duration::from_secs(20);

#[derive(Default)]
pub struct Policy {
    computer: Computer,
    /// Each bot by its folder.
    folders: HashMap<PathBuf, String>,
    bots: HashMap<String, Known>,
}

#[derive(Default)]
struct Known {
    rules: Vec<Rule>,
    /// The user's last message to the bot.
    latest: Option<String>,
    /// What the user denied it since.
    denied: Vec<Allowance>,
}

/// What the gate goes by for one request.
#[derive(PartialEq)]
struct Facts {
    choices: Choices,
    /// The bot's rules that are on, by kind, which the check reads.
    rules: Rules,
    latest: Option<String>,
}

impl Policy {
    /// The user wrote or said this to the bot, so what they denied it before may be what they want now.
    pub fn heard(&mut self, bot: &str, text: String) {
        let known = self.bots.entry(bot.into()).or_default();
        (known.latest, known.denied) = (Some(text), vec![]);
    }

    fn known(&mut self, folder: &Path) -> Option<&mut Known> {
        self.bots.get_mut(self.folders.get(folder)?)
    }

    fn facts(&self, folder: &Path, request: &Request) -> Option<Facts> {
        let known = self.bots.get(self.folders.get(folder)?)?;
        let covers = |allowance: &Allowance| permissions::matches(allowance, &request.tool, &request.input);
        let rules = Rules::of(&known.rules);
        let choices = Choices {
            computer: self.computer,
            denied: known.denied.iter().any(covers),
            allowed: known.rules.iter().filter(|rule| rule.is_on).filter_map(|rule| rule.allows.as_ref()).any(covers),
            has_allow_rules: !rules.allow.is_empty(),
        };
        Some(Facts { choices, rules, latest: known.latest.clone() })
    }
}

/// The app's gate, over the copy it shares with the app.
pub struct Screen(pub Arc<Mutex<Policy>>);

impl Gate for Screen {
    fn screen<'a>(
        &'a self, folder: &'a Path, request: &'a Request, agent: Arc<dyn Agent>, errand: Option<Errand<'a>>,
    ) -> BoxFuture<'a, Screened> {
        async move {
            let facts = {
                let policy = self.0.lock().unwrap();
                match policy.facts(folder, request) {
                    Some(facts) => facts,
                    // No bot's, which shouldn't happen. The user still decides, unless they decided for everything.
                    None if policy.computer == Computer::NeverAllow => return Screened::Deny(NEVER_ALLOWED.into()),
                    None => return Screened::Ask(None),
                }
            };
            let Facts { mut choices, ref rules, ref latest } = facts;
            if errand.is_some_and(|errand| errand.is_granted) && choices.computer == Computer::AskEveryTime {
                choices.computer = Computer::AlwaysAllow;
            }
            let mut judgment = None;
            if choices.needs_check() {
                let written = written(&request.input);
                let instruction = errand.map(|errand| errand.instruction);
                let question = permissions::question(
                    &request.tool,
                    request.about.as_deref(),
                    &written,
                    rules,
                    instruction.or(latest.as_deref()),
                );
                judgment = Some(match timeout(CHECK, agent.judge(question, permissions::schema())).await {
                    Err(_) => Err("it took too long.".into()),
                    Ok(Err(error)) => Err(error.to_string()),
                    Ok(Ok(answer)) => permissions::judgment(&answer, rules),
                });
            }
            if errand.is_some() && self.0.lock().unwrap().facts(folder, request).as_ref() != Some(&facts) {
                return Screened::Ask(Some("The bot’s permissions or conversation changed during the check.".into()));
            }
            permissions::decide(choices, judgment)
        }
        .boxed()
    }
}

impl Bots {
    /// Has the gate go by the app as it is now.
    pub(super) fn refresh_policy(&self) {
        let state = self.now();
        let mut policy = state.policy.lock().unwrap();
        let bots = state.view.roster.bots();
        policy.computer = state.view.agents.computer;
        policy.folders = bots.iter().map(|bot| (self.setup.folder(&bot.id), bot.id.clone())).collect();
        policy.bots.retain(|id, _| bots.iter().any(|bot| bot.id == *id));
        for bot in bots {
            policy.bots.entry(bot.id.clone()).or_default().rules.clone_from(&bot.rules);
        }
    }

    /// Only ever from the user's click. A spoken yes couldn't tell which command it's for.
    pub(super) fn decide(&self, thread: &str, request: &str, answer: Answer) {
        let Some(direct) = self.now().direct.clone() else { return };
        let asked = direct.waiting().into_iter().find(|waiting| waiting.thread == thread && waiting.request.id == request);
        let asked =
            asked.map(|Waiting { folder, request, .. }| (folder, permissions::allowance_for(&request.tool, &request.input)));
        let reply = match (answer, asked) {
            (Answer::Always, Some((folder, allowance))) => {
                let bot = self.now().policy.lock().unwrap().folders.get(&folder).cloned();
                if let Some(bot) = bot {
                    let now = Timestamp::now().as_millisecond();
                    self.edit(&bot, |bot| _ = rules::always_allow(&mut bot.rules, allowance, now));
                }
                Reply::Allow
            }
            (Answer::Deny, Some((folder, allowance))) => {
                if let Some(known) = self.now().policy.lock().unwrap().known(&folder) {
                    known.denied.push(allowance);
                }
                Reply::Deny(DENIED.into())
            }
            (Answer::Deny, None) => Reply::Deny(DENIED.into()),
            (Answer::Once | Answer::Always, _) => Reply::Allow,
        };
        if let Err(error) = direct.respond(thread, request, reply) {
            self.change().view.problem = Some(error.to_string());
        }
    }
}
