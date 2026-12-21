//! A bot's rules. The user changes them in the bot's window, or says yes when the bot proposes a change.

use std::rc::Rc;

use guccibot_core::{
    Error, Result,
    brain::Brain,
    rules::{self, Author, Change, Rule},
};
use jiff::Timestamp;

use super::Bots;
use crate::view::Phase;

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
        if id != state.current() || !state.view.is_open() {
            return None;
        }
        let bot = state.view.roster.get(id)?;
        let brain = state.brain.clone()?;
        if bot.thread.is_none() && brain.thread().is_none() {
            return None;
        }
        Some(brain)
    }

    pub(super) fn tell_rules(self: &Rc<Self>, id: &str) {
        let Some(brain) = self.rules_target(id) else { return };
        self.interrupt();
        self.change().view.phase = Phase::Thinking;
        let id = id.to_string();
        self.start_turn(async move |this| {
            this.sync_rules_now(&id, &brain).await?;
            this.settle();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(id: &str, text: &str) -> Rule {
        Rule { id: id.into(), text: text.into(), is_on: true, added_by: Author::User, added_at: 0, allows: None, kind: None }
    }

    #[test]
    fn a_change_is_told_by_its_rules_text() {
        let rules = [rule("a", "Never push to main")];
        let off = Change::Switch { rule: "a".to_string(), is_on: false };
        assert_eq!(doing(&off, &rules), "Turning the rule “Never push to main” off");
        let gone = Change::Remove { rule: "b".to_string() };
        assert_eq!(doing(&gone, &rules), "Removing that rule");
        let edit = Change::Edit { rule: "a".to_string(), text: "Ask first".into() };
        assert_eq!(doing(&edit, &rules), "Changing the rule “Never push to main” to “Ask first”");
        assert_eq!(verb(&off), ("turning off", "turn off"));
    }

    #[test]
    fn a_change_is_written_as_the_order_and_wanted_in_words() {
        let edit = Change::Edit { rule: 2, text: "Ask first".into() };
        assert_eq!(written(&edit), "(rule edit 2: Ask first)");
        assert_eq!(written(&Change::Switch { rule: 3, is_on: true }), "(rule on 3)");
        assert_eq!(wanted(&Change::Add { text: "Be brief".into() }), "to change its rules: add the rule “Be brief”");
        assert!(!wanted(&edit).contains("(rule"));
        assert_eq!((number(&edit), number(&Change::<usize>::Add { text: String::new() })), (Some(2), None));
        assert_eq!(typed("  Be brief \n"), Some("Be brief".into()));
        assert_eq!(typed(" "), None);
    }
}
