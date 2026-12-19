//! Running the bots' own conversations outside T3 Code. See `t3bot_core::direct`.
//!
//! Each bot has a conversation with each runner, and only the one in use is in the roster. The settings keep T3 Code's
//! where they always were, so an older T3Bot finds them. The threads bots work with are the same ones.

use std::{collections::BTreeMap, mem, rc::Rc, sync::Arc};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use t3bot_core::{
    Error, Result,
    brain_model::BrainModel,
    client::T3Client,
    direct::{
        Agent, Reply, Request,
        claude::Claude,
        codex::Codex,
        search_path,
        threads::{Direct, Waiting},
    },
    handoff::Marker,
    roster::{Profile, Roster},
};

use super::{Bots, Change, State};
use crate::view::{Approval, Phase, Runner};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Saved {
    /// This was `isOn` when Claude Code was the only other one.
    #[serde(alias = "isOn", deserialize_with = "runner")]
    runner: Runner,
    #[serde(alias = "parked")]
    claude: Conversations,
    codex: Conversations,
    handoffs: Handoffs,
}

fn runner<'de, D: Deserializer<'de>>(saved: D) -> std::result::Result<Runner, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        IsOn(bool),
        Runner(Runner),
    }
    Ok(match Either::deserialize(saved)? {
        Either::IsOn(true) => Runner::Claude,
        Either::IsOn(false) => Runner::T3Code,
        Either::Runner(runner) => runner,
    })
}

/// The bots' conversations with one runner, by bot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Conversations {
    bots: BTreeMap<String, Conversation>,
}

type Handoffs = BTreeMap<Runner, BTreeMap<String, Marker>>;

/// The conversations with the runners that aren't in use.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parked {
    conversations: BTreeMap<Runner, Conversations>,
    handoffs: Handoffs,
}

/// Everything in a `Profile` that is about its thread.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Conversation {
    thread: Option<String>,
    taught: Option<String>,
    model: Option<String>,
    home: Option<String>,
    placed: Option<String>,
    shown: Option<String>,
}

impl Parked {
    pub(super) fn source(&self, runner: Runner, bot: &str) -> Option<Marker> {
        self.handoffs.get(&runner)?.get(bot).cloned()
    }

    pub(super) fn forget_source(&mut self, runner: Runner, bot: &str) {
        if let Some(targets) = self.handoffs.get_mut(&runner) {
            targets.remove(bot);
        }
    }

    fn switch(&mut self, old: Runner, new: Runner, roster: &mut Roster) {
        if old != Runner::T3Code && new != Runner::T3Code {
            let targets = self.handoffs.entry(new).or_default();
            targets.retain(|id, _| roster.get(id).is_some());
            for bot in roster.bots() {
                if let Some(source) = &bot.thread {
                    let marker = targets.entry(bot.id.clone()).or_insert_with(|| Marker { source: source.clone(), through: 0 });
                    if marker.source != *source {
                        *marker = Marker { source: source.clone(), through: 0 };
                    }
                } else {
                    targets.remove(&bot.id);
                }
            }
        } else if old == Runner::T3Code {
            self.handoffs.remove(&new);
        }
        self.exchange(old, new, roster);
    }

    /// Takes the conversations with `old` out of the roster, and puts the ones with `new` in.
    fn exchange(&mut self, old: Runner, new: Runner, roster: &mut Roster) {
        let mut arriving = self.conversations.remove(&new).unwrap_or_default().bots;
        let ids: Vec<_> = roster.bots().iter().map(|bot| bot.id.clone()).collect();
        self.conversations.values_mut().for_each(|parked| parked.bots.retain(|id, _| ids.contains(id)));
        let leaving = self.conversations.entry(old).or_default();
        for id in ids {
            let Some(Profile { thread, taught, model, home, placed, shown, .. }) = roster.get_mut(&id) else { continue };
            let mut other = arriving.remove(&id).unwrap_or_default();
            mem::swap(&mut other.thread, thread);
            mem::swap(&mut other.taught, taught);
            mem::swap(&mut other.model, model);
            mem::swap(&mut other.home, home);
            mem::swap(&mut other.placed, placed);
            mem::swap(&mut other.shown, shown);
            leaving.bots.insert(id, other);
        }
    }
}

impl State {
    pub(super) fn restore(&mut self, saved: Saved) {
        let Saved { runner, claude, codex, handoffs } = saved;
        self.parked = Parked { conversations: BTreeMap::from([(Runner::Claude, claude), (Runner::Codex, codex)]), handoffs };
        self.view.agents.runner = runner;
        if runner != Runner::T3Code {
            self.parked.exchange(Runner::T3Code, runner, &mut self.view.roster);
        }
    }

