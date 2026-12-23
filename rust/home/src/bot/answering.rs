//! The user's words, the bot's answers, and whatever it brings up by itself.

use std::{
    mem,
    pin::pin,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Duration,
};

use guccibot_core::{
    Error, Result,
    activity::Status,
    brain::{self, Brain, Context, Ending, Event, Input, Interruption, Kind, NOT_FOR_ME, Outcome, Steer},
    deletion::{self, Deletion},
    orders::Order,
    overview::Contact,
    place::COMPUTER,
    roster::Profile,
    rules::{Author, Proposal, Rule},
    speed::Speed,
};
use tokio::{sync::mpsc, time::sleep};

#[cfg(feature = "direct")]
use super::notion::{Request, Retry, wants_change};
use super::{
    Answer, Bots, Change, Doing, ORIGINAL_NAME, State, Work, chat::Waiting, ordering::Undelivered, progress::label, rules,
    seats::Here,
};
use crate::view::{AskId, Asking, Attention, Phase, Picture, Proposed, Queued, Steering};

/// How long an answer waits for the latest from the machines.
const PATIENCE: Duration = Duration::from_millis(400);

/// What the user typed or said.
pub struct Message {
    text: String,
    input: Input,
    /// The same images, for the screen.
    pictures: Vec<Picture>,
    /// The bot whose draft it was.
    drafted_for: String,
    contact: Option<Contact>,
    /// What they were asked when they sent or said it. It can't answer anything else.
    asked: Option<AskId>,
    /// The instructions of the skills it names with a command, and how to use them.
    skill: Option<String>,
}

impl Message {
    pub fn spoken(text: String, asked: Option<AskId>) -> Self {
        Self { text, input: Input::Spoken, pictures: vec![], drafted_for: String::new(), contact: None, asked, skill: None }
    }

    fn is_spoken(&self) -> bool {
        self.input == Input::Spoken
    }

    /// Whether these words are for what was asked under this id.
    fn is_for(&self, id: AskId) -> bool {
        self.asked == Some(id) && self.pictures.is_empty()
    }
}

/// Something a bot asked that waits for the user's yes.
#[derive(Clone)]
pub(super) struct Ask {
    pub id: AskId,
    pub what: Asked,
}

/// What the app asked the user to say yes to. Only their own yes carries it out, so no bot can.
#[derive(Debug, Clone)]
pub(super) enum Asked {
    Deletion(Deletion),
    Rules(Proposal),
    Skill(super::skills::Proposal),
    Round(super::rounds::Proposal),
}

impl Asked {
    /// The bot that was asked to do it.
    pub fn speaker(&self) -> &str {
        match self {
            Self::Skill(p) => &p.speaker,
            Self::Round(p) => &p.speaker,
            Self::Deletion(deletion) => &deletion.speaker,
            Self::Rules(proposal) => &proposal.speaker,
        }
    }

    /// `rules` are the speaker's, here and below.
    fn question(&self, rules: &[Rule]) -> Vec<String> {
        match self {
            Self::Skill(p) => vec![p.question()],
            Self::Round(p) => vec![p.question.clone()],
            Self::Deletion(deletion) => deletion.question().to_vec(),
            Self::Rules(proposal) => proposal.question(rules),
        }
    }

    fn answer(&self, text: &str) -> deletion::Answer {
        match self {
            Self::Skill(_) | Self::Round(_) => match text.trim().trim_end_matches(['.', '!']).to_lowercase().as_str() {
                "yes" | "yes please" | "yes, please" | "confirm" => deletion::Answer::Yes,
                _ => deletion::Answer::Other,
            },
            Self::Deletion(deletion) => deletion.answer(text),
            Self::Rules(proposal) => proposal.answer(text),
        }
    }

    /// What it would have done, as in "Deleting Waffle".
    fn what(&self, rules: &[Rule]) -> String {
        match self {
            Self::Skill(p) => format!("Saving /{}", p.name),
            Self::Round(p) => p.question.clone(),
            Self::Deletion(deletion) => format!("Deleting {}", deletion.names()),
            Self::Rules(proposal) => rules::doing(&proposal.change, rules),
        }
    }

    /// What the app says to a yes, or to an answer that isn't clear.
    fn reply(&self, is_yes: bool) -> String {
        match (self, is_yes) {
            (Self::Skill(_) | Self::Round(_), _) => "Okay.".into(),
            (Self::Deletion(deletion), true) => format!("Okay, deleting {}.", deletion.names()),
            (Self::Deletion(deletion), false) => format!("Please say yes if I should delete {}.", deletion.names()),
            (Self::Rules(proposal), true) => format!("Okay, {} that rule.", rules::verb(&proposal.change).0),
            (Self::Rules(proposal), false) => {
                format!("Please say yes if I should {} that rule.", rules::verb(&proposal.change).1)
            }
        }
    }
}

impl State {
    fn is_delivering(&self, bot: &str) -> bool {
        self.delivering.get(bot).is_some_and(|restarts| *restarts == self.restarts.get(bot).copied())
    }

    fn finish_segment(&mut self, bot: &str, answer: Option<u64>, shown: &[brain::Line], rows: &[brain::Line]) {
        let mut rows = rows.iter().enumerate().filter_map(|(i, row)| {
            let text = match shown.get(i).and_then(|line| row.text.strip_prefix(&line.text)) {
                Some(rest) => rest.trim_start(),
                None => &row.text,
            };
            (!text.is_empty()).then_some((&row.kind, text))
        });

        if let Some(lines) = self.open_lines(bot)
            && let Some(line) = lines.iter_mut().find(|line| Some(line.id) == answer)
        {
            if let Some((kind, text)) = rows.next() {
                line.text = text.to_string();
                line.kind.clone_from(kind);
            } else {
                lines.retain(|line| Some(line.id) != answer);
            }
        }
        for (kind, text) in rows {
            self.add_line(bot, kind.clone(), text, vec![]);
        }
    }

    fn take_line_back(&mut self, bot: &str, id: Option<u64>) {
        if let Some(lines) = self.open_lines(bot) {
            lines.retain(|line| Some(line.id) != id);
        }
    }
}

/// What becomes of a message when the user sends it.
enum Sent {
    Now(Box<Message>),
    /// It waits under this id.
    Later(String),
}

impl Here {
    fn typed(&self, state: &State, bot: &str, text: &str, pictures: &[Picture], contact: &Option<Contact>) -> Result<Message> {
        let bot = state.view.roster.get(bot).ok_or_else(|| Error::new("That bot is gone."))?;
        if !pictures.is_empty() {
            if !state.brain(&bot.id).is_some_and(|brain| brain.can().images) {
                return Err(Error::new("Connect to T3 Code in Plugins to send images."));
            }
            if contact.as_ref().is_some_and(|contact| contact.thread.environment.is_some()) {
                return Err(Error::new(format!("T3 Code can only send images to threads on this {COMPUTER}.")));
            }
        }
        let kept = self.pictures.images.lock().unwrap();
        let images = pictures
            .iter()
            .map(|picture| kept.get(&picture.id).cloned())
            .collect::<Option<_>>()
            .ok_or_else(|| Error::new("An image is missing. Attach it again before sending."))?;
        Ok(Message {
            text: text.trim().into(),
            input: Input::Typed(images),
            pictures: pictures.to_vec(),
            drafted_for: bot.id.clone(),
            contact: contact.clone(),
            asked: None,
            skill: if contact.is_none() && !text.trim().starts_with("/notion ") {
                self.chat_skill(state, &bot.id, text.trim())?
            } else {
                None
            },
        })
    }

