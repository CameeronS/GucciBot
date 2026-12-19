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
    direct::{Agent, Gate, Reply, Request, threads::Waiting},
    permissions::{self, Allowance, Computer, DENIED, NEVER_ALLOWED, Screened},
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
    computer: Computer,
    allowed: bool,
    denied: bool,
    /// The bot's rules that are on, which the check reads.
    rules: Vec<Rule>,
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
        let on = known.rules.iter().filter(|rule| rule.is_on);
        Some(Facts {
            computer: self.computer,
            allowed: on.clone().filter_map(|rule| rule.allows.as_ref()).any(covers),
            denied: known.denied.iter().any(covers),
            rules: on.filter(|rule| !rule.is_allowance()).cloned().collect(),
            latest: known.latest.clone(),
        })
    }
}

/// The app's gate, over the copy it shares with the app.
pub struct Screen(pub Arc<Mutex<Policy>>);

impl Gate for Screen {
    fn screen<'a>(
        &'a self, folder: &'a Path, request: &'a Request, agent: Arc<dyn Agent>, task: Option<&'a str>,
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
            let Facts { computer, allowed, denied, ref rules, ref latest } = facts;
            let mut judgment = None;
            if permissions::needs_check(computer, denied, allowed) {
                let written = written(&request.input);
                let question =
                    permissions::question(&request.tool, request.about.as_deref(), &written, rules, task.or(latest.as_deref()));
                judgment = Some(match timeout(CHECK, agent.judge(question, permissions::schema())).await {
                    Err(_) => Err("it took too long.".into()),
                    Ok(Err(error)) => Err(error.to_string()),
                    Ok(Ok(answer)) => permissions::judgment(&answer, rules),
                });
            }
            if task.is_some() && self.0.lock().unwrap().facts(folder, request).as_ref() != Some(&facts) {
                return Screened::Ask(Some("The bot’s permissions or conversation changed during the check.".into()));
            }
            permissions::decide(computer, denied, allowed, judgment)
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
