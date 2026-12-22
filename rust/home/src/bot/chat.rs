//! A bot's one conversation and the one turn it can have, whoever looks at it.

use std::{cell::Cell, mem, rc::Rc};

use guccibot_core::{
    brain::{self, Brain, Interruption},
    orders::ThreadRef,
};
use tokio::{sync::mpsc, task::AbortHandle};

use super::{State, Work, history::Pages};
use crate::view::{Line, Picture, ProviderQuestion, Queued, Steering, View};

#[derive(Default)]
pub(super) struct Chat {
    /// None while nobody has it open, and until it was read for someone who only glances at it.
    pub lines: Option<Vec<Line>>,
    pub pages: Pages,
    /// What the bot thinks with, while its chat is open.
    pub brain: Option<Brain>,
    pub turn: Option<Turn>,
    pub work: Option<Work>,
    /// What the turn is doing now.
    pub step: Option<&'static str>,
    pub can_steer: bool,
    pub provider_question: Option<ProviderQuestion>,
    pub queue: Queue,
    /// How the user cut the bot off, until it hears of that along with their next words.
    pub interruption: Option<Interruption>,
    /// The last line that the user said rather than typed.
    pub spoken: Option<u64>,
    /// A bot gets one go at mending an order by itself each time the user asks for something, so it can't go
    /// round in circles. After that it hears what failed along with the user's next words.
    pub has_retried: bool,
    #[cfg(feature = "direct")]
    pub notion_request: Option<super::notion::Request>,
}

/// What the bot is doing for the user right now.
#[derive(Clone)]
pub(super) struct Turn {
    pub following: Option<(ThreadRef, String)>,
    pub steer: Option<mpsc::UnboundedSender<brain::Steer>>,
    pub is_typing: bool,
    pub is_stopped: Rc<Cell<bool>>,
    task: AbortHandle,
}

/// The messages that wait for the bot's turn to end.
#[derive(Default)]
pub(super) struct Queue {
    pub waiting: Vec<Queued>,
    pub is_paused: bool,
    pub steering: Option<Steering>,
    /// Held until the thread accepts it, so a failed send can put it back.
    pub pending: Option<Queued>,
}

impl Chat {
    /// Nobody looks at it any more. What waits in its queue stays.
    pub fn close(&mut self) {
        *self = Self { queue: mem::take(&mut self.queue), has_retried: self.has_retried, ..Self::default() };
    }

    pub fn is_typing(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.is_typing && !turn.is_stopped.get())
    }

    /// The pictures in it, sent or not.
    pub fn pictures(&self) -> impl Iterator<Item = &Picture> {
        let unsent = self.queue.waiting.iter().chain(&self.queue.pending).map(|message| &message.images);
        self.lines.iter().flatten().map(|line| &line.images).chain(unsent).flatten()
    }
}

impl Turn {
    pub fn new(task: AbortHandle) -> Self {
        Self { following: None, steer: None, is_typing: false, is_stopped: Rc::default(), task }
    }

    pub fn stop(&self) {
        self.is_stopped.set(true);
        self.task.abort();
    }
}

impl Queue {
    /// Returns why a message that was on its way isn't there any more.
    #[must_use]
    fn finish_steering(&mut self) -> Option<&'static str> {
        let Some(Steering::Sending(id)) = self.steering.take() else { return None };
        self.remove(&id);
        Some("The message may have arrived. Check the conversation before sending it again.")
    }

    /// The same. It goes on when the user says so.
    #[must_use]
    fn pause(&mut self) -> Option<&'static str> {
        let lost = self.finish_steering();
        if let Some(message) = self.pending.take() {
            self.waiting.insert(0, message);
        }
        self.is_paused = !self.waiting.is_empty();
        lost
    }

    pub fn remove(&mut self, id: &str) -> Option<Queued> {
        if self.steering.as_ref().is_some_and(|steer| steer.id() == id) {
            return None;
        }
        let index = self.waiting.iter().position(|message| message.id == id)?;
        let message = self.waiting.remove(index);
        if self.waiting.is_empty() {
            self.is_paused = false;
        }
        Some(message)
    }
}

impl State {
    /// A bot's conversation, also before anything happened in it.
    pub(super) fn chat(&mut self, bot: &str) -> &mut Chat {
        if !self.chats.contains_key(bot) {
            self.chats.insert(bot.into(), Chat::default());
        }
        self.chats.get_mut(bot).unwrap()
    }

    pub(super) fn brain(&self, bot: &str) -> Option<&Brain> {
        self.chats.get(bot)?.brain.as_ref()
    }

    /// Whether a window has this bot's chat open.
    pub(super) fn shows(&self, bot: &str) -> bool {
        self.current() == bot || self.view.shown().id == bot
    }