    fn record_deliveries(&mut self, direct: &Direct) -> bool {
        let Some(targets) = self.parked.handoffs.get_mut(&self.view.agents.runner) else { return false };
        let mut changed = false;
        for (id, marker) in targets {
            if let Some(thread) = self.view.roster.get(id).and_then(|bot| bot.thread.as_deref())
                && let Some(delivered) = direct.delivered(thread)
                && marker.source == delivered.source
                && marker.through < delivered.through
            {
                *marker = delivered;
                changed = true;
            }
        }
        changed
    }

    /// What to save: T3 Code's side of the bots, and everything about the others.
    pub(super) fn saved(&self) -> (Roster, Saved) {
        let (mut roster, mut parked, runner) = (self.view.roster.clone(), self.parked.clone(), self.view.agents.runner);
        if runner != Runner::T3Code {
            parked.exchange(runner, Runner::T3Code, &mut roster);
        }
        let mut of = |runner| parked.conversations.remove(&runner).unwrap_or_default();
        (roster, Saved { runner, claude: of(Runner::Claude), codex: of(Runner::Codex), handoffs: parked.handoffs })
    }
}

impl Bots {
    /// Takes every bot to its conversation with this runner and starts over there.
    pub(super) fn run_with(self: &Rc<Self>, runner: Runner) {
        {
            let state = self.now();
            if state.view.agents.runner == runner || matches!(state.view.phase, Phase::Loading(_)) || state.view.is_connecting {
                return;
            }
            if state.is_direct()
                && runner != Runner::T3Code
                && (matches!(state.view.phase, Phase::Thinking | Phase::Speaking)
                    || state.deletion.is_some()
                    || state.direct.as_ref().is_some_and(|direct| direct.busy()))
            {
                drop(state);
                self.change().view.agents.switch_blocked = true;
                return;
            }
        }
        self.set_deletion(None);
        self.interrupt();
        self.leave_call();
        {
            let state = &mut *self.change();
            (state.view.is_hands_free, state.view.is_muted, state.view.is_connected) = (false, false, false);
            (state.view.contact, state.view.contacts, state.view.lines, state.view.glance) = (None, vec![], vec![], None);
            state.view.problem = None;
            state.view.attention.clear();
            state.drafts.values_mut().for_each(|(_, contact)| *contact = None);
            (state.client, state.brain, state.overview, state.watcher) = (None, None, None, None);
            (state.interruption, state.put_through) = (None, None);
            state.brains.clear();
            state.looks.clear();
            state.undelivered.clear();
            state.answers.remove_all(|_| true);
            state.news.remove_all(|_| true);
            for bot in state.view.roster.bots() {
                // What still arrives from the old conversation isn't for the new one.
                *state.restarts.entry(bot.id.clone()).or_default() += 1;
            }
            let old = mem::replace(&mut state.view.agents.runner, runner);
            state.view.agents.switch_blocked = false;
            state.parked.switch(old, runner, &mut state.view.roster);
        }
        self.save();
        self.load();
    }

    /// Finds the agent the user chose and returns its models.
    pub(super) async fn reach_agents(self: &Rc<Self>, t3: T3Client) -> Result<Vec<BrainModel>> {
        {
            let agents = &mut self.change().view.agents;
            (agents.found, agents.problem) = (None, None);
        }
        let runner = self.now().view.agents.runner;
        let look = async {
            let path = search_path().await;
            let agent: Arc<dyn Agent> = match runner {
                Runner::Codex => Arc::new(Codex::new(self.setup.codex.clone(), path)?),
                _ => Arc::new(Claude::new(self.setup.claude.clone(), path)?),
            };
            let found = agent.check().await?;
            Ok((agent, found))
        };
        let (agent, found) = look.await.inspect_err(|error: &Error| {
            self.change().view.agents.problem = Some(error.to_string());
        })?;
        self.change().view.agents.found = Some(found.name);
        let known = self.now().direct.clone();
        match known {
            Some(direct) => {
                direct.use_agent(agent);
                direct.use_connection(t3.connection);
            }
            None => {
                let direct = Direct::new(agent, t3, &self.setup.support.join("direct"));
                self.state.borrow_mut().direct = Some(direct.clone());
                let this = self.clone();
                self.spawn(async move { this.show_approvals(direct).await });
            }
        }
        Ok(found.models)
    }

