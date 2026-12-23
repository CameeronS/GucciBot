//! Shows the turns that don't belong to the open chat, such as one for another bot or one the user left, in the chat
//! of the bot that works on them.

use std::rc::Rc;

use guccibot_core::{
    Result,
    activity::{Status, Step, finish},
    brain::{Brain, Event, Kind, Outcome},
    client::Started,
};
use tokio::sync::mpsc::{self, UnboundedSender};

use super::{Bots, State, Work};

/// A turn that was going on already when the chat opened.
pub(super) struct Followed {
    /// How often the bot had started over then.
    restarts: Option<usize>,
    turn: u64,
}

/// What a turn is doing now.
pub(super) fn label(steps: &[Step]) -> Option<&'static str> {
    steps.iter().rev().find(|step| step.status == Status::Running).map(|step| step.tool.label())
}

impl State {
    /// Whether something here follows a turn of this bot that its chat didn't start.
    pub(super) fn is_followed(&self, bot: &str) -> bool {
        self.hearing.get(bot).is_some_and(|hearing| hearing.try_lock().is_err()) || self.turn_followed(bot).is_some()
    }

    /// The number of a turn that was going on already when the chat opened.
    pub(super) fn turn_followed(&self, bot: &str) -> Option<u64> {
        let is_same = |followed: &&Followed| followed.restarts == self.restarts.get(bot).copied();
        self.followed.get(bot).filter(is_same).map(|followed| followed.turn)
    }

    /// Puts what the bot did in its chat, on one line for the whole run.
    pub(super) fn show_steps(&mut self, bot: &str, steps: Vec<Step>) {
        let Some(run) = steps.first().map(|step| step.run.clone()) else { return };
        let is_same = |kind: &Kind| matches!(kind, Kind::Activity(old) if old.first().is_some_and(|step| step.run == run));
        let line = self.new_line(Kind::Activity(steps), "", vec![]);
        let Some(lines) = self.open_lines(bot) else { return };
        match lines.iter_mut().rev().find(|line| is_same(&line.kind)) {
            Some(shown) => shown.kind = line.kind,
            None => lines.push(line),
        }
    }

    pub(super) fn forget_progress(&mut self, bot: &str) {
        self.progress.remove(bot);
        self.view.steps.remove(bot);
    }
}

impl Bots {
    /// Follows whatever this bot is busy with, unless its chat or something else here does already.
    #[cfg(feature = "direct")]
    pub(super) fn pick_up(self: &Rc<Self>, bot: &str, brain: &Brain) {
        if !self.may_follow(bot, brain) {
            return;
        }
        let (this, bot, brain) = (self.clone(), bot.to_string(), brain.clone());
        self.spawn(async move {
            if let Some(turn) = brain.running().await {
                this.follow(&bot, &brain, turn);
            }
        });
    }

    fn may_follow(&self, bot: &str, brain: &Brain) -> bool {
        let state = self.now();
        let is_known = state.brains.get(bot).is_some_and(|known| known.is_same(brain));
        is_known && self.shows_at_rest(bot) && !state.is_followed(bot)
    }

    /// Shows the rest of a turn that was going on already.
    pub(super) fn follow(self: &Rc<Self>, bot: &str, brain: &Brain, turn: Started) {
        if !self.may_follow(bot, brain) {
            return;
        }
        let (restarts, number) = (self.restarts_of(bot), self.next_turn());
        self.change().followed.insert(bot.into(), Followed { restarts, turn: number });
        let (this, bot, brain) = (self.clone(), bot.to_string(), brain.clone());
        self.spawn(async move {
            let rejoin = async |progress: UnboundedSender<Event>| brain.rejoin(turn, |event| _ = progress.send(event)).await;
            if let Err(error) = this.show_progress(&bot, rejoin).await {
                log::warn!("GucciBot lost sight of a bot's turn: {error}");
            }
            let state = &mut *this.change();
            if state.followed.get(&bot).is_some_and(|followed| followed.turn == number) {
                state.followed.remove(&bot);
            }
        });
    }

    /// Shows what this bot does in its chat while `work` goes on, and what it said once that's over.
    pub(super) async fn show_progress(
        &self, bot: &str, work: impl AsyncFnOnce(UnboundedSender<Event>) -> Result<Outcome>,
    ) -> Result<Outcome> {
        let (feed, mut events) = mpsc::unbounded_channel();
        // A new conversation knows nothing of this turn.
        let restarts = self.restarts_of(bot);
        let is_same = || self.restarts_of(bot) == restarts;
        let show = async {
            while let Some(event) = events.recv().await {
                match event {
                    Event::Submitted => self.show_latest(bot).await,
                    Event::Activity(steps) if is_same() => {
                        self.set_progress(bot, steps);
                    }
                    _ => {}
                }
            }
        };
        let (outcome, ()) = tokio::join!(work(feed), show);
        if is_same() {
            let left = self.now().progress.get(bot).cloned();
            // Nobody will say how these went.
            if outcome.is_err()
                && let Some(mut steps) = left
                && finish(&mut steps, true)
            {
                self.set_progress(bot, steps);
            }
            self.change().forget_progress(bot);
        }
        self.show_latest(bot).await;
        outcome
    }

    fn set_progress(&self, bot: &str, steps: Vec<Step>) {
        {
            let state = &mut *self.change();
            match label(&steps) {
                Some(label) => _ = state.view.steps.insert(bot.into(), label),
                None => _ = state.view.steps.remove(bot),
            }
            state.progress.insert(bot.into(), steps);
        }
        self.show_progress_of(bot);
    }

    /// Puts the steps of a turn that no chat started in the open chat. While that opens they'd come without what they're for.
    pub(super) fn show_progress_of(&self, bot: &str) {
        if !self.shows_at_rest(bot) || self.now().work_of(bot) == Some(&Work::Opening) {
            return;
        }
        let state = &mut *self.change();
        if let Some(steps) = state.progress.get(bot).cloned() {
            state.show_steps(bot, steps);
        }
    }

    /// Someone who switched to this bot meanwhile sees what it was asked and what it said.
    pub(super) async fn show_latest(&self, bot: &str) {
        let is_here = || self.shows_at_rest(bot);
        let brain = self.now().brains.get(bot).cloned().filter(|_| is_here());
        if let Some(brain) = brain
            && let Some(now) = self.history(bot, &brain).await
            && !now.is_empty()
            && is_here()
        {
            self.show_lines(bot, now);
        }
    }
}