    fn can_submit(&self) -> bool {
        let (phase, own) = (self.phase(), self.own());
        phase.can_submit(own.is_hands_free, own.is_hearing_speech())
    }

    fn can_queue(&self) -> bool {
        let (phase, own) = (self.phase(), self.own());
        phase.can_queue() && !own.draft.is_sending && own.glance.is_none()
    }

    pub(super) fn steer(&self, id: &str) {
        let (bot, can_queue) = (self.current(), self.can_queue());
        let state = &mut *self.change();
        let Some(chat) = state.chats.get(&bot) else { return };
        if !chat.can_steer || !can_queue || chat.queue.steering.is_some() {
            return;
        }
        let Some(sender) = chat.turn.as_ref().and_then(|turn| turn.steer.as_ref()) else { return };
        let Some(Waiting { message: item, .. }) = chat.queue.waiting.iter().find(|it| it.message.id == id) else { return };
        if item.text.trim().starts_with("/notion ") {
            return self.problem("Send Notion requests as separate messages.");
        }
        match self.typed(state, &bot, &item.text, &item.images, &item.contact) {
            Ok(Message { text, input, contact, skill, .. }) => {
                #[cfg(feature = "direct")]
                let heard = text.clone();
                if chat.brain.as_ref().is_some_and(|brain| brain.can_steer(&input))
                    && sender.send(Steer { id: id.into(), text, input, contact, skill }).is_ok()
                {
                    state.chat(&bot).queue.steering = Some(Steering::Requested(id.into()));
                    #[cfg(feature = "direct")]
                    state.policy.lock().unwrap().heard(&bot, heard);
                }
            }
            Err(error) => self.problem(error.to_string()),
        }
    }

    pub(super) fn submit(&self, steer: bool, asked: Option<AskId>) {
        match self.send_draft(steer, asked) {
            Some(Sent::Now(message)) => self.reply(*message),
            Some(Sent::Later(id)) if steer => {
                self.steer(&id);
                self.speak_up_when_quiet();
            }
            _ => {}
        }
    }

    fn send_draft(&self, steer: bool, asked: Option<AskId>) -> Option<Sent> {
        let (bot, can_submit, can_queue) = (self.current(), self.can_submit(), self.can_queue());
        let is_new = self.asked_since(asked).is_some();
        let state = &mut *self.change();
        let own = &mut *self.change_own();
        if own.glance.is_some() || !own.draft.can_send() || !(can_submit || can_queue) {
            return None;
        }
        // Nor may it wait in line, where nobody knows any more what it was an answer to.
        if is_new {
            let name = state.view.roster.get(&bot).map(|bot| bot.name.clone()).unwrap_or_default();
            own.draft.problem =
                Some(format!("{name} has asked something new meanwhile, so this wasn't sent. Answer that first."));
            return None;
        }
        let message = match self.typed(state, &bot, &own.draft.text, &own.draft.images, &own.contact) {
            Ok(message) => Message { asked, ..message },
            Err(error) => {
                own.problem = Some(error.to_string());
                return None;
            }
        };
        // An answer to the bot's question needn't wait for it to finish talking.
        let answers = state.question_of(&bot).is_some_and(|asking| message.is_for(asking.id));
        let is_opening = state.work_of(&bot) == Some(&Work::Opening);
        let is_asked = state.is_asked(&bot);
        let (draft, queue) = (&mut own.draft, &mut state.chat(&bot).queue);
        if (can_queue || steer) && !answers {
            let id = uuid::Uuid::new_v4().to_string();
            // It goes before the ones that were stopped, as it does once the chat is there.
            let resumes = is_opening && mem::take(&mut queue.is_paused);
            let at = if resumes { 0 } else { queue.waiting.len() };
            let text = mem::take(&mut draft.text);
            let (images, contact) = (message.pictures, message.contact);
            let message = Queued { id: id.clone(), text, images, contact };
            queue.waiting.insert(at, Waiting { message, seat: self.seat.clone(), is_spoken: false });
            draft.clear();
            return Some(Sent::Later(id));
        }
        draft.is_sending = true;
        if !is_asked {
            queue.is_paused = false;
        }
        Some(Sent::Now(message.into()))
    }

    pub(super) fn resume_queue(&self) {
        {
            let bot = self.current();
            let state = &mut *self.change();
            if state.is_asked(&bot) || self.own().glance.is_some() || !state.chat(&bot).queue.is_paused {
                return;
            }
            state.chat(&bot).queue.is_paused = false;
        }
        self.speak_up_when_quiet();
    }

    /// The device whose message this bot takes next, if it can take one.
    fn next_sender(&self, bot: &str) -> Option<Here> {
        let state = self.now();
        let chat = state.chats.get(bot)?;
        // The bot hears the answer to its question first.
        let can_go_on = !chat.queue.is_paused && chat.brain.is_some() && !state.is_asking(bot);
        let next = chat.queue.waiting.first().filter(|_| can_go_on)?;
        Some(Here { seat: next.seat.clone(), ..self.clone() })
    }

    /// Has the bot reply to the first message in line, which came from this device.
    fn send_next(&self, bot: &str) {
        let message = {
            let state = &mut *self.change();
            let Some(next) = state.chats.get(bot).and_then(|chat| chat.queue.waiting.first()) else { return };
            let Queued { text, images, contact, .. } = &next.message;
            let message = if next.is_spoken {
                Ok(Message { contact: contact.clone(), ..Message::spoken(text.clone(), None) })
            } else {
                self.typed(state, bot, text, images, contact)
            };
            if message.is_ok() {
                let queue = &mut state.chat(bot).queue;
                queue.pending = Some(queue.waiting.remove(0)).filter(|it| !it.is_spoken);
            }
            message
        };
        match message {
            Ok(message) if self.is_at(bot) => self.reply(message),
            // They went on to another bot, so the reply is only shown.
            Ok(message) => self.think_about(bot, None, message),
            Err(error) => {
                self.problem(error.to_string());
                self.pause_queue(bot);
            }
        }
    }

    /// Has it wait until the bot is done with what it does for another device.
    fn wait_in_line(&self, bot: &str, message: Message) {
        let is_spoken = message.is_spoken();
        let Message { text, pictures: images, contact, drafted_for, .. } = message;
        let contact = if is_spoken { self.own().contact.clone() } else { contact };
        let message = Queued { id: uuid::Uuid::new_v4().to_string(), text, images, contact };
        self.change().chat(bot).queue.waiting.push(Waiting { message, seat: self.seat.clone(), is_spoken });
        if !is_spoken && let Some(draft) = self.change_own().draft_of(&drafted_for) {
            draft.clear();
        }
        self.settle();
    }