    /// Whether that chat has no turn of its own in it.
    pub(super) fn shows_at_rest(&self, bot: &str) -> bool {
        self.shows(bot) && matches!(self.work_of(bot), None | Some(Work::Opening))
    }

    pub(super) fn lines(&self, bot: &str) -> &[Line] {
        self.chats.get(bot).and_then(|chat| chat.lines.as_deref()).unwrap_or_default()
    }

    pub(super) fn open_lines(&mut self, bot: &str) -> Option<&mut Vec<Line>> {
        self.chats.get_mut(bot)?.lines.as_mut()
    }

    /// Puts a bot's conversation in its chat, unless nobody has that open any more.
    pub(super) fn show_lines(&mut self, bot: &str, lines: Vec<Line>) {
        if self.shows(bot) {
            let chat = self.chat(bot);
            chat.lines = Some(kept(chat.lines.take().unwrap_or_default(), lines));
        }
    }

    /// Has its queue wait for the user.
    pub(super) fn pause_queue(&mut self, bot: &str) {
        let lost = self.chat(bot).queue.pause();
        self.tell_in_draft(bot, lost);
    }

    pub(super) fn finish_steering(&mut self, bot: &str) {
        let lost = self.chat(bot).queue.finish_steering();
        self.tell_in_draft(bot, lost);
    }

    pub(super) fn tell_in_draft(&mut self, bot: &str, problem: Option<&str>) {
        if let Some((draft, problem)) = self.draft_of(bot).zip(problem) {
            draft.problem = Some(problem.into());
        }
    }

    /// The thread has what the user wrote for this bot, from its queue or from the message box.
    pub(super) fn arrived(&mut self, bot: &str) {
        let was_waiting = self.chats.get_mut(bot).is_some_and(|chat| chat.queue.pending.take().is_some());
        if !was_waiting && let Some(draft) = self.draft_of(bot) {
            draft.clear();
        }
    }

    /// Puts the chats that are open in the view.
    pub(super) fn show_chats(&self, view: &mut View) {
        if let Some(glance) = &mut view.glance {
            glance.lines = self.chats.get(&glance.bot).and_then(|chat| chat.lines.clone());
        }
        let Some(chat) = self.chats.get(self.current()) else { return };
        view.lines = chat.lines.clone().unwrap_or_default();
        (view.current_step, view.can_steer) = (chat.step, chat.can_steer);
        view.provider_question = chat.provider_question.clone();
        let Queue { waiting, is_paused, steering, .. } = &chat.queue;
        (view.draft.queued, view.draft.is_paused, view.draft.steering) = (waiting.clone(), *is_paused, steering.clone());
    }
}

/// The lines of a chat that was read again, where the ones the page has already keep their ids. With new ones it would
/// build the whole chat anew.
fn kept(before: Vec<Line>, mut now: Vec<Line>) -> Vec<Line> {
    let mut before = &before[..];
    for line in &mut now {
        let is_same = |old: &Line| (&old.kind, &old.text, &old.images) == (&line.kind, &line.text, &line.images);
        if let Some(at) = before.iter().position(is_same) {
            line.id = before[at].id;
            before = &before[at + 1..];
        }
    }
    now
}

#[cfg(test)]
mod tests {
    use guccibot_core::roster::{Profile, Roster};

    use super::*;
    use crate::view::Glance;

    fn line(id: u64, text: &str, images: &[&str]) -> Line {
        let images: Vec<_> = images.iter().map(|id| Picture { id: (*id).into(), name: "a.png".into() }).collect();
        let (kind, image_count) = (brain::Kind::User, images.len());
        Line { created_at: None, id, kind, text: text.into(), images, image_count }
    }

    #[test]
    fn a_chat_that_is_read_again_keeps_the_messages_the_page_has() {
        let mut roster = Roster::new(Profile::new("Max", "Alfie"));
        let max = roster.current().id.clone();
        let chef = roster.add("Chef", "", None, &[]).id.clone();
        let mut state = State::new(View::new(roster));
        let again = || vec![line(7, "Yes", &[]), line(8, "", &["dog"]), line(9, "Yes", &[]), line(10, "Bye", &[])];
        let before = [line(1, "", &["cat"]), line(2, "Yes", &[]), line(3, "", &["dog"]), line(4, "Yes", &[])];
        let kept = [2, 3, 4, 10];
        let shown = |lines: &[Line]| lines.iter().map(|it| it.id).collect::<Vec<_>>();
        state.show_lines(&max, before.to_vec());
        state.show_lines(&max, again());
        assert_eq!(shown(state.lines(&max)), kept);

        // Nobody has this one open yet.
        state.show_lines(&chef, before.to_vec());
        assert!(state.lines(&chef).is_empty());
        state.view.glance = Some(Glance { bot: chef.clone(), lines: None });
        state.show_lines(&chef, before.to_vec());
        state.show_lines(&chef, again());
        assert_eq!(shown(state.lines(&chef)), kept);
    }
}
