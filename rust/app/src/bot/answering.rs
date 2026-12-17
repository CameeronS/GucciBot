//! The user's words, the bot's answers, and whatever it brings up by itself.

use std::{rc::Rc, time::Duration};

use t3bot_core::{
    Error, Result,
    brain::{Context, Event, Input, Interruption, NOT_FOR_ME, Outcome},
    deletion::{self, Deletion},
    place::COMPUTER,
    roster::Profile,
};
use tokio::{sync::mpsc, time::sleep};

use super::{Bots, ORIGINAL_NAME, ordering::Undelivered};
use crate::view::{Phase, Picture};

/// How long an answer waits for the latest from the machines.
const PATIENCE: Duration = Duration::from_millis(400);

/// What the user typed.
struct Message {
    text: String,
    input: Input,
    /// The same images, for the screen.
    pictures: Vec<Picture>,
    /// The bot whose draft it was.
    drafted_for: String,
}

impl Bots {
    pub(super) fn submit(self: &Rc<Self>) {
        let message = {
            let state = &mut *self.change();
            let (bot, view) = (state.current().to_string(), &mut state.view);
            if !view.can_submit() || !view.draft.can_send() || state.brain.is_none() {
                return;
            }
            if !view.draft.images.is_empty() {
                if !view.is_connected {
                    view.problem = Some("Connect to T3 Code in Settings to send images.".into());
                    return;
                }
                if view.contact.as_ref().is_some_and(|contact| contact.thread.environment.is_some()) {
                    view.problem = Some(format!("T3 Code can only send images to threads on this {COMPUTER}."));
                    return;
                }
            }
            view.draft.is_sending = true;
            let pictures = view.draft.images.clone();
            let kept = self.shown.images.lock().unwrap();
            let images = pictures.iter().filter_map(|picture| kept.get(&picture.id).cloned()).collect();
            Message { text: view.draft.text.trim().into(), input: Input::Typed(images), pictures, drafted_for: bot }
        };
        self.reply(message);
    }

    fn reply(self: &Rc<Self>, message: Message) {
        if self.answer(&message) {
            return;
        }
        self.call_off_deletion("The user didn't say yes.");
        {
            let view = &mut self.change().view;
            (view.phase, view.problem) = (Phase::Thinking, None);
        }
        self.start_turn(async move |this| {
            let result = this.converse(&message).await;
            if let Err(error) = result {
                let state = &mut *this.change();
                if let Some(draft) = state.draft_of(&message.drafted_for) {
                    draft.is_sending = false;
                }
                state.view.problem = Some(error.to_string());
            }
            this.settle();
            Ok(())
        });
    }

    async fn converse(self: &Rc<Self>, message: &Message) -> Result<()> {
        // They answered before the last bot had put them through.
        let next = {
            let state = self.now();
            state.put_through.clone().filter(|id| id != state.current() && state.view.roster.get(id).is_some())
        };
        if let Some(id) = next {
            let brain = self.choose(&id)?;
            self.recall(&id, &brain).await;
        }
        let (brain, speaker, others, contact, overview, undelivered, interruption) = {
            let state = &mut *self.state.borrow_mut();
            (state.exchanges, state.has_retried) = (0, false);
            let speaker = state.view.roster.current().clone();
            let others: Vec<Profile> = state.view.roster.others().into_iter().cloned().collect();
            let failed = state.undelivered.extract_if(.., |order| order.to == speaker.id);
            let failed: Vec<String> = failed.map(|order| order.why).collect();
            let brain = state.brain.clone().ok_or_else(|| Error::new("That bot is gone."))?;
            let (contact, overview) = (state.view.contact.clone(), state.overview.clone());
            (brain, speaker, others, contact, overview, failed, state.interruption.take())
        };
        let Message { text, input, .. } = message;
        let ask = async |events: mpsc::UnboundedSender<Event>| {
            let report = match &overview {
                Some(overview) => overview.report(PATIENCE).await,
                None => None,
            };
            let others: Vec<&Profile> = others.iter().collect();
            let context = Context {
                overview: None,
                talking_to: contact.as_ref(),
                name: Some(speaker.name.as_str()).filter(|name| *name != ORIGINAL_NAME),
                voice: Some(&speaker.voice),
                others: &others,
                undelivered: &undelivered,
                interruption,
            };
            let informed = Context { overview: report.as_ref(), ..context.clone() };
            match brain.ask(text, input, informed, |event| _ = events.send(event)).await {
                Err(Error::SignedOut) => {
                    self.sign_out();
                    if !input.images().is_empty() {
                        return Err(Error::new("Reconnect to T3 Code in Settings to send images."));
                    }
                    brain.ask(text, input, context, |event| _ = events.send(event)).await
                }
                outcome => outcome,
            }
        };
        let outcome = self.say(Some(message), || (), ask).await?;
        // Bots rarely say (back), so one that answers for itself has the user back. They may have picked another
        // thread while it was thinking.
        if outcome.is_for_bot() {
            let thread = contact.map(|contact| contact.thread);
            self.change().view.contact.take_if(|now| Some(&now.thread) == thread.as_ref());
        }
        // Cutting in on the bot now must not stop a message half way.
        self.see_through(self.carry_out(outcome.orders, &speaker.id, &brain, input.clone())).await;
        self.wake(&speaker.id, &brain).await
    }