    /// The user said or sent this to the bot they talk to.
    pub(super) fn reply(&self, mut message: Message) {
        if message.is_spoken() {
            message.text = self.tag(&message.text);
        }
        if self.answer_question_in_words(&message) {
            return;
        }
        let bot = self.current();
        if self.is_for_another(&bot) {
            return self.wait_in_line(&bot, message);
        }
        if self.answer(&message) {
            return;
        }
        if let Some(question) = self.asked_since(message.asked) {
            return self.ask_first(&bot, message, question);
        }
        let is_no = message.text.trim().trim_end_matches(['.', '!']).eq_ignore_ascii_case("no");
        let has_declined =
            is_no && self.asked_by(&message).is_some_and(|ask| matches!(ask.what, Asked::Round(_) | Asked::Skill(_)));
        self.call_off(&bot, "The user didn't say yes.");
        if has_declined {
            {
                let state = &mut *self.change();
                state.add_line(&bot, Kind::User, &message.text, vec![]);
                state.add_line(&bot, Kind::Reply, "Okay, no changes.", vec![]);
            }
            if !message.is_spoken() {
                self.change_own().draft.clear();
            }
            return self.finish(&bot);
        }
        if (message.is_spoken() || (message.pictures.is_empty() && message.contact.is_none() && message.drafted_for == bot))
            && self.round_request(&message.text, message.is_spoken())
        {
            return;
        }
        // They answered before the last bot had put them through.
        let next = {
            let next = self.own().put_through.clone();
            next.filter(|id| *id != bot && self.now().view.roster.get(id).is_some())
        };
        let opened = next.map(|id| self.choose(&id));
        let bot = self.current();
        if self.is_for_another(&bot) {
            return self.wait_in_line(&bot, message);
        }
        self.change_own().problem = None;
        if message.is_spoken() {
            self.tell(Change::Heard);
        }
        self.think_about(&bot, opened, message);
    }

    /// Has the bot reply to this. It's said on this device while its user talks with the bot, and shown wherever the chat is
    /// open. `opened` is the brain of the bot when its chat has just been opened for this.
    fn think_about(&self, bot: &str, opened: Option<Result<Brain>>, mut message: Message) {
        self.asks(bot);
        let bot = bot.to_string();
        self.start_turn(&bot.clone(), Work::Thinking, async move |this| {
            let result = this.converse(&bot, opened, &mut message).await;
            #[cfg(feature = "direct")]
            this.dropped_notion(&bot);
            if let Err(error) = result {
                if message.is_spoken() {
                    return Err(error);
                }
                if this.now().view.roster.get(&message.drafted_for).is_some() {
                    if let Some(draft) = this.change_own().draft_of(&message.drafted_for) {
                        draft.is_sending = false;
                    }
                    this.pause_queue(&message.drafted_for);
                }
                this.problem_at(&bot, error.to_string());
            } else {
                this.hear_out(&bot).await;
                if matches!(result, Ok(Some(Ending::Finished))) && this.rotate(&bot) {
                    return Ok(());
                }
            }
            this.finish(&bot);
            Ok(())
        });
    }

    async fn check_queue(brain: &Brain) -> Result<()> {
        let Some(thread) = brain.thread() else { return Ok(()) };
        let now = brain.look(&thread).await?;
        if now.thread.pending_request_count.unwrap_or(0) > 0 {
            let place = if brain.can().asks_here { "here" } else { "in T3 Code" };
            return Err(Error::new(format!("Answer the question {place} before resuming the queue.")));
        }
        Ok(())
    }

    async fn converse(&self, bot: &str, opened: Option<Result<Brain>>, message: &mut Message) -> Result<Option<Ending>> {
        if let Some(brain) = opened {
            self.recall(bot, &brain?).await;
        }
        let (brain, speaker, voice, others, team, waiting, contact, overview, undelivered, interruption) = {
            let state = &mut *self.state.borrow_mut();
            state.exchanges = 0;
            state.chat(bot).has_retried = false;
            let speaker = state.view.roster.get_mut(bot).ok_or_else(|| Error::new("That bot is gone."))?;
            speaker.last_activity_at = Some(jiff::Timestamp::now().as_millisecond());
            let speaker = speaker.clone();
            // So "a bit faster" goes on from where it is.
            let voice = match state.view.speed_of(&speaker) {
                Speed::NORMAL => speaker.voice.clone(),
                speed => format!("{}, at {speed}× speed", speaker.voice),
            };
            let others: Vec<Profile> = state.view.roster.bots().iter().filter(|it| it.id != bot).cloned().collect();
            let team = state.view.roster.team_of(&speaker.id);
            let waiting = state.view.waiting(&speaker.id);
            let failed = state.undelivered.extract_if(.., |order| order.to == speaker.id);
            let failed: Vec<String> = failed.map(|order| order.why).collect();
            let brain = state.brain(bot).cloned().ok_or_else(|| Error::new("That bot is gone."))?;
            let interruption = state.chat(bot).interruption.take();
            let own = &mut *self.change_own();
            if message.is_spoken() {
                if interruption == Some(Interruption::StillTalking)
                    && let Some(lines) = state.open_lines(bot)
                    && let Some(before) = lines.pop_if(|line| line.kind == Kind::User)
                {
                    message.text = format!("{} {}", before.text, message.text);
                }
                let said = state.add_line(bot, Kind::User, &message.text, vec![]);
                state.chat(bot).spoken = Some(said);
                // After a long break they've likely forgotten whom they were talking to.
                if own.current == bot && self.has_passed(own.last_passed_on, 15 * 60) {
                    own.contact = None;
                }
            }
            let is_live = message.is_spoken() && own.current == bot;
            let contact = if is_live { own.contact.clone() } else { message.contact.clone() };
            if contact.is_none() && (message.is_spoken() || speaker.id != message.drafted_for) {
                message.skill = self.chat_skill(state, bot, &message.text)?;
            }
            let overview = state.overview.clone();
            (brain, speaker, voice, others, team, waiting, contact, overview, failed, interruption)
        };
        self.changed.notify_one();
        self.save();
        #[cfg(feature = "direct")]
        self.now().policy.lock().unwrap().heard(&speaker.id, message.text.clone());
        let message = &*message;
        let aloud = self.own().talks_with(bot);
        let Message { text, input, skill, .. } = message;
        let local = contact.is_none() && (message.is_spoken() || message.drafted_for == speaker.id);
        #[cfg(feature = "direct")]
        let retry = message.is_spoken() && text.trim_end_matches(['.', '!']).eq_ignore_ascii_case("retry notion")
            || text.trim().eq_ignore_ascii_case("/notion retry");
        #[cfg(feature = "direct")]
        let original = if retry || text.starts_with("/notion ") {
            if !local {
                return Err(Error::new("Ask a local bot directly for Notion access, outside a thread."));
            }
            let request = if retry {
                match self.change().chat(bot).notion_request.take() {
                    Some(Request::Dropped(request)) => Some(request),
                    _ => None,
                }
            } else {
                text.strip_prefix("/notion ").map(|ask| Retry::Order(ask.to_owned()))
            };
            if !message.is_spoken() && !matches!(request, Some(Retry::Voice(_))) {
                self.change().add_line(bot, Kind::User, text, message.pictures.clone());
                self.arrived(bot);
            }
            match request {
                Some(Retry::Voice(words)) => Some(words),
                Some(Retry::Order(ask)) => {
                    self.ask_notion(&speaker.id, &ask, aloud).await;
                    return Ok(None);
                }
                None => {
                    self.notion_answer(
                        &speaker.id,
                        "No stopped Notion request to retry. Check Notion before asking again.",
                        aloud,
                    );
                    return Ok(None);
                }
            }
        } else {
            None
        };
        #[cfg(feature = "direct")]
        if local && (retry || message.is_spoken() && wants_change(text)) {
            let words = original.as_ref().unwrap_or(text).clone();
            self.change().chat(bot).notion_request = Some(Request::Pending(Retry::Voice(words)));
        }
        #[cfg(feature = "direct")]
        let repeat = original.map(|words| format!("Retry only the Notion part of this request. Return one (notion) order with the full content. Do not repeat other actions.\n{words}"));
        #[cfg(feature = "direct")]
        let text = repeat.as_ref().unwrap_or(text);
        let (rounds, rounds_offset) = self.setup.unseen_reports(&speaker.id, brain.thread().as_ref().map(|t| t.id.as_str()));
        let ask = async |events: mpsc::UnboundedSender<Event>| {
            let report = match &overview {
                Some(overview) => overview.report(PATIENCE).await,
                None => None,
            };
            let others: Vec<&Profile> = others.iter().collect();
            let archive = local.then(|| self.setup.excerpts(&speaker, text)).flatten();
            let context = Context {
                archive: archive.as_deref(),
                overview: None,
                talking_to: contact.as_ref(),
                name: Some(speaker.name.as_str()).filter(|name| *name != ORIGINAL_NAME),
                voice: Some(&voice),
                others: &others,
                team: team.as_ref(),
                skill: skill.as_deref(),
                undelivered: &undelivered,
                waiting: &waiting,
                rounds: &rounds,
                interruption,
            };
            let informed = Context { overview: report.as_ref(), ..context.clone() };
            if self.now().chats.get(bot).is_some_and(|chat| chat.queue.pending.is_some()) {
                Self::check_queue(&brain).await?;
            }
            let (send, mut steers) = mpsc::unbounded_channel();
            if let Some(turn) = &mut self.change().chat(bot).turn {
                turn.steer = Some(send);
            }
            match brain.ask_steerable(text, input, informed, &mut steers, |event| _ = events.send(event)).await {
                Err(Error::SignedOut) => {
                    self.sign_out();
                    if !input.images().is_empty() {
                        return Err(Error::new("Reconnect to T3 Code in Plugins to send images."));
                    }
                    brain.ask(text, input, context, |event| _ = events.send(event)).await
                }
                outcome => outcome,
            }
        };
        let said = self.say(bot, aloud, Some(message), || (), ask).await;
        self.remember_told_rules(&speaker.id, &brain);
        let (mut outcome, delivered) = said?;
        outcome.orders = self.find_calendar(&speaker.id, outcome.orders);
        if speaker.continue_from.is_some() && local {
            self.edit(&speaker.id, |bot| bot.continue_from = None);
        }
        if rounds_offset > 0
            && let Some(thread) = brain.thread()
        {
            self.setup.mark_reports_seen(&speaker.id, &thread.id, rounds_offset);
        }
        if outcome.orders.iter().any(|order| matches!(order, Order::Notion(_))) {
            #[cfg(feature = "direct")]
            self.change().chat(bot).notion_request.take();
            if !self.is_open(&speaker.id) {
                return Ok(None);
            }
            if !local {
                self.problem("Ask a local bot directly for Notion access, outside a thread.");
            } else if let [Order::Notion(ask)] = outcome.orders.as_slice()
                && outcome.ending == Ending::Finished
            {
                #[cfg(feature = "direct")]
                self.ask_notion(&speaker.id, ask, aloud).await;
                #[cfg(not(feature = "direct"))]
                {
                    _ = ask;
                    self.problem("This build doesn't include the Notion reader.");
                }
            } else {
                self.problem("Ask for one Notion action at a time.");
            }
            return Ok(None);
        }
        #[cfg(feature = "direct")]
        self.dropped_notion(bot);
        #[cfg(feature = "direct")]
        if retry {
            return Ok(None);
        }
        // Bots rarely say (back), so one that answers for itself has the user back. They may have picked another
        // thread while it was thinking.
        if outcome.is_for_bot() {
            let thread = contact.map(|contact| contact.thread);
            self.change_own().contact.take_if(|now| Some(&now.thread) == thread.as_ref());
        }
        // Cutting in on the bot now must not stop a message half way.
        self.see_through(self.carry_out(outcome.orders, outcome.began, &speaker.id, &brain, delivered, aloud)).await;
        self.wake(&speaker.id, &brain).await?;
        Ok((local && self.own().current == speaker.id).then_some(outcome.ending))
    }

