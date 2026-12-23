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
use super::{Answer, Bots, Change, ORIGINAL_NAME, State, ordering::Undelivered, progress::label, rules};
use crate::view::{Attention, Phase, Picture, Proposed, Queued, Steering};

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
    /// The instructions of the skills it names with a command, and how to use them.
    skill: Option<String>,
}

impl Message {
    pub fn spoken(text: String) -> Self {
        Self { text, input: Input::Spoken, pictures: vec![], drafted_for: String::new(), contact: None, skill: None }
    }

    fn is_spoken(&self) -> bool {
        self.input == Input::Spoken
    }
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

    fn finish_segment(&mut self, answer: Option<u64>, shown: &[brain::Line], rows: &[brain::Line]) {
        let mut rows = rows.iter().enumerate().filter_map(|(i, row)| {
            let text = match shown.get(i).and_then(|line| row.text.strip_prefix(&line.text)) {
                Some(rest) => rest.trim_start(),
                None => &row.text,
            };
            (!text.is_empty()).then_some((&row.kind, text))
        });

        if let Some(line) = self.view.lines.iter_mut().find(|line| Some(line.id) == answer) {
            if let Some((kind, text)) = rows.next() {
                line.text = text.to_string();
                line.kind.clone_from(kind);
            } else {
                self.view.lines.retain(|line| Some(line.id) != answer);
            }
        }
        for (kind, text) in rows {
            self.add_line(kind.clone(), text, vec![]);
        }
    }
}

