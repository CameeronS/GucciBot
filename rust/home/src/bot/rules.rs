//! A bot's rules. The user changes them in the bot's window, or says yes when the bot proposes a change.

use std::rc::Rc;

use guccibot_core::{
    Error, Result,
    brain::Brain,
    rules::{self, Author, Change, Rule},
};
use jiff::Timestamp;

use super::{Bots, Work};

impl Bots {
    /// Changes a bot's rules, and returns whether the rules visible to its brain changed.
    pub(super) fn change_rules(&self, id: &str, change: &Change<String>, by: Author) -> bool {
        let now = Timestamp::now().as_millisecond();
        self.edit_rules(id, |rules| rules::apply(rules, change, by, now))
    }

    /// Copies the picked ones of a bot's rules to other bots, telling the open current bot immediately if affected.
    pub(super) fn copy_rules(self: &Rc<Self>, id: &str, picked: &[String], to: &[String]) {
        let now = Timestamp::now().as_millisecond();
        let mut copied = self.rules_of(id);
        copied.retain(|rule| picked.contains(&rule.id));
        for other in to.iter().filter(|other| *other != id) {
            if self.edit_rules(other, |rules| rules::copy(rules, &copied, now)) {
                self.tell_rules(other);
            }
        }
    }

    /// `change` returns whether it changed anything. Returns whether the visible rules block changed.
    fn edit_rules(&self, id: &str, change: impl FnOnce(&mut Vec<Rule>) -> bool) -> bool {
        let mut is_changed = false;
        self.edit(id, |bot| is_changed = change(&mut bot.rules));
        if is_changed { self.follow_rules(id) } else { false }
    }

    /// Has the bot's brain, once it has one, follow the rules the bot has now.
    /// Returns whether the rules visible to the bot changed.
    pub(super) fn follow_rules(&self, id: &str) -> bool {
        let state = self.now();
        if let Some((brain, bot)) = state.brains.get(id).zip(state.view.roster.get(id)) {
            brain.use_rules(&bot.rules)
        } else {
            false
        }
    }

    pub(super) fn rules_target(&self, id: &str) -> Option<Brain> {
        let state = self.now();
        let is_open = state.is_up() && self.is_open(id);
        if !is_open || matches!(state.work_of(id), Some(Work::Loading(_) | Work::Opening)) {
            return None;
        }
        let bot = state.view.roster.get(id)?;
        let brain = state.brain(id).cloned()?;
        if bot.thread.is_none() && brain.thread().is_none() {
            return None;
        }
        Some(brain)
    }

    pub(super) fn tell_rules(self: &Rc<Self>, id: &str) {
        let Some((here, brain)) = self.host(id).zip(self.rules_target(id)) else { return };
        here.interrupt();
        here.works(id, Work::Thinking);
        let bot = id.to_string();
        here.start_turn(id, async move |this| {
            this.sync_rules_now(&bot, &brain).await?;
            this.finish(&bot);
            Ok(())
        });
    }

    pub(super) async fn sync_rules_now(self: &Rc<Self>, id: &str, brain: &Brain) -> Result<()> {
        let (this, id, brain) = (self.clone(), id.to_string(), brain.clone());
        self.see_through(async move {
            if this.now().view.roster.get(&id).is_none() {
                return Ok(());
            }
            let result = match brain.sync_rules().await {
                Err(Error::SignedOut) => {
                    this.sign_out();
                    brain.sync_rules().await
                }
                result => result,
            };
            this.remember_told_rules(&id, &brain);
            result.map(drop)
        })
        .await
    }

    pub(super) fn remember_told_rules(&self, id: &str, brain: &Brain) {
        if self.now().brains.get(id).is_some_and(|known| known.is_same(brain)) {
            let told = brain.told_rules();
            self.edit(id, |bot| bot.told_rules = told);
        }
    }

    pub(super) fn rules_of(&self, id: &str) -> Vec<Rule> {
        self.now().view.roster.get(id).map(|bot| bot.rules.clone()).unwrap_or_default()
    }
}

/// What the user typed in the window, or none when that's nothing.
pub fn typed(text: &str) -> Option<String> {
    Some(text.trim().to_string()).filter(|text| !text.is_empty())
}

/// What the change does, for "Okay, adding that rule." and "Please say yes if I should add that rule."
pub fn verb<R>(change: &Change<R>) -> (&'static str, &'static str) {
    match change {
        Change::Add { .. } => ("adding", "add"),
        Change::Edit { .. } => ("changing", "change"),
        Change::Remove { .. } => ("removing", "remove"),
        Change::Switch { is_on: true, .. } => ("turning on", "turn on"),
        Change::Switch { is_on: false, .. } => ("turning off", "turn off"),
        Change::Kind { .. } => ("moving", "move"),
    }
}

/// The change as in "Adding the rule “Never push to main”", for the bot to hear that it wasn't carried out.
pub fn doing(change: &Change<String>, rules: &[Rule]) -> String {
    let text = |id: &String| rules.iter().find(|rule| rule.id == *id).map(|rule| rule.text.as_str());
    let named = |id| text(id).map_or("that rule".into(), |text| format!("the rule “{text}”"));
    match change {
        Change::Add { text } => format!("Adding the rule “{text}”"),
        Change::Edit { rule, text } => format!("Changing {} to “{text}”", named(rule)),
        Change::Remove { rule } => format!("Removing {}", named(rule)),
        Change::Switch { rule, is_on } => format!("Turning {} {}", named(rule), if *is_on { "on" } else { "off" }),
        Change::Kind { rule, kind } => format!("Making {} {}", named(rule), kind.named()),
    }
}

/// The order as a bot writes it.
pub fn written(change: &Change<usize>) -> String {
    match change {
        Change::Add { text } => format!("(rule add {text})"),
        Change::Edit { rule, text } => format!("(rule edit {rule}: {text})"),
        Change::Remove { rule } => format!("(rule remove {rule})"),
        Change::Switch { rule, is_on } => format!("(rule {} {rule})", if *is_on { "on" } else { "off" }),
        // Bots can't write it, so this only says what it is.
        Change::Kind { rule, kind } => format!("(rule {rule}: {})", kind.named()),
    }
}

/// The change in words, for the bot that asked another one. Not the way it's written, so that one doesn't take
/// it for its own rules.
pub fn wanted(change: &Change<usize>) -> String {
    let what = match change {
        Change::Add { text } => format!("add the rule “{text}”"),
        Change::Edit { rule, text } => format!("change its rule {rule} to “{text}”"),
        Change::Remove { rule } => format!("remove its rule {rule}"),
        Change::Switch { rule, is_on } => format!("turn its rule {rule} {}", if *is_on { "on" } else { "off" }),
        Change::Kind { rule, kind } => format!("make its rule {rule} {}", kind.named()),
    };
    format!("to change its rules: {what}")
}

/// The rule the change is about, as the bot numbered it.
pub fn number(change: &Change<usize>) -> Option<usize> {
    match change {
        Change::Add { .. } => None,
        Change::Edit { rule, .. } | Change::Remove { rule } | Change::Switch { rule, .. } | Change::Kind { rule, .. } => {
            Some(*rule)
        }
    }
}