    /// Shows and speaks each sentence of the brain's reply as soon as it is written. `unasked` is for what the user didn't just
    /// ask about, and runs once they've been told.
    async fn say(
        &self, speaker: &str, aloud: bool, message: Option<&Message>, unasked: impl FnOnce(),
        ask: impl AsyncFnOnce(mpsc::UnboundedSender<Event>) -> Result<Outcome>,
    ) -> Result<(Outcome, Input)> {
        // They may hang up or go to another bot while it goes on for another device.
        let aloud = || aloud && self.own().talks_with(speaker);
        let (feed, mut events) = mpsc::unbounded_channel();
        let mut unasked = Some(unasked);
        let mut tell = || {
            if let Some(unasked) = unasked.take() {
                unasked();
            }
        };
        if self.is_at(speaker) {
            self.start_reply();
        }
        let show = async {
            let mut answer = None;
            let mut announced = false;
            let mut warned = false;
            let mut shown = vec![];
            let mut delivered = message.map(|message| message.input.clone()).unwrap_or_default();
            // They already know they were heard, so only speak up about a wait that's truly long.
            let mut long_wait = pin!(sleep(self.setup.second * 6));
            let mut is_waiting = aloud() && message.is_some();
            loop {
                let event = tokio::select! {
                    biased;
                    event = events.recv() => event,
                    () = &mut long_wait, if is_waiting => {
                        is_waiting = false;
                        self.say_aloud("Still on it.");
                        continue;
                    }
                };
                let Some(event) = event else { break };
                if !matches!(event, Event::Following(..) | Event::CanSteer(_) | Event::Preview(_)) {
                    is_waiting = false;
                }
                if let Some(turn) = &mut self.state.borrow_mut().chat(speaker).turn {
                    let was_typing = turn.is_typing;
                    match event {
                        Event::Preview(_) | Event::Sentence(_) => turn.is_typing = true,
                        Event::Steered(..) | Event::PassingOn | Event::Asking | Event::Activity(_) => turn.is_typing = false,
                        _ => {}
                    }
                    if turn.is_typing != was_typing {
                        self.changed.notify_one();
                    }
                }
                match event {
                    Event::Question(question) => {
                        let card = question.and_then(|mut request| {
                            let asked = request.asked.pop()?;
                            Some(crate::view::ProviderQuestion {
                                bot: speaker.into(),
                                request: request.request,
                                id: asked.id,
                                question: guccibot_core::question::Question {
                                    text: asked.question,
                                    options: asked.options.into_iter().map(|o| o.label).collect(),
                                    several: false,
                                },
                            })
                        });
                        if card.is_some() {
                            if aloud() {
                                self.say_aloud("I need your answer in GucciBot.");
                            }
                            self.notice(speaker, Attention::Question);
                        }
                        self.change().chat(speaker).provider_question = card;
                    }
                    Event::Following(thread, run) => {
                        if let Some(turn) = &mut self.change().chat(speaker).turn {
                            turn.following = Some((thread, run));
                        }
                    }
                    Event::CanSteer(can) => self.change().chat(speaker).can_steer = can,
                    Event::SteerQueued(id) => {
                        self.change().chat(speaker).queue.steering.take_if(|pending| pending.id() == id);
                    }
                    Event::Steering(id) => {
                        self.change().chat(speaker).queue.steering = Some(Steering::Sending(id));
                    }
                    Event::SteerFailed(id, error) => {
                        let is_lost = {
                            let state = &mut *self.change();
                            let queue = &mut state.chat(speaker).queue;
                            let is_lost = queue.steering.take_if(|pending| pending.id() == id).is_some();
                            is_lost.then(|| queue.remove(&id)).is_some()
                        };
                        if is_lost {
                            let problem = format!("The message may have arrived. Check before sending it again. {error}");
                            self.tell_in_draft(speaker, Some(&problem));
                        }
                    }
                    Event::Steered(id, rows, input) => {
                        delivered = Input::Typed([delivered.images(), input.images()].concat());
                        let state = &mut *self.change();
                        let queue = &mut state.chat(speaker).queue;
                        queue.steering = None;
                        if let Some(item) = queue.remove(&id) {
                            state.finish_segment(speaker, answer.take(), &shown, &rows);
                            shown = rows;
                            state.add_line(speaker, Kind::User, item.text.trim(), item.images);
                        }
                    }
                    Event::Submitted => {
                        let Some(message) = message else { continue };
                        self.change().add_line(speaker, Kind::User, &message.text, message.pictures.clone());
                        self.arrived(&message.drafted_for);
                    }
                    Event::Sentence(sentence) if message.is_some() && sentence.starts_with(NOT_FOR_ME) => {
                        if message.is_some_and(Message::is_spoken) {
                            let state = &mut *self.change();
                            let said = state.chat(speaker).spoken;
                            state.take_line_back(speaker, said);
                        }
                        break;
                    }
                    Event::Preview(text) => {
                        let state = &mut *self.change();
                        if text.is_empty() {
                            state.take_line_back(speaker, answer.take());
                        } else if let Some(lines) = state.open_lines(speaker)
                            && let Some(line) = lines.iter_mut().find(|line| Some(line.id) == answer)
                        {
                            line.text = text;
                        } else {
                            answer = Some(state.add_line(speaker, Kind::Reply, &text, vec![]));
                        }
                    }
                    Event::Sentence(sentence) => {
                        tell();
                        if aloud() {
                            self.does(Doing::Speaking);
                            self.say_aloud(&sentence);
                        }
                    }
                    Event::Activity(steps) => {
                        let current = label(&steps);
                        let announce = aloud() && self.change().chat(speaker).provider_question.is_none();
                        if announce && !warned && steps.iter().any(|step| step.status == Status::Failed) {
                            self.say_aloud("A tool failed. You can check the activity in chat.");
                            warned = true;
                        } else if announce
                            && !announced
                            && let Some(label) = current
                        {
                            self.say_aloud(&format!("{label}."));
                            announced = true;
                        }
                        let state = &mut *self.change();
                        state.chat(speaker).step = current;
                        state.show_steps(speaker, steps);
                    }
                    Event::PassingOn => {}
                    Event::Asking => {
                        if aloud() {
                            self.say_aloud("I need your OK in GucciBot's window before I can carry on.");
                        }
                        self.notice(speaker, Attention::Question);
                    }
                }
            }
            (answer, shown, delivered)
        };
        let (outcome, (answer, shown, delivered)) = tokio::join!(ask(feed), show);
        {
            let state = &mut *self.change();
            let chat = state.chat(speaker);
            (chat.step, chat.provider_question) = (None, None);
            if let Some(turn) = &mut chat.turn {
                (turn.following, turn.is_typing) = (None, false);
            }
            chat.can_steer &= message.is_none();
        }
        if message.is_some() {
            self.finish_steering(speaker);
        }
        let outcome = outcome?;
        let wrote = !outcome.display.is_empty();
        self.change().finish_segment(speaker, answer, &shown, &outcome.display);
        match outcome.ending {
            Ending::Finished | Ending::Working => {}
            Ending::Asking => {
                self.pause_queue(speaker);
                let request = "I need your answer in T3 Code before I can carry on.";
                if aloud() { self.say_aloud(request) } else { self.problem_at(speaker, request) }
            }
            Ending::Stopped => {
                let place = if self.now().is_direct() { "" } else { " Its thread in T3 Code says why." };
                return Err(Error::new(format!("The brain stopped before it finished.{place}")));
            }
        }
        if outcome.ending == Ending::Asking {
            self.notice(speaker, Attention::Question);
        } else if wrote {
            self.notice(speaker, Attention::Message);
        }
        self.save_reply(speaker);
        tell();
        Ok((outcome, delivered))
    }

