//! A bot's one conversation and the one turn it can have, whoever looks at it.

use std::{cell::Cell, mem, rc::Rc};

use guccibot_core::{
    brain::{self, Brain, Interruption},
    orders::ThreadRef,
};
use tokio::{sync::mpsc, task::AbortHandle};

use super::{
    Bots, State, Work,
    answering::Ask,
    history::Pages,
    seats::{Here, Sitting},
};
use crate::view::{Line, Picture, Proposed, ProviderQuestion, Queued, Steering, View};

#[derive(Default)]
pub(super) struct Chat {
    /// None while nobody has it open, and until it was read for someone who only glances at it.
    pub lines: Option<Vec<Line>>,
    pub pages: Pages,
    /// What the bot thinks with, while its chat is open.
    pub brain: Option<Brain>,
    /// Another one for each time the chat opens, so what was read for the time before doesn't count.
    pub opened: Rc<()>,
    /// The model the user just picked, until its brain has it.
    pub picked: Option<String>,
    pub turn: Option<Turn>,
    /// The device that last asked for something. If more comes of that, it's told there.
    pub asked_by: Option<Rc<Sitting>>,
    pub work: Option<Work>,
    /// What the turn is doing now.
    pub step: Option<&'static str>,
    pub can_steer: bool,
    pub provider_question: Option<ProviderQuestion>,
    /// What the bot has asked the user to say yes to, and the card for it if there's one.
    pub asked: Option<Ask>,
    pub proposed: Option<Proposed>,
    pub waiting_for_answer: Option<AbortHandle>,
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
    /// The change to Notion that waits for the user's approval.
    #[cfg(feature = "direct")]
    pub notion: Option<crate::notion::Proposal>,
}

/// What the bot is doing for the user right now. It ends when this goes, so a chat with one turn in it can't have another
/// one going on.
pub(super) struct Turn {
    pub number: u64,
    /// The device it's for. Only that one speaks.
    pub seat: Rc<Sitting>,
    pub following: Option<(ThreadRef, String)>,
    pub steer: Option<mpsc::UnboundedSender<brain::Steer>>,
    pub is_typing: bool,
    pub is_stopped: Rc<Cell<bool>>,
    task: AbortHandle,
}

/// The messages that wait for the bot's turn to end.
#[derive(Default)]
pub(super) struct Queue {
    pub waiting: Vec<Waiting>,
    pub is_paused: bool,
    pub steering: Option<Steering>,
    /// Held until the thread accepts it, so a failed send can put it back.
    pub pending: Option<Waiting>,
}

pub(super) struct Waiting {
    pub message: Queued,
    /// The device it's from.
    pub seat: Rc<Sitting>,
    pub is_spoken: bool,
}

impl Chat {
    /// Nobody looks at it any more. What waits in its queue stays.
    pub fn close(&mut self) {
        *self = Self { queue: mem::take(&mut self.queue), has_retried: self.has_retried, ..Self::default() };
    }

    /// The user answered, or doesn't have to any more.
    pub fn stop_waiting(&mut self) {
        if let Some(waiting) = self.waiting_for_answer.take() {
            waiting.abort();
        }
    }

    pub fn is_typing(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.is_typing && !turn.is_stopped.get())
    }

    /// The pictures in it, sent or not.
    pub fn pictures(&self) -> impl Iterator<Item = &Picture> {
        let unsent = self.queue.waiting.iter().chain(&self.queue.pending).map(|it| &it.message.images);
        self.lines.iter().flatten().map(|line| &line.images).chain(unsent).flatten()
    }
}

impl Turn {
    pub fn new(number: u64, seat: Rc<Sitting>, task: AbortHandle) -> Self {
        Self { number, seat, following: None, steer: None, is_typing: false, is_stopped: Rc::default(), task }
    }

    pub fn stop(&self) {
        self.is_stopped.set(true);
        self.task.abort();
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.stop();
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
        if let Some(next) = self.pending.take() {
            self.waiting.insert(0, next);
        }
        self.is_paused = !self.waiting.is_empty();
        lost
    }

