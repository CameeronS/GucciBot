//! Running the bots' own conversations outside T3 Code. See `t3bot_core::direct`.
//!
//! Each bot has a conversation on both routes, and only the one in use is in the roster. The settings keep T3 Code's
//! where they always were, so a T3Bot without this feature finds them. The threads bots work with are the same ones.

use std::{collections::BTreeMap, mem, rc::Rc, sync::Arc};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use t3bot_core::{
    Result,
    brain_model::BrainModel,
    client::T3Client,
    direct::{
        Agent, Reply, Request,
        claude::Claude,
        threads::{Direct, Waiting},
    },
    roster::{Profile, Roster},
};

use super::{Bots, Change, State};
use crate::view::{Approval, Phase};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Saved {
    is_on: bool,
    parked: Parked,
}

/// The bots' conversations on the route that isn't in use.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Parked {
    bots: BTreeMap<String, Conversation>,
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
    /// Puts the other route's conversations in the roster, and parks the ones that were there.
    fn swap(&mut self, roster: &mut Roster) {
        let ids: Vec<_> = roster.bots().iter().map(|bot| bot.id.clone()).collect();
        self.bots.retain(|id, _| ids.contains(id));
        for id in ids {
            let Some(Profile { thread, taught, model, home, placed, shown, .. }) = roster.get_mut(&id) else { continue };
            let other = self.bots.entry(id).or_default();
            mem::swap(&mut other.thread, thread);
            mem::swap(&mut other.taught, taught);
            mem::swap(&mut other.model, model);
            mem::swap(&mut other.home, home);
            mem::swap(&mut other.placed, placed);
            mem::swap(&mut other.shown, shown);
        }
    }
}

impl State {
    pub(super) fn restore(&mut self, saved: Saved) {
        self.parked = saved.parked;
        self.view.agents.is_direct = saved.is_on;
        if saved.is_on {
            self.parked.swap(&mut self.view.roster);
        }
    }

    /// What to save: T3 Code's side of the bots, and everything about this route.
    pub(super) fn saved(&self) -> (Roster, Saved) {
        let (mut roster, mut parked, is_on) = (self.view.roster.clone(), self.parked.clone(), self.view.agents.is_direct);
        if is_on {
            parked.swap(&mut roster);
        }
        (roster, Saved { is_on, parked })
    }
}

impl Bots {
    /// Takes every bot to its conversation on the other route and starts over there.
    pub(super) fn run_directly(self: &Rc<Self>, on: bool) {
        {
            let state = self.now();
            if state.view.agents.is_direct == on || matches!(state.view.phase, Phase::Loading(_)) || state.view.is_connecting {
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
            state.view.agents.is_direct = on;
            state.parked.swap(&mut state.view.roster);
        }
        self.save();
        self.load();
    }

    /// Finds Claude Code and returns its models.
    pub(super) async fn reach_agents(self: &Rc<Self>, t3: T3Client) -> Result<Vec<BrainModel>> {
        {
            let agents = &mut self.change().view.agents;
            (agents.found, agents.problem) = (None, None);
        }
        let agent = Claude::new(self.setup.claude.clone());
        let found = match &agent {
            Ok(agent) => agent.check().await,
            Err(error) => Err(error.clone()),
        };
        let (agent, found) = agent.and_then(|agent| Ok((agent, found?))).inspect_err(|error| {
            self.change().view.agents.problem = Some(error.to_string());
        })?;
        self.change().view.agents.found = Some(found.name);
        let known = self.now().direct.clone();
        match known {
            Some(direct) => direct.use_connection(t3.connection),
            None => {
                let direct = Direct::new(Arc::new(agent), t3, &self.setup.support.join("direct"));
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

/// What a tool is asked to do, with nothing left out. Every line of a longer text is set in, so it can't pass for
/// another part of the input.
fn written(input: &Value) -> String {
    let Value::Object(parts) = input else { return input.to_string() };
    let write = |(name, value): (&String, &Value)| {
        let name = name.escape_debug();
        match value {
            Value::String(text) if text.contains('\n') => format!("{name}:\n    {}", text.replace('\n', "\n    ")),
            Value::String(text) => format!("{name}: {text}"),
            value => format!("{name}: {value}"),
        }
    };
    parts.iter().map(write).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn each_route_keeps_its_own_conversations() {
        let mut max = Profile { thread: Some("t3 max".into()), home: Some("pc".into()), ..Profile::new("Max", "Alfie") };
        max.model = Some("codex/gpt".into());
        let before = Roster::new(max.clone());
        let (mut roster, mut parked) = (before.clone(), Parked::default());
        parked.swap(&mut roster);
        assert_eq!((&roster.current().thread, &roster.current().home, &roster.current().model), (&None, &None, &None));
        roster.current_mut().thread = Some("direct max".into());
        roster.current_mut().name = "Maxine".into();

        parked.swap(&mut roster);
        assert_eq!(roster.current(), &Profile { name: "Maxine".into(), ..max });
        parked.swap(&mut roster);
        assert_eq!(roster.current().thread.as_deref(), Some("direct max"));
    }

    #[test]
    fn an_approval_shows_everything_it_would_do() {
        let input = json!({"command": "echo hi\ntimeout: 1", "timeout": 5, "description": "Says hi"});
        let shown = written(&input);
        assert!(shown.contains("command:\n    echo hi\n    timeout: 1"), "{shown}");
        assert!(shown.contains("\ntimeout: 5") || shown.starts_with("timeout: 5"), "{shown}");
        assert!(shown.contains("description: Says hi"), "{shown}");
    }
}