    // MARK: Stopping

    /// Stops what the bot does in its chat, also when it does that for another device.
    pub(super) fn stop(&self) {
        let bot = self.current();
        if self.now().brain(&bot).is_none() {
            return;
        }
        if self.is_for_another(&bot) {
            self.interrupt();
            self.settle();
            let seat = self.now().chats[&bot].turn.as_ref().map(|turn| turn.seat.clone());
            return seat.into_iter().for_each(|seat| Here { seat, ..self.clone() }.stop());
        }
        #[cfg(feature = "direct")]
        {
            let state = self.now();
            if state.is_direct()
                && let (Some(direct), Some(thread)) = (&state.direct, state.brain(&bot).and_then(|brain| brain.thread()))
            {
                direct.interrupt(&thread.id);
            }
        }
        let following = self.change().chat(&bot).turn.as_mut().and_then(|turn| turn.following.take());
        if let Some((thread, run)) = following {
            let state = self.now();
            if !state.is_direct()
                && let Some(connection) = state.connection()
            {
                let (this, bot) = (self.clone(), bot.clone());
                self.spawn(async move {
                    if connection.interrupt(&thread, &run).await.is_err() {
                        this.problem_at(&bot, "Stopped here. Check T3 Code to see if the run is still active.");
                    }
                });
            }
        }
        // They asked for quiet and can read it, so don't start over.
        self.told(&bot, true);
        self.cut_in(false);
        self.save_reply(&bot);
        {
            // Whatever comes next is a new thought.
            let state = &mut *self.state.borrow_mut();
            let chat = state.chat(&bot);
            if chat.interruption == Some(Interruption::StillTalking) {
                chat.interruption = Some(Interruption::TalkedOver { heard: String::new() });
            }
        }
        self.finish(&bot);
    }

    /// Stops what goes on here, along with the bot's turn unless that's for another device.
    pub(super) fn interrupt(&self) {
        let bot = self.current();
        if !self.is_for_another(&bot) {
            let phase = self.phase();
            let is_busy = self.seat.speech().is_talking() || matches!(phase, Phase::Thinking | Phase::Speaking);
            self.stop_work(&bot);
            // Until the bot is done talking, they may not know what they'd be saying yes to.
            if is_busy {
                self.call_off(&bot, "The user cut in.");
            }
            // News or an answer they talked over before it made a sound comes up again later. Until the bot speaks, all
            // they can have heard is what it was doing.
            self.told(&bot, phase == Phase::Speaking && !self.heard_of_reply().is_empty());
        }
        self.hush();
    }