    /// Shows each sentence of the brain's reply as soon as it is written. `unasked` is for what the user didn't just
    /// ask about, and runs once they've been told.
    async fn say(
        &self, message: Option<&Message>, unasked: impl FnOnce(),
        ask: impl AsyncFnOnce(mpsc::UnboundedSender<Event>) -> Result<Outcome>,
    ) -> Result<Outcome> {
        let (feed, mut events) = mpsc::unbounded_channel();
        let mut unasked = Some(unasked);
        let mut tell = || {
            if let Some(unasked) = unasked.take() {
                unasked();
            }
        };
        let show = async {
            let mut answer = None;
            while let Some(event) = events.recv().await {
                match event {
                    Event::Submitted => {
                        let Some(message) = message else { continue };
                        let state = &mut *self.change();
                        state.add_line(true, &message.text, message.pictures.clone());
                        if let Some(draft) = state.draft_of(&message.drafted_for) {
                            draft.clear();
                        }
                    }
                    Event::Sentence(sentence) if message.is_some() && sentence.starts_with(NOT_FOR_ME) => break,
                    Event::Sentence(sentence) => {
                        {
                            let state = &mut *self.change();
                            match state.view.lines.iter_mut().find(|line| Some(line.id) == answer) {
                                Some(line) => line.text += &format!(" {sentence}"),
                                None => answer = Some(state.add_line(false, &sentence, vec![])),
                            }
                        }
                        // It's out now, so being interrupted doesn't bring it up again.
                        tell();
                    }
                    Event::PassingOn => {}
                }
            }
        };
        let (outcome, ()) = tokio::join!(ask(feed), show);
        let outcome = outcome?;
        match outcome.status.as_str() {
            "completed" => {}
            "waiting" => {
                self.change().view.problem = Some("I need your answer in T3 Code before I can carry on.".into());
            }
            _ => return Err(Error::new("The brain stopped before it finished. Its thread in T3 Code says why.")),
        }
        tell();
        Ok(outcome)
    }

    // MARK: Stopping

    pub(super) fn stop(self: &Rc<Self>) {
        if self.now().brain.is_none() {
            return;
        }
        if self.now().view.phase == Phase::Thinking {
            // Nothing is read aloud yet, so nothing was heard.
            self.change().interruption = Some(Interruption::TalkedOver { heard: String::new() });
        }
        self.interrupt();
        self.settle();
    }

    pub(super) fn interrupt(&self) {
        self.stop_turn();
        // Until the bot is done talking, they may not know what they'd be saying yes to.
        if self.now().view.phase == Phase::Thinking {
            self.call_off_deletion("The user cut in.");
        }
        self.change().all_drafts().for_each(|draft| draft.is_sending = false);
    }