impl Bots {
    fn typed(&self, state: &State, text: &str, pictures: &[Picture], contact: &Option<Contact>) -> Result<Message> {
        let bot = state.view.roster.current();
        if !pictures.is_empty() {
            if !state.brain.as_ref().is_some_and(|brain| brain.can().images) {
                return Err(Error::new("Connect to T3 Code in Plugins to send images."));
            }
            if contact.as_ref().is_some_and(|contact| contact.thread.environment.is_some()) {
                return Err(Error::new(format!("T3 Code can only send images to threads on this {COMPUTER}.")));
            }
            // The bot gets them first, and T3 Code doesn't take them to another machine.
            if bot.home.is_some() {
                let name = &bot.name;
                return Err(Error::new(format!(
                    "T3 Code can only send images to threads on this {COMPUTER}, and {name} lives on another."
                )));
            }
        }
        let kept = self.shown.images.lock().unwrap();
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
            skill: if contact.is_none() && !text.trim().starts_with("/notion ") {
                self.chat_skill(state, text.trim())?
            } else {
                None
            },
        })
    }

    pub(super) fn steer(&self, id: &str) {
        let state = &mut *self.change();
        let view = &state.view;
        if !view.can_steer || !view.can_queue() || view.draft.steering.is_some() {
            return;
        }
        let Some(sender) = state.turn.as_ref().and_then(|turn| turn.steer.as_ref()) else { return };
        let Some(item) = view.draft.queued.iter().find(|item| item.id == id) else { return };
        if item.text.trim().starts_with("/notion ") {
            state.view.problem = Some("Send Notion requests as separate messages.".into());
            return;
        }
        match self.typed(state, &item.text, &item.images, &item.contact) {
            Ok(Message { text, input, contact, skill, .. }) => {
                #[cfg(feature = "direct")]
                let heard = text.clone();
                if state.brain.as_ref().is_some_and(|brain| brain.can_steer(&input))
                    && sender.send(Steer { id: id.into(), text, input, contact, skill }).is_ok()
                {
                    state.view.draft.steering = Some(Steering::Requested(id.into()));
                    #[cfg(feature = "direct")]
                    state.policy.lock().unwrap().heard(state.current(), heard);
                }
            }
            Err(error) => state.view.problem = Some(error.to_string()),
        }
    }

    pub(super) fn submit(self: &Rc<Self>, steer: bool) {
        let message = {
            let mut change = self.change();
            let state = &mut *change;
            let view = &state.view;
            if state.brain.is_none()
                || view.glance.is_some()
                || !view.draft.can_send()
                || !(view.can_submit() || view.can_queue())
            {
                return;
            }
            let message = match self.typed(state, &view.draft.text, &view.draft.images, &view.contact) {
                Ok(message) => message,
                Err(error) => {
                    state.view.problem = Some(error.to_string());
                    return;
                }
            };
            // An answer to the bot's question needn't wait for it to finish talking.
            let answers = state.is_asking() && message.pictures.is_empty();
            let view = &mut state.view;
            if (view.can_queue() || steer) && !answers {
                let id = uuid::Uuid::new_v4().to_string();
                // It goes before the ones that were stopped, as it does once the chat is there.
                let resumes = view.phase == Phase::Opening && mem::take(&mut view.draft.is_paused);
                let at = if resumes { 0 } else { view.draft.queued.len() };
                view.draft.queued.insert(
                    at,
                    Queued {
                        id: id.clone(),
                        text: std::mem::take(&mut view.draft.text),
                        images: message.pictures,
                        contact: message.contact,
                    },
                );
                view.draft.clear();
                if steer {
                    drop(change);
                    self.steer(&id);
                    self.speak_up_when_quiet();
                }
                return;
            }
            view.draft.is_sending = true;
            if state.asked.is_none() {
                view.draft.is_paused = false;
            }
            message
        };
        self.reply(message);
    }

    pub(super) fn resume_queue(self: &Rc<Self>) {
        {
            let state = &mut *self.change();
            if state.asked.is_some() || state.view.glance.is_some() || !state.view.draft.is_paused {
                return;
            }
            state.view.draft.is_paused = false;
        }
        self.speak_up_when_quiet();
    }

    fn send_next(self: &Rc<Self>) {
        let message = {
            let state = &mut *self.change();
            let draft = &state.view.draft;
            let Some(next) = draft.queued.first() else { return };
            // What waited from before the question would count as the answer.
            if draft.is_paused || state.brain.is_none() || state.is_asking() {
                return;
            }
            let message = match self.typed(state, &next.text, &next.images, &next.contact) {
                Ok(message) => message,
                Err(error) => {
                    state.view.problem = Some(error.to_string());
                    state.view.draft.pause_queue();
                    return;
                }
            };
            let draft = &mut state.view.draft;
            draft.pending = Some(draft.queued.remove(0));
            message
        };
        self.reply(message);
    }

    pub(super) fn reply(self: &Rc<Self>, mut message: Message) {
        if message.is_spoken() {
            message.text = self.tag(&message.text);
        }
        if self.answer_question_in_words(&message) || self.answer(&message) {
            return;
        }
        let declined = matches!(self.now().asked, Some(Asked::Round(_) | Asked::Skill(_)))
            && message.text.trim().trim_end_matches(['.', '!']).eq_ignore_ascii_case("no");
        self.call_off("The user didn't say yes.");
        if declined {
            let mut state = self.change();
            state.add_line(Kind::User, &message.text, vec![]);
            state.add_line(Kind::Reply, "Okay, no changes.", vec![]);
            if !message.is_spoken() {
                state.view.draft.clear();
            }
            drop(state);
            self.settle();
            return;
        }
        if (message.is_spoken()
            || (message.pictures.is_empty() && message.contact.is_none() && message.drafted_for == self.now().current()))
            && self.round_request(&message.text, message.is_spoken())
        {
            return;
        }
        {
            let view = &mut self.change().view;
            (view.phase, view.problem) = (Phase::Thinking, None);
        }
        if message.is_spoken() {
            (self.tell)(Change::Heard);
        }
        self.start_turn(async move |this| {
            let result = this.converse(&mut message).await;
            #[cfg(feature = "direct")]
            this.dropped_notion();
            if let Err(error) = result {
                let current = this.now().current().to_string();
                let error = this.explain(&current, error);
                if message.is_spoken() {
                    return Err(error);
                }
                let state = &mut *this.change();
                if let Some(draft) = state.draft_of(&message.drafted_for) {
                    draft.is_sending = false;
                    draft.pause_queue();
                }
                state.view.problem = Some(error.to_string());
            } else {
                this.finish_talking().await;
                if matches!(result, Ok(Some(Ending::Finished))) && this.rotate() {
                    return Ok(());
                }
            }
            this.settle();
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

    async fn converse(self: &Rc<Self>, message: &mut Message) -> Result<Option<Ending>> {
        // They answered before the last bot had put them through.
        let next = {
            let state = self.now();
            state.put_through.clone().filter(|id| id != state.current() && state.view.roster.get(id).is_some())
        };
        if let Some(id) = next {
            let brain = self.choose(&id)?;
            self.recall(&id, &brain).await;
        }
        let (brain, speaker, voice, others, team, waiting, contact, overview, undelivered, interruption) = {
            let state = &mut *self.state.borrow_mut();
            (state.exchanges, state.has_retried) = (0, false);
            state.view.roster.current_mut().last_activity_at = Some(jiff::Timestamp::now().as_millisecond());
            let speaker = state.view.roster.current().clone();
            // So "a bit faster" goes on from where it is.
            let voice = match state.view.speed_of(&speaker) {
                Speed::NORMAL => speaker.voice.clone(),
                speed => format!("{}, at {speed}× speed", speaker.voice),
            };
            let others: Vec<Profile> = state.view.roster.others().into_iter().cloned().collect();
            let team = state.view.roster.team_of(&speaker.id);
            let waiting = state.view.waiting(&speaker.id);
            let failed = state.undelivered.extract_if(.., |order| order.to == speaker.id);
            let failed: Vec<String> = failed.map(|order| order.why).collect();
            let brain = state.brain.clone().ok_or_else(|| Error::new("That bot is gone."))?;
            let interruption = state.interruption.take();
            if message.is_spoken() {
                if interruption == Some(Interruption::StillTalking)
                    && state.view.lines.last().is_some_and(|line| line.kind == Kind::User)
                    && let Some(before) = state.view.lines.pop()
                {
                    message.text = format!("{} {}", before.text, message.text);
                }
                state.spoken = Some(state.add_line(Kind::User, &message.text, vec![]));
                // After a long break they've likely forgotten whom they were talking to.
                if self.has_passed(state.last_passed_on, 15 * 60) {
                    state.view.contact = None;
                }
            }
            let contact = if message.is_spoken() { state.view.contact.clone() } else { message.contact.clone() };
            if contact.is_none() && (message.is_spoken() || speaker.id != message.drafted_for) {
                message.skill = self.chat_skill(state, &message.text)?;
            }
            let overview = state.overview.clone();
            (brain, speaker, voice, others, team, waiting, contact, overview, failed, interruption)
        };
        self.changed.notify_one();
        self.save();
        #[cfg(feature = "direct")]
        self.now().policy.lock().unwrap().heard(&speaker.id, message.text.clone());
        let message = &*message;
        let aloud = self.now().view.is_hands_free;
        let Message { text, input, skill, .. } = message;
        let local = contact.is_none() && speaker.home.is_none() && (message.is_spoken() || message.drafted_for == speaker.id);
        #[cfg(feature = "direct")]
        let retry = message.is_spoken() && text.trim_end_matches(['.', '!']).eq_ignore_ascii_case("retry notion")
            || text.trim().eq_ignore_ascii_case("/notion retry");
        #[cfg(feature = "direct")]
        let original = if retry || text.starts_with("/notion ") {
            if !local {
                return Err(Error::new("Ask a local bot directly for Notion access, outside a thread."));
            }
            let request = if retry {
                match self.change().notion_request.take() {
                    Some(Request::Dropped(request)) => Some(request),
                    _ => None,
                }
            } else {
                text.strip_prefix("/notion ").map(|ask| Retry::Order(ask.to_owned()))
            };
            if !message.is_spoken() && !matches!(request, Some(Retry::Voice(_))) {
                let state = &mut *self.change();
                state.add_line(Kind::User, text, message.pictures.clone());
                if state.view.draft.pending.take().is_none() {
                    state.view.draft.clear();
                }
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
            self.change().notion_request = Some(Request::Pending(Retry::Voice(original.as_ref().unwrap_or(text).clone())));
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
            if self.now().view.draft.pending.is_some() {
                Self::check_queue(&brain).await?;
            }
            let (send, mut steers) = mpsc::unbounded_channel();
            if let Some(turn) = &mut self.change().turn {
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
        let said = self.say(aloud, Some(message), || (), ask).await;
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
            self.change().notion_request.take();
            if self.now().current() != speaker.id {
                return Ok(None);
            }
            if !local {
                self.change().view.problem = Some("Ask a local bot directly for Notion access, outside a thread.".into());
            } else if let [Order::Notion(ask)] = outcome.orders.as_slice()
                && outcome.ending == Ending::Finished
            {
                #[cfg(feature = "direct")]
                self.ask_notion(&speaker.id, ask, aloud).await;
                #[cfg(not(feature = "direct"))]
                {
                    _ = ask;
                    self.change().view.problem = Some("This build doesn't include the Notion reader.".into());
                }
            } else {
                self.change().view.problem = Some("Ask for one Notion action at a time.".into());
            }
            return Ok(None);
        }
        #[cfg(feature = "direct")]
        self.dropped_notion();
        #[cfg(feature = "direct")]
        if retry {
            return Ok(None);
        }
        // Bots rarely say (back), so one that answers for itself has the user back. They may have picked another
        // thread while it was thinking.
        if outcome.is_for_bot() {
            let thread = contact.map(|contact| contact.thread);
            self.change().view.contact.take_if(|now| Some(&now.thread) == thread.as_ref());
        }
        // Cutting in on the bot now must not stop a message half way.
        self.see_through(self.carry_out(outcome.orders, outcome.began, &speaker.id, &brain, delivered, aloud)).await;
        self.wake(&speaker.id, &brain).await?;
        Ok((local && self.now().current() == speaker.id).then_some(outcome.ending))
    }

    /// Shows and speaks each sentence of the brain's reply as soon as it is written. `unasked` is for what the user didn't just
    /// ask about, and runs once they've been told.
    async fn say(
        &self, aloud: bool, message: Option<&Message>, unasked: impl FnOnce(),
        ask: impl AsyncFnOnce(mpsc::UnboundedSender<Event>) -> Result<Outcome>,
    ) -> Result<(Outcome, Input)> {
        // The user may move on to another bot while this one answers.
        let speaker = self.now().current().to_string();
        let (feed, mut events) = mpsc::unbounded_channel();
        let mut unasked = Some(unasked);
        let mut tell = || {
            if let Some(unasked) = unasked.take() {
                unasked();
            }
        };
        if let Ok(mouth) = &self.now().mouth {
            mouth.start_reply();
        }
        let show = async {
            let mut answer = None;
            let mut announced = false;
            let mut warned = false;
            let mut shown = vec![];
            let mut delivered = message.map(|message| message.input.clone()).unwrap_or_default();
            // They already know they were heard, so only speak up about a wait that's truly long.
            let mut long_wait = pin!(sleep(self.setup.second * 6));
            let mut is_waiting = aloud && message.is_some();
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
                if let Some(turn) = &mut self.state.borrow_mut().turn {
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
                                bot: speaker.clone(),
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
                            if aloud {
                                self.say_aloud("I need your answer in GucciBot.");
                            }
                            self.notice(&speaker, Attention::Question);
                        }
                        self.change().view.provider_question = card;
                    }
                    Event::Following(thread, run) => {
                        if let Some(turn) = &mut self.change().turn {
                            turn.following = Some((thread, run));
                        }
                    }
                    Event::CanSteer(can) => self.change().view.can_steer = can,
                    Event::SteerQueued(id) => {
                        let draft = &mut self.change().view.draft;
                        draft.steering.take_if(|pending| pending.id() == id);
                    }
                    Event::Steering(id) => {
                        let draft = &mut self.change().view.draft;
                        draft.steering = Some(Steering::Sending(id));
                    }
                    Event::SteerFailed(id, error) => {
                        let draft = &mut self.change().view.draft;
                        if draft.steering.take_if(|pending| pending.id() == id).is_some() {
                            draft.remove_queued(&id);
                            draft.problem = Some(format!("The message may have arrived. Check before sending it again. {error}"));
                        }
                    }
                    Event::Steered(id, rows, input) => {
                        delivered = Input::Typed([delivered.images(), input.images()].concat());
                        let state = &mut *self.change();
                        let draft = &mut state.view.draft;
                        draft.steering = None;
                        if let Some(item) = draft.remove_queued(&id) {
                            state.finish_segment(answer.take(), &shown, &rows);
                            shown = rows;
                            state.add_line(Kind::User, item.text.trim(), item.images);
                        }
                    }
                    Event::Submitted => {
                        let Some(message) = message else { continue };
                        let state = &mut *self.change();
                        state.add_line(Kind::User, &message.text, message.pictures.clone());
                        if let Some(draft) = state.draft_of(&message.drafted_for)
                            && draft.pending.take().is_none()
                        {
                            draft.clear();
                        }
                    }
                    Event::Sentence(sentence) if message.is_some() && sentence.starts_with(NOT_FOR_ME) => {
                        if message.is_some_and(Message::is_spoken) {
                            let state = &mut *self.change();
                            let said = state.spoken;
                            state.view.lines.retain(|line| Some(line.id) != said);
                        }
                        break;
                    }
                    Event::Preview(text) => {
                        let state = &mut *self.change();
                        if text.is_empty() {
                            state.view.lines.retain(|line| Some(line.id) != answer);
                            answer = None;
                        } else if let Some(line) = state.view.lines.iter_mut().find(|line| Some(line.id) == answer) {
                            line.text = text;
                        } else {
                            answer = Some(state.add_line(Kind::Reply, &text, vec![]));
                        }
                    }
                    Event::Sentence(sentence) => {
                        tell();
                        if aloud {
                            self.change().view.phase = Phase::Speaking;
                            self.say_aloud(&sentence);
                        }
                    }
                    Event::Activity(steps) => {
                        let current = label(&steps);
                        let announce = aloud && self.now().view.provider_question.is_none();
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
                        state.view.current_step = current;
                        state.show_steps(&speaker, steps);
                    }
                    Event::PassingOn => {}
                    Event::Asking => {
                        if aloud {
                            self.say_aloud("I need your OK in GucciBot's window before I can carry on.");
                        }
                        self.notice(&speaker, Attention::Question);
                    }
                }
            }
            (answer, shown, delivered)
        };
        let (outcome, (answer, shown, delivered)) = tokio::join!(ask(feed), show);
        {
            let view = &mut self.change().view;
            view.current_step = None;
            view.provider_question = None;
        }
        if let Some(turn) = &mut self.change().turn {
            turn.following = None;
            turn.is_typing = false;
        }
        if message.is_some() {
            let view = &mut self.change().view;
            view.can_steer = false;
            view.draft.finish_steering();
        }
        let outcome = outcome?;
        let wrote = !outcome.display.is_empty();
        if self.now().current() == speaker {
            let state = &mut *self.change();
            state.finish_segment(answer, &shown, &outcome.display);
        }
        match outcome.ending {
            Ending::Finished | Ending::Working => {}
            Ending::Asking => {
                self.change().view.draft.pause_queue();
                let request = "I need your answer in T3 Code before I can carry on.";
                if aloud { self.say_aloud(request) } else { self.change().view.problem = Some(request.into()) }
            }
            Ending::Stopped => {
                let place = if self.now().is_direct() { "" } else { " Its thread in T3 Code says why." };
                return Err(Error::new(format!("The brain stopped before it finished.{place}")));
            }
        }
        if outcome.ending == Ending::Asking {
            self.notice(&speaker, Attention::Question);
        } else if wrote {
            self.notice(&speaker, Attention::Message);
        }
        self.save_reply(&speaker);
        tell();
        Ok((outcome, delivered))
    }

    // MARK: Stopping

    pub(super) fn stop(self: &Rc<Self>) {
        if self.now().brain.is_none() {
            return;
        }
        #[cfg(feature = "direct")]
        {
            let state = self.now();
            if state.is_direct()
                && let (Some(direct), Some(thread)) = (&state.direct, state.brain.as_ref().and_then(|brain| brain.thread()))
            {
                direct.interrupt(&thread.id);
            }
        }
        let following = self.change().turn.as_mut().and_then(|turn| turn.following.take());
        if let Some((thread, run)) = following {
            let state = self.now();
            if !state.is_direct()
                && let Some(connection) = state.connection()
            {
                let this = self.clone();
                let bot = state.current().to_string();
                self.spawn(async move {
                    if connection.interrupt(&thread, &run).await.is_err() && this.now().current() == bot {
                        this.change().view.problem =
                            Some("Stopped here. Check T3 Code to see if the run is still active.".into());
                    }
                });
            }
        }
        // They asked for quiet and can read it, so don't start over.
        self.told_everything();
        self.cut_in(false);
        self.save_reply(self.now().current());
        {
            // Whatever comes next is a new thought.
            let state = &mut *self.state.borrow_mut();
            if state.interruption == Some(Interruption::StillTalking) {
                state.interruption = Some(Interruption::TalkedOver { heard: String::new() });
            }
        }
        self.settle();
    }

    pub(super) fn interrupt(&self) {
        if self.now().view.is_dictating() {
            self.discard_dictation();
        }
        self.stop_turn();
        {
            let state = &mut *self.change();
            state.view.provider_question = None;
            if state.view.current_step.take().is_some()
                && let Some(steps) = state.view.lines.iter_mut().rev().find_map(|line| match &mut line.kind {
                    Kind::Activity(steps) => Some(steps),
                    _ => None,
                })
            {
                for step in steps.iter_mut().filter(|s| s.status == Status::Running) {
                    step.status = Status::Stopped;
                }
            }
        }
        let mouth = self.now().mouth.clone().ok();
        // Until the bot is done talking, they may not know what they'd be saying yes to.
        let is_busy = matches!(self.now().view.phase, Phase::Thinking | Phase::Speaking);
        if is_busy || mouth.as_ref().is_some_and(|mouth| mouth.is_talking()) {
            self.call_off("The user cut in.");
        }
        // News or an answer they talked over before it made a sound comes up again later. Until the bot speaks, all they
        // can have heard is what it was doing.
        let is_speaking = self.now().view.phase == Phase::Speaking;
        self.told(is_speaking && !self.heard_of_reply().is_empty());
        if self.now().call.is_none() {
            self.close_microphone();
        }
        if let Some(mouth) = mouth {
            mouth.stop();
        }
        let state = &mut *self.change();
        state.view.is_hearing_speech = false;
        state.view.can_steer = false;
        state.view.draft.pause_queue();
        state.all_drafts().for_each(|draft| draft.is_sending = false);
    }

    fn told(&self, heard: bool) {
        let state = &mut *self.state.borrow_mut();
        state.news.stopped(heard);
        state.answers.stopped(heard);
    }

    pub(super) fn told_everything(&self) {
        self.told(true);
    }

    /// Nothing is going on: wait for the user, or bring up what has been waiting for them.
    pub(super) fn settle(self: &Rc<Self>) {
        self.pass_on_news();
        {
            let state = &mut *self.change();
            state.view.is_hearing_speech = false;
            state.view.phase = if state.call.is_some() { Phase::Listening } else { Phase::Ready };
            let current = state.current().to_string();
            state.show_progress_of(&current);
        }
        let glanced = {
            let view = &mut self.change().view;
            view.glance.take_if(|_| !view.is_hands_free)
        };
        if let Some(glance) = glanced {
            // The call is over, so from now on they talk to the bot they see. Why it ended is still news.
            let problem = self.now().view.problem.clone();
            self.switch_to(&glance.bot);
            self.change().view.problem = problem;
            return;
        }
        // Anything else said now could make their yes mean something else.
        if self.now().asked.is_some() {
            self.change().view.draft.pause_queue();
            return self.wait_for_answer();
        }
        let next = self.change().put_through.take();
        if let Some(id) = next
            && self.now().view.roster.get(&id).is_some_and(|_| id != self.now().current())
        {
            return self.switch_to(&id);
        }
        let (can_retry, has_answer, has_news) = {
            let state = self.now();
            let is_failed = |order: &Undelivered| order.to == state.current() && order.can_retry;
            (
                !state.has_retried && state.undelivered.iter().any(is_failed),
                // One at a time, so the chat shows the reply to each.
                !state.is_delivering(state.current())
                    && state.answers.waiting().iter().any(|answer| answer.to == state.current()),
                state.news_for(state.current()).is_some(),
            )
        };
        if can_retry {
            self.retry();
        } else if has_answer {
            self.pass_on_answer();
        } else if has_news {
            self.announce();
        } else if !self.mention_news() {
            self.send_next();
        }
    }

    // MARK: Asking the user

    pub(super) fn set_asked(&self, asked: Option<Asked>) {
        let state = &mut *self.change();
        state.view.proposed = match &asked {
            Some(Asked::Rules(proposal)) => {
                let rules = state.view.roster.get(&proposal.speaker).map_or(&[][..], |bot| &bot.rules);
                Some(Proposed { bot: proposal.speaker.clone(), question: proposal.question(rules).join(" "), skill: None })
            }
            Some(Asked::Skill(p)) => {
                Some(Proposed { bot: p.speaker.clone(), question: p.question(), skill: Some(p.body.clone()) })
            }
            _ => None,
        };
        state.asked = asked;
        if let Some(waiting) = state.waiting_for_answer.take() {
            waiting.abort();
        }
    }

    /// Says something in the app's own words, such as the question whether to delete these bots.
    pub(super) fn ask_about(&self, asked: Asked, sentences: &[String], aloud: bool) {
        self.set_asked(Some(asked));
        self.change().add_line(Kind::Reply, &sentences.join(" "), vec![]);
        if aloud {
            self.change().view.phase = Phase::Speaking;
            sentences.iter().for_each(|sentence| self.say_aloud(sentence));
        }
    }

    /// The question, last, as the app asks it now.
    pub(super) fn question(&self, asked: &Asked) -> Vec<String> {
        asked.question(&self.rules_of(asked.speaker()))
    }

    /// A yes long after the question is probably about something else.
    pub(super) fn wait_for_answer(self: &Rc<Self>) {
        if self.now().waiting_for_answer.is_some() {
            return;
        }
        let seconds = if matches!(self.now().asked, Some(Asked::Skill(_))) { 600 } else { 30 };
        let this = self.clone();
        let waiting = self.spawn(async move {
            sleep(this.setup.second * seconds).await;
            // They may be answering right now.
            while !this.is_quiet() {
                sleep(this.setup.second).await;
            }
            this.call_off("The user didn't answer.");
            this.settle();
        });
        self.state.borrow_mut().waiting_for_answer = Some(waiting);
    }

    pub(super) fn call_off(&self, reason: &str) {
        let asked = self.now().asked.clone();
        if let Some(asked) = asked {
            self.set_asked(None);
            self.report(&asked, reason);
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

    /// Does what the user said yes to. Returns a bot and brain whose rules should be synced right away.
    fn grant(self: &Rc<Self>, asked: &Asked) -> Option<(String, Brain)> {
        match asked {
            Asked::Skill(proposal) => {
                if let Err(why) = self.save_skill(proposal) {
                    self.report(asked, &why);
                    self.change().view.problem = Some(why);
                } else {
                    let message = proposal.saved(&self.now());
                    self.change().add_line(Kind::Reply, &message, vec![]);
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
    fn answer(self: &Rc<Self>, message: &Message) -> bool {
        let asked = {
            let state = self.now();
            state.asked.clone().filter(|asked| asked.speaker() == state.current() && message.pictures.is_empty())
        };
        let Some(asked) = asked else { return false };
        let answer = asked.answer(&message.text);
        if answer == deletion::Answer::Other {
            return false;
        }
        let aloud = {
            let state = &mut *self.change();
            (state.view.phase, state.view.problem) = (Phase::Thinking, None);
            let line = state.add_line(Kind::User, &message.text, vec![]);
            if message.is_spoken() {
                state.spoken = Some(line);
            } else {
                state.view.draft.clear();
            }
            state.view.is_hands_free
        };
        self.start_turn(async move |this| {
            if let Ok(mouth) = &this.now().mouth {
                mouth.start_reply();
            }
            let is_yes = answer == deletion::Answer::Yes;
            this.ask_about(asked.clone(), &[asked.reply(is_yes)], aloud);
            // They can still stop it while the bot says so.
            this.finish_talking().await;
            if is_yes {
                this.set_asked(None);
                if let Some((id, brain)) = this.grant(&asked) {
                    this.sync_rules_now(&id, &brain).await?;
                }
            }
            this.settle();
            Ok(())
        });
        true
    }

    /// Takes the user's words as their answer when the bot they talk to has a question open. Returns whether they did.
    fn answer_question_in_words(self: &Rc<Self>, message: &Message) -> bool {
        let asking = {
            let state = self.now();
            state.view.question.clone().filter(|_| state.is_asking() && message.pictures.is_empty())
        };
        let Some(asking) = asking else { return false };
        {
            let state = &mut *self.change();
            let line = state.add_line(Kind::User, &message.text, vec![]);
            if message.is_spoken() {
                state.spoken = Some(line);
            } else {
                state.view.draft.clear();
            }
        }
        self.close_question(&asking, Some(&asking.question.understand(&message.text)));
        // They're done talking. Typed words may come while the bot still talks.
        if message.is_spoken() {
            self.settle()
        } else {
            self.speak_up_when_quiet()
        }
        true
    }

    /// Approve or Decline on the card in the window, which only the user can click.
    pub(super) fn answer_proposal(self: &Rc<Self>, is_yes: bool) {
        let Some(asked @ (Asked::Rules(_) | Asked::Skill(_))) = self.now().asked.clone() else { return };
        self.set_asked(None);
        if is_yes {
            self.change().add_line(Kind::Reply, &asked.reply(true), vec![]);
            if let Some((id, _)) = self.grant(&asked) {
                self.tell_rules(&id);
                return;
            }
        } else {
            let reply =
                if matches!(asked, Asked::Skill(_)) { "Okay, no changes." } else { "Okay, I'll leave my rules as they are." };
            self.change().add_line(Kind::Reply, reply, vec![]);
            self.report(&asked, "The user said no.");
        }
        self.speak_up_when_quiet();
    }

    // MARK: Speaking up

    /// Whether neither the user nor the bot is doing anything.
    pub(super) fn is_quiet(&self) -> bool {
        let state = self.now();
        let is_on_the_line = state.view.phase == Phase::Listening && state.call.is_some();
        state.view.phase == Phase::Ready || is_on_the_line && !state.view.is_hearing_speech
    }

    /// Never talk over someone. News waits until they and the bot are done.
    pub(super) fn speak_up_when_quiet(self: &Rc<Self>) {
        if self.is_quiet() {
            self.settle();
        }
    }

    fn announce(self: &Rc<Self>) {
        let current = self.now().current().to_string();
        let item = self.now().news_for(&current).cloned();
        let Some((brain, item)) = self.now().brain.clone().zip(item) else { return };
        self.change().view.phase = Phase::Thinking;
        self.notice(&current, if item.needs_answer { Attention::Question } else { Attention::Finished });
        self.start_turn(async move |this| {
            let aloud = {
                let state = this.now();
                state.view.speaks_up && state.view.is_hands_free && state.mouth.is_ok()
            };
            let written = || this.state.borrow_mut().news.written(aloud, |news| *news == item);
            let ask = async |events| this.deliver(&current, Ok(brain.clone()), item.clone(), Some(events)).await;
            let said = this.say(aloud, None, written, ask).await;
            this.remember_told_rules(&current, &brain);
            let (outcome, _) = said?;
            this.save();
            this.see_through(this.carry_out(outcome.orders, outcome.began, &current, &brain, Input::Spoken, aloud)).await;
            this.finish_talking().await;
            this.told_everything();
            this.settle();
            Ok(())
        });
    }

    fn pass_on_answer(self: &Rc<Self>) {
        let (brain, answer) = {
            let state = self.now();
            let answer = state.answers.waiting().iter().find(|answer| answer.to == state.current());
            let Some(next) = state.brain.clone().zip(answer.cloned()) else { return };
            next
        };
        self.change().view.phase = Phase::Thinking;
        self.start_turn(async move |this| {
            let speaker = answer.to.clone();
            let aloud = this.now().view.is_hands_free;
            // Its delivery starts right now, so it no longer waits. In a call it does again if they talk over the reply.
            this.state.borrow_mut().answers.written(aloud, |it| *it == answer);
            let ask = async |events| this.deliver_answer(answer, &brain, events).await;
            match this.say(aloud, None, || (), ask).await {
                Ok((outcome, _)) => {
                    this.see_through(this.carry_out(outcome.orders, outcome.began, &speaker, &brain, Input::Spoken, aloud)).await;
                    this.finish_talking().await;
                    this.told_everything();
                    this.settle();
                    Ok(())
                }
                Err(error) => {
                    // A lasting fault would bring it up forever.
                    this.state.borrow_mut().answers.stopped(true);
                    Err(error)
                }
            }
        });
    }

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
        self.carry_out(orders.clone(), *began, bot, brain, Input::Spoken, false).await;
    }

    /// Tells the bot which of its orders didn't work, and carries out what it does instead.
    fn retry(self: &Rc<Self>) {
        let (speaker, brain, failed) = {
            let state = &mut *self.change();
            let Some(brain) = state.brain.clone() else { return };
            let speaker = state.current().to_string();
            let failed = state.undelivered.extract_if(.., |order| order.to == speaker && order.can_retry);
            let failed: Vec<_> = failed.collect();
            (state.has_retried, state.view.phase) = (true, Phase::Thinking);
            (speaker, brain, failed)
        };
        self.start_turn(async move |this| {
            let why: Vec<_> = failed.iter().map(|order| order.why.clone()).collect();
            let ask = async |events: mpsc::UnboundedSender<Event>| brain.report(&why, |event| _ = events.send(event)).await;
            let aloud = this.now().view.is_hands_free;
            let said = this.say(aloud, None, || (), ask).await;
            this.remember_told_rules(&speaker, &brain);
            let (outcome, _) = said?;
            // It's still the same request, so images go with whatever it sends now.
            let input = failed.into_iter().next().map(|order| order.input).unwrap_or_default();
            this.see_through(this.carry_out(outcome.orders, outcome.began, &speaker, &brain, input, aloud)).await;
            this.finish_talking().await;
            this.settle();
            Ok(())
        });
    }
}