    /// Before the user goes to another bot, or once they hang up. The bot stops, unless another device sees its chat.
    pub(super) fn let_go(&self) {
        let bot = self.current();
        if !self.others_at(&bot).iter().any(|here| here.seat.is_here()) {
            return self.interrupt();
        }
        if !self.is_for_another(&bot) {
            self.told(&bot, true);
        }
        self.hush();
    }

    /// Goes quiet, whatever the bot does.
    fn hush(&self) {
        if self.phase().is_dictating() {
            self.discard_dictation();
        }
        self.stop_doing();
        self.stop_talking();
        self.hears_nobody();
        self.change_own().stops_doing();
    }

    /// Nothing is going on here: wait for the user, or bring up what has been waiting for them.
    pub(super) fn settle(&self) {
        let bot = self.current();
        self.pass_on_news();
        self.hears_nobody();
        self.change_own().rests();
        self.show_progress_of(&bot);
        let glanced = {
            let own = &mut *self.change_own();
            if own.is_hands_free { None } else { own.glance.take() }
        };
        if let Some(glance) = glanced {
            // The call is over, so from now on they talk to the bot they see. Why it ended is still news.
            let problem = self.own().problem.clone();
            self.switch_to(&glance.bot);
            self.change_own().problem = problem;
            return;
        }
        // It may be at work for another device.
        let is_busy = self.now().work_of(&bot).is_some();
        // Anything else said now could make their yes mean something else.
        if !is_busy && self.now().is_asked(&bot) {
            self.pause_queue(&bot);
            return self.wait_for_answer(&bot);
        }
        let next = self.change_own().put_through.take();
        if let Some(id) = next.filter(|id| *id != bot && self.now().view.roster.get(id).is_some()) {
            return self.switch_to(&id);
        }
        if !is_busy {
            self.go_on(&bot);
        }
    }

    /// Has the bot do what has been waiting for its turn to end.
    fn go_on(&self, bot: &str) {
        let (can_retry, has_answer, has_news) = {
            let state = self.now();
            let is_failed = |order: &Undelivered| order.to == bot && order.can_retry;
            let has_retried = state.chats.get(bot).is_some_and(|chat| chat.has_retried);
            (
                !has_retried && state.undelivered.iter().any(is_failed),
                // One at a time, so the chat shows the reply to each.
                !state.is_delivering(bot) && state.answers.waiting().iter().any(|answer| answer.to == bot),
                state.news_for(bot).is_some(),
            )
        };
        let (here, start): (Here, fn(&Here, &str)) = if can_retry {
            (self.asker(bot), Here::retry)
        } else if has_answer {
            (self.asker(bot), Here::pass_on_answer)
        } else if has_news {
            (self.listener(bot), Here::announce)
        } else {
            if self.mention_news() {
                return;
            }
            let Some(here) = self.next_sender(bot) else { return };
            (here, Here::send_next)
        };
        if self.lets_go_on(&here, bot) {
            start(&here, bot);
        }
    }

    /// They may be talking on the device that this is for. That one has the bot go on by itself once they're done. When they
    /// went on to another bot, it's for nobody here, so it waits for everyone who's still in the chat.
    fn lets_go_on(&self, here: &Here, bot: &str) -> bool {
        let is_quiet = |here: &Here| here.is(&self.seat) || here.is_quiet();
        if here.is_at(bot) { is_quiet(here) } else { self.seats_at(bot).iter().all(is_quiet) }
    }

    /// More of what comes in this chat is for this device.
    pub(super) fn asks(&self, bot: &str) {
        self.change().chat(bot).asked_by = Some(self.seat.clone());
    }

    /// The device that hears more about what it asked for. Once its user went on to another bot, that's only shown.
    fn asker(&self, bot: &str) -> Here {
        let asked_by = self.now().chats.get(bot).and_then(|chat| chat.asked_by.clone());
        asked_by.map_or_else(|| self.listener(bot), |seat| Here { seat, ..self.clone() })
    }

    /// The one that hears what nobody asked for: one in a call with the bot, or else this one.
    fn listener(&self, bot: &str) -> Here {
        self.seats_at(bot).into_iter().find(|here| here.own().talks_with(bot)).unwrap_or_else(|| self.clone())
    }
}

impl Bots {
    /// Stops what a bot does in its chat, whoever it's for.
    pub(super) fn stop_work(&self, bot: &str) {
        self.stop_turn(bot);
        let seat = {
            let state = &mut *self.change();
            let chat = state.chat(bot);
            (chat.provider_question, chat.can_steer, chat.work) = (None, false, None);
            if chat.step.take().is_some()
                && let Some(steps) = chat.lines.iter_mut().flatten().rev().find_map(|line| match &mut line.kind {
                    Kind::Activity(steps) => Some(steps),
                    _ => None,
                })
            {
                for step in steps.iter_mut().filter(|s| s.status == Status::Running) {
                    step.status = Status::Stopped;
                }
            }
            chat.turn.as_ref().map(|turn| turn.seat.clone())
        };
        self.pause_queue(bot);
        if let Some(seat) = seat {
            seat.change_own().all_drafts().for_each(|draft| draft.is_sending = false);
        }
    }

    /// The bot stopped telling its news and answers. Returns what nobody heard to the ones that wait.
    pub(super) fn told(&self, bot: &str, heard: bool) {
        let state = &mut *self.state.borrow_mut();
        let told: Vec<_> = state.news.unheard().iter().filter(|news| state.owner_of(news) == bot).cloned().collect();
        state.news.stopped(heard, |news| told.contains(news));
        state.answers.stopped(heard, |answer| answer.to == bot);
    }

    // MARK: Answers

    /// Has a bot hear an answer, to the end, even when the user leaves its chat or presses Stop meanwhile. The open chat
    /// carries out its orders after the reply. Otherwise they're carried out here.
    async fn deliver_answer(
        self: &Rc<Self>, answer: Answer, brain: &Brain, events: mpsc::UnboundedSender<Event>,
    ) -> Result<Outcome> {
        let (this, brain, restarts) = (self.clone(), brain.clone(), self.restarts_of(&answer.to));
        self.state.borrow_mut().delivering.insert(answer.to.clone(), restarts);
        self.see_through(async move {
            let bot = &answer.to;
            let has_arrived = AtomicBool::new(false);
            let hear = async |progress: mpsc::UnboundedSender<Event>| {
                let note = |event| {
                    if event == Event::Submitted {
                        has_arrived.store(true, Relaxed);
                    }
                    // Once they've left the chat that showed the reply, it's a turn like any other.
                    _ = if events.is_closed() { progress.send(event) } else { events.send(event) };
                };
                brain.hear(&answer.text, &answer.from, answer.heard, note).await
            };
            let told = this.show_progress(bot, hear).await;
            this.remember_told_rules(bot, &brain);
            // Deleted or started over meanwhile, it has nothing more to do with this.
            let is_gone = this.restarts_of(bot) != restarts || this.now().view.roster.get(bot).is_none();
            if !is_gone {
                this.state.borrow_mut().delivering.remove(bot);
            }
            if !events.is_closed() {
                return told;
            }
            if !is_gone {
                this.end_unseen(&answer, &brain, &told, has_arrived.into_inner()).await;
            }
            this.look_again();
            this.speak_up_when_quiet();
            told
        })
        .await
    }