    /// Nothing is going on: wait for the user, or bring up what has been waiting for them.
    pub(super) fn settle(self: &Rc<Self>) {
        self.change().view.phase = Phase::Ready;
        // Anything else said now could make their yes mean something else.
        if self.now().deletion.is_some() {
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
                state.answers.waiting().iter().any(|answer| answer.to == state.current()),
                !state.news.waiting().is_empty(),
            )
        };
        if can_retry {
            self.retry();
        } else if has_answer {
            self.pass_on_answer();
        } else if has_news {
            self.announce();
        }
    }

    // MARK: Deleting when asked

    pub(super) fn set_deletion(&self, deletion: Option<Deletion>) {
        let state = &mut *self.state.borrow_mut();
        state.deletion = deletion;
        if let Some(waiting) = state.waiting_for_answer.take() {
            waiting.abort();
        }
    }

    /// Says something in the app's own words, such as the question whether to delete these bots.
    pub(super) fn ask_about(&self, asked: Deletion, words: &str) {
        self.set_deletion(Some(asked));
        self.change().add_line(false, words, vec![]);
    }

    /// A yes long after the question is probably about something else.
    fn wait_for_answer(self: &Rc<Self>) {
        if self.now().waiting_for_answer.is_some() {
            return;
        }
        let this = self.clone();
        let waiting = self.spawn(async move {
            sleep(Duration::from_secs(30)).await;
            // They may be answering right now.
            while this.now().view.phase != Phase::Ready {
                sleep(Duration::from_secs(1)).await;
            }
            this.call_off_deletion("The user didn't answer.");
            this.settle();
        });
        self.state.borrow_mut().waiting_for_answer = Some(waiting);
    }

    pub(super) fn call_off_deletion(&self, reason: &str) {
        let asked = self.now().deletion.clone();
        if let Some(asked) = asked {
            self.set_deletion(None);
            self.report(&asked, reason);
        }
    }

    pub(super) fn report(&self, asked: &Deletion, reason: &str) {
        let why = format!("Deleting {} wasn't carried out. {reason}", asked.names());
        let order = Undelivered { to: asked.speaker.clone(), why, can_retry: false, input: Input::Spoken };
        self.state.borrow_mut().undelivered.push(order);
    }

    /// Takes the user's words when they answer the question, and returns whether they did.
    fn answer(self: &Rc<Self>, message: &Message) -> bool {
        let asked = {
            let state = self.now();
            state.deletion.clone().filter(|asked| asked.speaker == state.current() && message.pictures.is_empty())
        };
        let Some(asked) = asked else { return false };
        let answer = asked.answer(&message.text);
        if answer == deletion::Answer::Other {
            return false;
        }
        {
            let state = &mut *self.change();
            state.view.problem = None;
            state.add_line(true, &message.text, vec![]);
            state.view.draft.clear();
        }
        if answer == deletion::Answer::Yes {
            self.set_deletion(None);
            self.change().add_line(false, &format!("Okay, deleting {}.", asked.names()), vec![]);
            asked.bots.iter().for_each(|bot| self.delete(&bot.id));
        } else {
            let words = format!("Please say yes if I should delete {}.", asked.names());
            self.ask_about(asked, &words);
        }
        self.settle();
        true
    }

    // MARK: Speaking up

    /// Never talk over someone. News waits until the bot is done.
    pub(super) fn speak_up_when_quiet(self: &Rc<Self>) {
        if self.now().view.phase == Phase::Ready {
            self.settle();
        }
    }

    fn announce(self: &Rc<Self>) {
        let item = self.now().news.waiting().first().cloned();
        let Some((brain, item)) = self.now().brain.clone().zip(item) else { return };
        self.change().view.phase = Phase::Thinking;
        self.start_turn(async move |this| {
            let written = || this.state.borrow_mut().news.written(false, |_| true);
            let ask = async |events: mpsc::UnboundedSender<Event>| brain.announce(&item, |event| _ = events.send(event)).await;
            if let Err(error) = this.say(None, written, ask).await {
                this.state.borrow_mut().news.remove_all(|_| true);
                return Err(error);
            }
            this.settle();
            Ok(())
        });
    }

    fn pass_on_answer(self: &Rc<Self>) {
        let (speaker, brain, answer) = {
            let state = self.now();
            let answer = state.answers.waiting().iter().find(|answer| answer.to == state.current());
            let Some((brain, answer)) = state.brain.clone().zip(answer) else { return };
            (answer.to.clone(), brain, (answer.text.clone(), answer.from.clone()))
        };
        self.change().view.phase = Phase::Thinking;
        self.start_turn(async move |this| {
            let written = || this.state.borrow_mut().answers.written(false, |answer| answer.to == speaker);
            let ask = async |events: mpsc::UnboundedSender<Event>| {
                brain.hear(&answer.0, &answer.1, |event| _ = events.send(event)).await
            };
            match this.say(None, written, ask).await {
                Ok(outcome) => {
                    this.see_through(this.carry_out(outcome.orders, &speaker, &brain, Input::Spoken)).await;
                    this.settle();
                    Ok(())
                }
                Err(error) => {
                    // Drop it, or a lasting fault would bring it up forever.
                    this.state.borrow_mut().answers.remove_all(|answer| answer.to == speaker);
                    Err(error)
                }
            }
        });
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
            let outcome = this.say(None, || (), ask).await?;
            // It's still the same request, so images go with whatever it sends now.
            let input = failed.into_iter().next().map(|order| order.input).unwrap_or_default();
            this.see_through(this.carry_out(outcome.orders, &speaker, &brain, input)).await;
            this.settle();
            Ok(())
        });
    }
}