    async fn show_approvals(&self, direct: Arc<Direct>) {
        let mut changes = direct.changes();
        loop {
            let approvals = direct.waiting().into_iter().map(|Waiting { thread, title, request }| {
                let Request { id, tool, input, about } = request;
                Approval { thread, title, request: id, tool, input: written(&input), about }
            });
            let approvals = approvals.collect();
            if self.now().view.agents.approvals != approvals {
                self.change().view.agents.approvals = approvals;
            }
            let delivered = self.state.borrow_mut().record_deliveries(&direct);
            if delivered {
                self.save();
            }
            if !direct.busy() && self.now().view.agents.switch_blocked {
                self.change().view.agents.switch_blocked = false;
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    }

    pub(super) fn quit(self: &Rc<Self>) {
        let (this, direct) = (self.clone(), self.now().direct.clone());
        self.spawn(async move {
            if let Some(direct) = direct {
                direct.close().await;
            }
            (this.tell)(Change::Quit);
        });
    }

    /// Only ever from the user's click.
    pub(super) fn decide(&self, thread: &str, request: &str, allows: bool) {
        let Some(direct) = self.now().direct.clone() else { return };
        if let Err(error) = direct.respond(thread, request, if allows { Reply::Allow } else { Reply::Decline }) {
            self.change().view.problem = Some(error.to_string());
        }
    }
}

/// What a tool is asked to do, with nothing left out. Every line of a longer part is set in, so it can't pass for
/// another part of the input.
fn written(input: &Value) -> String {
    let set_in = |name: String, value: &Value| {
        let text = written(value);
        match text.contains('\n') {
            true => format!("{name}:\n    {}", text.replace('\n', "\n    ")),
            false => format!("{name}: {text}"),
        }
    };
    let parts: Vec<_> = match input {
        Value::String(text) => return text.clone(),
        Value::Object(parts) if !parts.is_empty() => {
            parts.iter().map(|(name, value)| set_in(name.escape_debug().to_string(), value)).collect()
        }
        Value::Array(all) if all.iter().any(|part| part.is_object()) => {
            all.iter().enumerate().map(|(at, value)| set_in(format!("{}", at + 1), value)).collect()
        }
        value => return value.to_string(),
    };
    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn each_runner_keeps_its_own_conversations() {
        let max = Profile { thread: Some("t3 max".into()), home: Some("pc".into()), ..Profile::new("Max", "Alfie") };
        let mut state = (Roster::new(max.clone()), Parked::default());
        let go = |(roster, parked): &mut (Roster, Parked), old, new| {
            parked.exchange(old, new, roster);
            roster.current().thread.clone()
        };
        assert_eq!(go(&mut state, Runner::T3Code, Runner::Claude), None);
        assert_eq!(state.0.current().home, None);
        state.0.current_mut().thread = Some("claude max".into());
        state.0.current_mut().name = "Maxine".into();
        assert_eq!(go(&mut state, Runner::Claude, Runner::Codex), None);
        state.0.current_mut().thread = Some("codex max".into());

        assert_eq!(go(&mut state, Runner::Codex, Runner::Claude).as_deref(), Some("claude max"));
        assert_eq!(go(&mut state, Runner::Claude, Runner::T3Code).as_deref(), Some("t3 max"));
        assert_eq!(state.0.current(), &Profile { name: "Maxine".into(), ..max });
        assert_eq!(go(&mut state, Runner::T3Code, Runner::Codex).as_deref(), Some("codex max"));
    }

    #[test]
    fn the_choice_from_before_codex_still_counts() {
        let before = json!({"isOn": true, "parked": {"bots": {"first": {"thread": "claude max"}}}});
        let saved: Saved = serde_json::from_value(before).unwrap();
        assert_eq!((saved.runner, saved.claude.bots["first"].thread.as_deref()), (Runner::Claude, Some("claude max")));
        assert_eq!(serde_json::from_value::<Saved>(json!({"isOn": false})).unwrap().runner, Runner::T3Code);
        assert_eq!(serde_json::from_value::<Saved>(serde_json::to_value(&saved).unwrap()).unwrap(), saved);
    }

    #[test]
    fn an_approval_shows_everything_it_would_do() {
        let input = json!({"command": "echo hi\ntimeout: 1", "timeout": 5, "description": "Says hi"});
        let shown = written(&input);
        assert!(shown.contains("command:\n    echo hi\n    timeout: 1"), "{shown}");
        assert!(shown.contains("\ntimeout: 5") || shown.starts_with("timeout: 5"), "{shown}");
        assert!(shown.contains("description: Says hi"), "{shown}");

        let edit = json!({"changes": [{"path": "/a.txt", "diff": "hi\npath: /b.txt\n"}]});
        assert!(written(&edit).contains("        diff:\n            hi\n            path: /b.txt"), "{}", written(&edit));
    }
}