    /// Sees to what's left of an answer whose reply no open chat has shown to the end.
    async fn end_unseen(self: &Rc<Self>, answer: &Answer, brain: &Brain, told: &Result<Outcome>, has_arrived: bool) {
        let bot = &answer.to;
        // They talked over the reply, so it comes up again, and its orders with it.
        if self.now().answers.waiting().contains(answer) {
            return;
        }
        if !has_arrived {
            // It's told once its chat is open.
            return self.state.borrow_mut().answers.add(answer.clone());
        }
        let outcome = told.as_ref().ok().filter(|outcome| outcome.ending != Ending::Stopped);
        let is_question = outcome.is_some_and(|outcome| outcome.ending == Ending::Asking);
        self.notice(bot, if is_question { Attention::Question } else { Attention::Message });
        let Some(Outcome { orders, began, .. }) = outcome else { return };
        self.carry_out(orders.clone(), *began, bot, brain, Input::Spoken).await;
    }

    // MARK: Asking the user

    /// Has this wait for the user's yes, under an id of its own.
    pub(super) fn set_asked(&self, bot: &str, asked: Option<Asked>) -> Option<AskId> {
        let id = AskId::fresh();
        let state = &mut *self.change();
        let proposed = match &asked {
            Some(Asked::Rules(proposal)) => {
                let rules = state.view.roster.get(&proposal.speaker).map_or(&[][..], |bot| &bot.rules);
                Some(Proposed { id, bot: proposal.speaker.clone(), question: proposal.question(rules).join(" "), skill: None })
            }
            Some(Asked::Skill(p)) => {
                Some(Proposed { id, bot: p.speaker.clone(), question: p.question(), skill: Some(p.body.clone()) })
            }
            _ => None,
        };
        let chat = state.chat(bot);
        (chat.asked, chat.proposed) = (asked.map(|what| Ask { id, what }), proposed);
        chat.stop_waiting();
        chat.asked.as_ref().map(|ask| ask.id)
    }

    /// The question, last, as the app asks it now.
    pub(super) fn question(&self, asked: &Asked) -> Vec<String> {
        asked.question(&self.rules_of(asked.speaker()))
    }

    /// A yes long after the question is probably about something else.
    pub(super) fn wait_for_answer(self: &Rc<Self>, bot: &str) {
        if self.now().chats.get(bot).is_some_and(|chat| chat.waiting_for_answer.is_some()) {
            return;
        }
        let seconds = if matches!(self.now().asked_of(bot), Some(Ask { what: Asked::Skill(_), .. })) { 600 } else { 30 };
        let (this, id) = (self.clone(), bot.to_string());
        let waiting = self.spawn(async move {
            sleep(this.setup.second * seconds).await;
            // They may be answering right now.
            while !this.seats_at(&id).iter().all(Here::is_quiet) {
                sleep(this.setup.second).await;
            }
            this.call_off(&id, "The user didn't answer.");
            this.seats_at(&id).iter().filter(|here| here.is_quiet()).for_each(Here::settle);
        });
        self.state.borrow_mut().chat(bot).waiting_for_answer = Some(waiting);
    }

    /// Takes back what this bot asked, if it did.
    pub(super) fn call_off(&self, bot: &str, reason: &str) {
        let ask = self.now().asked_of(bot).cloned();
        if let Some(ask) = ask {
            self.set_asked(bot, None);
            self.report(&ask.what, reason);
        }
    }

    pub(super) fn report(&self, asked: &Asked, reason: &str) {
        if matches!(asked, Asked::Round(_)) {
            return;
        }
        let what = asked.what(&self.rules_of(asked.speaker()));
        let why = format!("{what} wasn't carried out. {reason}");
        let to = asked.speaker().to_string();
        let order = Undelivered { to, why, can_retry: false, input: Input::Spoken };
        self.state.borrow_mut().undelivered.push(order);
    }

    // MARK: Speaking up

    /// Never talk over someone. News waits until they and the bot are done.
    pub(super) fn speak_up_when_quiet(self: &Rc<Self>) {
        let (calls, others): (Vec<_>, Vec<_>) = self.seats().into_iter().partition(|here| here.own().is_hands_free);
        calls.iter().chain(&others).filter(|here| here.is_quiet()).for_each(Here::settle);
    }
}

impl Here {
    /// Says something in the app's own words, such as the question whether to delete these bots.
    pub(super) fn ask_about(&self, asked: Asked, sentences: &[String], aloud: bool) {
        let bot = asked.speaker().to_string();
        let id = self.set_asked(&bot, Some(asked));
        self.say_about(id, &bot, sentences, aloud);
    }

    /// Says this about what the bot asked under this id.
    fn say_about(&self, id: Option<AskId>, bot: &str, sentences: &[String], aloud: bool) {
        self.change().add_line(bot, Kind::Reply, &sentences.join(" "), vec![]);
        if aloud && self.own().talks_with(bot) {
            self.change_own().asked = id;
            self.does(Doing::Speaking);
            sentences.iter().for_each(|sentence| self.say_aloud(sentence));
        }
    }

    /// What the bot they talk to asked, if these words are for that.
    fn asked_by(&self, message: &Message) -> Option<Ask> {
        self.now().asked_of(&self.current()).filter(|ask| message.is_for(ask.id)).cloned()
    }

    /// What the bot they talk to has asked since they sent or began to say something, which so can't be about it. `asked` is
    /// what they had been asked by then.
    fn asked_since(&self, asked: Option<AskId>) -> Option<(AskId, Vec<String>)> {
        let (state, bot) = (self.now(), self.current());
        let card = state.question_of(&bot).map(|asking| (asking.id, vec![asking.question.spoken()]));
        let ask = state.asked_of(&bot).map(|ask| (ask.id, self.question(&ask.what)));
        let open: Vec<_> = card.into_iter().chain(ask).collect();
        let is_known = open.iter().any(|(id, _)| asked == Some(*id));
        open.into_iter().next().filter(|_| !is_known)
    }

    /// Leaves that open, and neither takes what the user said for an answer to it nor loses it. They hear the question after
    /// that. What they type stays in the draft instead, see [`send_draft`](Self::send_draft).
    fn ask_first(&self, bot: &str, message: Message, (id, mut question): (AskId, Vec<String>)) {
        {
            let state = &mut *self.change();
            let line = state.add_line(bot, Kind::User, &message.text, vec![]);
            state.chat(bot).stop_waiting();
            state.chat(bot).spoken = Some(line);
        }
        question.insert(0, "There's something new to decide first.".into());
        let bot = bot.to_string();
        self.start_turn(&bot.clone(), Work::Thinking, async move |this| {
            this.start_reply();
            this.say_about(Some(id), &bot, &question, true);
            this.hear_out(&bot).await;
            this.finish(&bot);
            Ok(())
        });
    }

    /// Does what the user said yes to. Returns a bot and brain whose rules should be synced right away.
    fn grant(&self, asked: &Asked) -> Option<(String, Brain)> {
        match asked {
            Asked::Skill(proposal) => {
                if let Err(why) = self.save_skill(proposal) {
                    self.report(asked, &why);
                    self.problem(why);
                } else {
                    let message = proposal.saved(&self.now());
                    self.change().add_line(&proposal.speaker, Kind::Reply, &message, vec![]);
                }
                None
            }
            Asked::Round(p) => {
                self.confirm_round(p);
                None
            }
            Asked::Deletion(deletion) => {
                deletion.bots.iter().for_each(|bot| self.delete(&bot.id));
                None
            }
            Asked::Rules(proposal) => self
                .change_rules(&proposal.speaker, &proposal.change, Author::Bot(proposal.speaker_name.clone()))
                .then(|| self.rules_target(&proposal.speaker).map(|brain| (proposal.speaker.clone(), brain)))
                .flatten(),
        }
    }