    pub fn remove(&mut self, id: &str) -> Option<Queued> {
        if self.steering.as_ref().is_some_and(|steer| steer.id() == id) {
            return None;
        }
        let index = self.waiting.iter().position(|it| it.message.id == id)?;
        let Waiting { message, .. } = self.waiting.remove(index);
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

    pub(super) fn lines(&self, bot: &str) -> &[Line] {
        self.chats.get(bot).and_then(|chat| chat.lines.as_deref()).unwrap_or_default()
    }

    pub(super) fn open_lines(&mut self, bot: &str) -> Option<&mut Vec<Line>> {
        self.chats.get_mut(bot)?.lines.as_mut()
    }

    /// Puts the chats that are open in the view.
    pub(super) fn show_chats(&self, view: &mut View) {
        if let Some(glance) = &mut view.glance {
            glance.lines = self.chats.get(&glance.bot).and_then(|chat| chat.lines.clone());
        }
        let bot = &view.home.roster.current().id;
        view.provider_question = self.card_for(bot, |chat| chat.provider_question.as_ref());
        view.proposed = self.card_for(bot, |chat| chat.proposed.as_ref());
        view.asked = self.open_ask(bot);
        view.secret = self.secret_of(bot).or_else(|| self.secrets.first().map(|request| &request.card)).cloned();
        let Some(chat) = self.chats.get(bot) else { return };
        #[cfg(feature = "direct")]
        {
            view.notion = chat.notion.clone();
        }
        view.lines = chat.lines.clone().unwrap_or_default();
        (view.current_step, view.can_steer) = (chat.step, chat.can_steer);
        let Queue { waiting, is_paused, steering, .. } = &chat.queue;
        view.draft.queued = waiting.iter().map(|it| it.message.clone()).collect();
        (view.draft.is_paused, view.draft.steering) = (*is_paused, steering.clone());
    }

    /// This bot's, or else another one's, as the page marks that bot as waiting for the user.
    fn card_for<T: Clone>(&self, bot: &str, card: impl Fn(&Chat) -> Option<&T>) -> Option<T> {
        self.chats.get(bot).and_then(&card).or_else(|| self.chats.values().find_map(&card)).cloned()
    }
}

impl Bots {
    /// Puts a bot's conversation in its chat, unless nobody has that open any more.
    pub(super) fn show_lines(&self, bot: &str, lines: Vec<Line>) {
        if self.shows(bot) {
            let state = &mut *self.change();
            let chat = state.chat(bot);
            chat.lines = Some(kept(chat.lines.take().unwrap_or_default(), lines));
        }
    }

    /// Has its queue wait for the user.
    pub(super) fn pause_queue(&self, bot: &str) {
        let lost = self.change().chat(bot).queue.pause();
        self.tell_in_draft(bot, lost);
    }

    pub(super) fn finish_steering(&self, bot: &str) {
        let lost = self.change().chat(bot).queue.finish_steering();
        self.tell_in_draft(bot, lost);
    }

    /// Whoever talks to this bot sees it. With nobody there, whoever left something unsent does.
    pub(super) fn tell_in_draft(&self, bot: &str, problem: Option<&str>) {
        let Some(problem) = problem else { return };
        let is_open = self.is_open(bot);
        self.change_all(|own| {
            let is_theirs = !is_open || own.current == bot;
            if let Some(draft) = own.draft_of(bot).filter(|_| is_theirs) {
                draft.problem = Some(problem.into());
            }
        });
    }
}

impl Here {
    /// The thread has what the user wrote for this bot, from its queue or from this device's message box.
    pub(super) fn arrived(&self, bot: &str) {
        let was_waiting = self.change().chats.get_mut(bot).is_some_and(|chat| chat.queue.pending.take().is_some());
        if !was_waiting && let Some(draft) = self.change_own().draft_of(bot) {
            draft.clear();
        }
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
    use super::*;

    fn line(id: u64, text: &str, images: &[&str]) -> Line {
        let images: Vec<_> = images.iter().map(|id| Picture { id: (*id).into(), name: "a.png".into() }).collect();
        let (kind, image_count) = (brain::Kind::User, images.len());
        Line { created_at: None, id, kind, text: text.into(), images, image_count }
    }

    #[test]
    fn a_chat_that_is_read_again_keeps_the_messages_the_page_has() {
        let before = vec![line(1, "", &["cat"]), line(2, "Yes", &[]), line(3, "", &["dog"]), line(4, "Yes", &[])];
        let again = vec![line(7, "Yes", &[]), line(8, "", &["dog"]), line(9, "Yes", &[]), line(10, "Bye", &[])];
        let shown = kept(before, again);
        assert_eq!(shown.iter().map(|it| it.id).collect::<Vec<_>>(), [2, 3, 4, 10]);
    }
}