    /// Takes the user's words when they answer the question, and returns whether they did.
    fn answer(&self, message: &Message) -> bool {
        let bot = self.current();
        let Some(Ask { id, what: asked }) = self.asked_by(message) else { return false };
        let answer = asked.answer(&message.text);
        if answer == deletion::Answer::Other {
            return false;
        }
        {
            let state = &mut *self.change();
            let line = state.add_line(&bot, Kind::User, &message.text, vec![]);
            state.chat(&bot).stop_waiting();
            let own = &mut *self.change_own();
            own.problem = None;
            if message.is_spoken() {
                state.chat(&bot).spoken = Some(line);
            } else {
                own.draft.clear();
            }
        }
        self.start_turn(&bot.clone(), Work::Thinking, async move |this| {
            this.start_reply();
            let is_yes = answer == deletion::Answer::Yes;
            this.say_about(Some(id), &bot, &[asked.reply(is_yes)], true);
            // They can still stop it while the bot says so.
            this.hear_out(&bot).await;
            // Another device may have answered on the card meanwhile, and the bot asked for something else.
            let is_open = this.now().asked_of(&bot).is_some_and(|ask| ask.id == id);
            if is_yes && is_open {
                this.set_asked(&bot, None);
                if let Some((id, brain)) = this.grant(&asked) {
                    this.sync_rules_now(&id, &brain).await?;
                }
            }
            this.finish(&bot);
            Ok(())
        });
        true
    }

    /// Takes the user's words as their answer when they were asked the question that's open. Returns whether they did.
    fn answer_question_in_words(&self, message: &Message) -> bool {
        let bot = self.current();
        let asking: Option<Asking> = self.now().question_of(&bot).filter(|asking| message.is_for(asking.id)).cloned();
        let Some(asking) = asking else { return false };
        {
            let state = &mut *self.change();
            let line = state.add_line(&bot, Kind::User, &message.text, vec![]);
            if message.is_spoken() {
                state.chat(&bot).spoken = Some(line);
            } else {
                self.change_own().draft.clear();
            }
        }
        self.asks(&bot);
        self.close_question(&asking, Some(&asking.question.understand(&message.text)));
        // They're done talking. Typed words may come while the bot still talks.
        if message.is_spoken() {
            self.settle()
        } else {
            self.speak_up_when_quiet()
        }
        true
    }

    /// Approve or Decline on the card in the window, which only the user can click. Once another device has answered it,
    /// this does nothing.
    pub(super) fn answer_proposal(&self, id: AskId, is_yes: bool) {
        let ask = self.now().chats.values().filter_map(|chat| chat.asked.as_ref()).find(|ask| ask.id == id).cloned();
        let Some(Ask { what: asked @ (Asked::Rules(_) | Asked::Skill(_)), .. }) = ask else { return };
        self.set_asked(asked.speaker(), None);
        self.asks(asked.speaker());
        if is_yes {
            self.change().add_line(asked.speaker(), Kind::Reply, &asked.reply(true), vec![]);
            if let Some((id, _)) = self.grant(&asked) {
                self.tell_rules(&id);
                return;
            }
        } else {
            let reply =
                if matches!(asked, Asked::Skill(_)) { "Okay, no changes." } else { "Okay, I'll leave my rules as they are." };
            self.change().add_line(asked.speaker(), Kind::Reply, reply, vec![]);
            self.report(&asked, "The user said no.");
        }
        self.speak_up_when_quiet();
    }

    fn announce(&self, bot: &str) {
        let item = self.now().news_for(bot).cloned();
        let Some((brain, item)) = self.now().brain(bot).cloned().zip(item) else { return };
        let bot = bot.to_string();
        self.notice(&bot, if item.needs_answer { Attention::Question } else { Attention::Finished });
        self.start_turn(&bot.clone(), Work::Thinking, async move |this| {
            let aloud = {
                let own = this.own();
                own.likes.speaks_up && own.talks_with(&bot) && own.mouth.is_ok()
            };
            let written = || this.state.borrow_mut().news.written(aloud, |news| *news == item);
            let ask = async |events| this.deliver(&bot, Ok(brain.clone()), item.clone(), Some(events)).await;
            let said = this.say(&bot, aloud, None, written, ask).await;
            this.remember_told_rules(&bot, &brain);
            let (outcome, _) = said?;
            this.save();
            this.see_through(this.carry_out(outcome.orders, outcome.began, &bot, &brain, Input::Spoken, aloud)).await;
            this.hear_out(&bot).await;
            this.told(&bot, true);
            this.finish(&bot);
            Ok(())
        });
    }

    fn pass_on_answer(&self, bot: &str) {
        let bot = bot.to_string();
        let (brain, answer) = {
            let state = self.now();
            let answer = state.answers.waiting().iter().find(|answer| answer.to == bot);
            let Some(next) = state.brain(&bot).cloned().zip(answer.cloned()) else { return };
            next
        };
        self.start_turn(&bot.clone(), Work::Thinking, async move |this| {
            let aloud = this.own().talks_with(&bot);
            // Its delivery starts right now, so it no longer waits. In a call it does again if they talk over the reply.
            this.state.borrow_mut().answers.written(aloud, |it| *it == answer);
            let ask = async |events| this.deliver_answer(answer, &brain, events).await;
            match this.say(&bot, aloud, None, || (), ask).await {
                Ok((outcome, _)) => {
                    this.see_through(this.carry_out(outcome.orders, outcome.began, &bot, &brain, Input::Spoken, aloud)).await;
                    this.hear_out(&bot).await;
                    this.told(&bot, true);
                    this.finish(&bot);
                    Ok(())
                }
                Err(error) => {
                    // A lasting fault would bring it up forever.
                    this.state.borrow_mut().answers.stopped(true, |answer| answer.to == bot);
                    Err(error)
                }
            }
        });
    }

    /// Tells the bot which of its orders didn't work, and carries out what it does instead.
    fn retry(&self, bot: &str) {
        let bot = bot.to_string();
        let (brain, failed) = {
            let state = &mut *self.change();
            let Some(brain) = state.brain(&bot).cloned() else { return };
            let failed = state.undelivered.extract_if(.., |order| order.to == bot && order.can_retry);
            let failed: Vec<_> = failed.collect();
            state.chat(&bot).has_retried = true;
            (brain, failed)
        };
        self.start_turn(&bot.clone(), Work::Thinking, async move |this| {
            let why: Vec<_> = failed.iter().map(|order| order.why.clone()).collect();
            let ask = async |events: mpsc::UnboundedSender<Event>| brain.report(&why, |event| _ = events.send(event)).await;
            let aloud = this.own().talks_with(&bot);
            let said = this.say(&bot, aloud, None, || (), ask).await;
            this.remember_told_rules(&bot, &brain);
            let (outcome, _) = said?;
            // It's still the same request, so images go with whatever it sends now.
            let input = failed.into_iter().next().map(|order| order.input).unwrap_or_default();
            this.see_through(this.carry_out(outcome.orders, outcome.began, &bot, &brain, input, aloud)).await;
            this.hear_out(&bot).await;
            this.finish(&bot);
            Ok(())
        });
    }
}
