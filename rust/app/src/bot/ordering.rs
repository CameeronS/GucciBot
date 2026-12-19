//! Carrying out what the bots ask for, and messages between them.

use std::rc::Rc;

use jiff::Timestamp;
use t3bot_core::{
    Error,
    brain::{Brain, Ending, Heard, Input, NOT_FOR_ME, sent_line},
    deletion::Deletion,
    orders::Order,
    overview::Contact,
    roster::Profile,
    speed::Speed,
    voices,
};

use super::{Answer, Bots, bots::tidy, icon};
use crate::view::{Attention, Phase};

const MOST_EXCHANGES: usize = 6;

/// An order that couldn't be carried out, until the bot that wrote it hears why.
pub struct Undelivered {
    pub to: String,
    pub why: String,
    pub can_retry: bool,
    pub input: Input,
    pub aloud: bool,
}

impl Bots {
    /// A delivery already under way finishes even if the user interrupts or switches bots. Its confirmation must
    /// not change the new conversation or make a sound in it. `began` is when the turn did that the orders are from.
    pub(super) fn carry_out(
        self: &Rc<Self>, orders: Vec<Order>, began: Timestamp, speaker: &str, brain: &Brain, input: Input, aloud: bool,
    ) -> impl Future<Output = ()> + use<> {
        let (this, speaker, brain) = (self.clone(), speaker.to_string(), brain.clone());
        let (owner, before) = (self.now().turn.clone(), self.restarts_of(&speaker));
        // The turn may also give it another name, but this is the one that started the threads.
        let name = self.now().view.roster.get(&speaker).map(|bot| bot.name.clone());
        async move {
            if brain.is_signed_out() {
                this.sign_out();
            }
            this.file_work();
            let is_still_here = || {
                let state = this.now();
                let is_stopped = owner.as_ref().is_some_and(|turn| turn.is_stopped.get());
                state.current() == speaker && !is_stopped && !state.view.is_dictating()
            };
            let is_user_talking = || {
                let state = this.now();
                let is_heard = state.call.is_none() || state.view.is_hearing_speech;
                state.view.is_dictating() || state.view.phase == Phase::Listening && is_heard
            };
            let confirm = |words: &str| {
                if aloud {
                    this.change().view.phase = Phase::Speaking;
                    this.say_aloud(words);
                }
            };
            // Every order that doesn't work ends here. The user hears of it wherever they are now, and the bot that
            // wrote it hears why, so it can try again or tell them.
            let refuse = |line: &str, reason: &str, said: &str, can_retry: bool| {
                let (is_here, is_user_talking) = (is_still_here(), is_user_talking());
                let state = &mut *this.change();
                let from = state.view.roster.get(&speaker).map_or("A bot", |bot| &bot.name);
                // Never talk over them, or into a recording. The bot brings it up in its next reply instead.
                if aloud
                    && !is_user_talking
                    && let Ok(mouth) = &state.mouth
                {
                    mouth.say(&format!("Sorry, {} {said}.", if is_here { "I" } else { from }));
                }
                state.view.problem = Some(if is_here { reason.into() } else { format!("{from}: {reason}") });
                let mut why = format!("{line} wasn't carried out. {reason}");
                if !can_retry {
                    why += " It may have arrived all the same, so don't send it again unless the user agrees.";
                }
                if aloud && is_user_talking {
                    why += " The user hasn't heard about this yet, so tell them.";
                }
                if state.restarts.get(&speaker).copied() == before {
                    state.undelivered.push(Undelivered { to: speaker.clone(), why, can_retry, input: input.clone(), aloud });
                }
            };
            let named = |name: &str| this.now().view.roster.named(&tidy(name)).cloned();
            // Bots could otherwise keep each other busy without end.
            let is_chatty = || {
                if this.now().exchanges < MOST_EXCHANGES {
                    return false;
                }
                let warning = "We've gone back and forth a lot, so I'll stop here unless you want more.";
                if aloud && !is_user_talking() {
                    this.say_aloud(warning);
                } else {
                    this.change().view.problem = Some(warning.into());
                }
                true
            };
            // An icon or voice right after a new bot is for that bot.
            let mut subject = speaker.clone();
            let mut doomed = vec![];
            for order in orders {
                match order {
                    Order::Back => {
                        if is_still_here() {
                            this.change().view.contact = None;
                        }
                    }
                    Order::Watch(mut thread) => {
                        // Look once, so a wrong id isn't watched in silence for a day. A thread that can't be reached
                        // right now may still be there, so it's watched all the same.
                        let mut found = brain.look(&thread).await;
                        // A bot that lives on another computer starts threads there, and may not say so.
                        let home = brain.thread().and_then(|home| home.environment).filter(|_| thread.environment.is_none());
                        if let (Err(Error::MissingThread(_)), Some(home)) = (&found, home) {
                            thread.environment = Some(home);
                            found = brain.look(&thread).await;
                        }
                        match found {
                            Err(error @ Error::MissingThread(_)) => {
                                let said = "couldn't find that thread to keep an eye on";
                                refuse(&format!("(watch {})", thread.id), &error.to_string(), said, true);
                                continue;
                            }
                            Ok(found) => {
                                if let Some(name) = &name {
                                    this.sign(&thread, &found.thread, name, began);
                                }
                            }
                            Err(_) => {}
                        }
                        this.keep_an_eye_on(thread);
                    }
                    Order::Name(new) => this.rename(&speaker, &new),
                    // All at once below, as one question.
                    Order::Delete(name) => doomed.push(name),
                    Order::Job(job) => {
                        this.edit(&speaker, |bot| bot.job = job.clone());
                        brain.change_job(&job, true);
                    }
                    Order::Create { name, job } => match this.make(&name, &job, None, None) {
                        Some(id) => {
                            // The job is its first task, from the bot that made it, so it starts now.
                            let bots = {
                                let state = this.now();
                                state.view.roster.get(&speaker).cloned().zip(state.view.roster.get(&id).cloned())
                            };
                            if let Some((sender, new)) = bots.filter(|(_, new)| !new.job.is_empty()) {
                                this.send(new.job.clone(), sender, new, input.clone(), aloud);
                            }
                            subject = id;
                        }
                        None => this.change().view.problem = Some(format!("You already have a bot called {name}.")),
                    },
                    Order::Switch(name) => {
                        let Some(next) = named(&name) else {
                            let reason = format!("There's no bot called {name}.");
                            refuse(&format!("(switch {name})"), &reason, &format!("couldn't find {name}"), true);
                            continue;
                        };
                        if is_still_here() {
                            this.change().put_through = Some(next.id);
                        }
                    }
                    Order::Icon(place) if place == icon::ORIGINAL => this.set_icon(None, &subject),
                    Order::Icon(place) => {
                        // A bot from before they each had a folder may still be working in the first one's.
                        let folders = [this.setup.folder(&speaker), this.setup.folder(super::FIRST_ID)];
                        match icon::get(&place, &folders).await {
                            Ok(new) => this.set_icon(Some(new), &subject),
                            Err(error) => {
                                this.change().view.problem = Some(error.to_string());
                                if aloud && !is_user_talking() {
                                    this.say_aloud("Sorry, that picture didn't work.");
                                }
                            }
                        }
                    }
                    Order::Voice(name) => {
                        let Some(new) = voices::named(&name) else {
                            let reason = format!("There's no voice called {name}.");
                            refuse(&format!("(voice {name})"), &reason, "couldn't find that voice", true);
                            continue;
                        };
                        this.edit(&subject, |bot| bot.voice = new.into());
                        // Another bot gets its voice when the user is put through to it.
                        if subject != this.now().current() {
                            continue;
                        }
                        this.now().tune();
                        if is_still_here() {
                            confirm("How's this?");
                        }
                    }
                    Order::Speed(text) => {
                        let new = match text.parse::<Speed>() {
                            Ok(new) => new,
                            Err(reason) => {
                                refuse(&format!("(speed {text})"), &reason, "can't talk at that speed", true);
                                continue;
                            }
                        };
                        this.edit(&subject, |bot| bot.speed = Some(new));
                        if subject != this.now().current() {
                            continue;
                        }
                        this.now().tune();
                        if is_still_here() {
                            confirm("How's this?");
                        }
                    }
                    Order::Send { to: name, message } => {
                        let line = format!("(send {name})");
                        let sender = this.now().view.roster.get(&speaker).cloned();
                        let Some((sender, to)) = sender.zip(named(&name)).filter(|(_, to)| to.id != speaker) else {
                            let reason = format!("There's no other bot called {name}.");
                            refuse(&line, &reason, &format!("couldn't find {name}"), true);
                            continue;
                        };
                        if message.is_empty() {
                            let reason = format!("There was no message after the line to send to {}.", to.name);
                            refuse(&line, &reason, &format!("couldn't send that to {}", to.name), true);
                            continue;
                        }
                        if is_chatty() {
                            return;
                        }
                        if is_still_here() {
                            this.change().add_line(false, &sent_line(&message, Some(&to.name)), vec![]);
                            confirm(&format!("Sent to {}.", to.name));
                        }
                        this.send(message, sender, to, input.clone(), aloud);
                    }
                    Order::Read(name) => {
                        let Some(bot) = named(&name).filter(|bot| bot.id != speaker) else {
                            let reason = format!("There's no other bot called {name}.");
                            refuse(&format!("(read {name})"), &reason, &format!("couldn't find {name}"), true);
                            continue;
                        };
                        if is_chatty() {
                            return;
                        }
                        this.read(&speaker, bot, aloud);
                    }
                    Order::Tell(thread, message) => {
                        let to = {
                            let state = this.now();
                            let found = state.view.contact.iter().chain(&state.view.contacts).find(|it| it.thread == thread);
                            let latest = || state.contacts(state.overview.as_ref()?).into_iter().find(|it| it.thread == thread);
                            found.cloned().or_else(latest)
                        };
                        let is_same = this.now().view.contact.as_ref().is_some_and(|it| it.thread == thread);
                        let name = to.as_ref().map_or("that thread", |to| &to.name).to_string();
                        let place = thread.environment.as_ref().map(|machine| format!(" on {machine}")).unwrap_or_default();
                        let line = format!("(tell {}{place})", thread.id);
                        if message.is_empty() {
                            let reason = format!("There was no message after the line to send to {name}.");
                            refuse(&line, &reason, &format!("couldn't send that to {name}"), true);
                            continue;
                        }
                        if let Err(error) = brain.tell(&thread, &message, &input).await {
                            // Anything but a missing thread, such as a timeout, could mean it did arrive.
                            let can_retry = matches!(error, Error::MissingThread(_));
                            refuse(&line, &error.to_string(), &format!("couldn't send that to {name}"), can_retry);
                            continue;
                        }
                        if is_still_here() {
                            let contact = Contact { thread: thread.clone(), name: name.clone(), machine: String::new() };
                            {
                                let state = &mut *this.change();
                                (state.view.contact, state.last_passed_on) = (to.or(Some(contact)), Timestamp::now());
                                state.add_line(false, &sent_line(&message, Some(&name)), vec![]);
                            }
                            confirm(&if is_same { "Sent.".into() } else { format!("Sent to {name}.") });
                        }
                        this.keep_an_eye_on(thread);
                    }
                }
            }
            if doomed.is_empty() {
                return;
            }
            let line = doomed.iter().map(|name| format!("(delete {name})")).collect::<Vec<_>>().join(" ");
            let mut bots: Vec<Profile> = vec![];
            for name in doomed {
                let Some(bot) = named(&name) else {
                    let reason = format!("There's no bot called {name}.");
                    return refuse(&line, &reason, &format!("couldn't find {name}"), true);
                };
                if bot.id == speaker {
                    return refuse(&line, "A bot can't delete itself.", "can't delete myself", true);
                }
                if !bots.contains(&bot) {
                    bots.push(bot);
                }
            }
            let asked = Deletion { speaker: speaker.clone(), bots };
            if is_still_here() && !is_user_talking() {
                let question = asked.question();
                this.ask_about(asked, &question, aloud);
            } else if this.restarts_of(&speaker) == before {
                this.report(&asked, "The user was busy, so they haven't been asked.");
            }
        }
    }

    fn restarts_of(&self, bot: &str) -> Option<usize> {
        self.now().restarts.get(bot).copied()
    }

    /// Gives a message to another bot, which thinks about it on its own while the user carries on.
    fn send(self: &Rc<Self>, message: String, sender: Profile, receiver: Profile, input: Input, aloud: bool) {
        self.change().exchanges += 1;
        let (this, before) = (self.clone(), self.restarts_of(&sender.id));
        self.spawn(async move {
            let text = match this.ask_another(&message, &sender, &receiver, &input).await {
                Ok(answer) => answer,
                Err(error) => format!("It couldn't be reached: {error}"),
            };
            if this.restarts_of(&sender.id) == before {
                this.notice(&sender.id, Attention::Message);
                this.change().answers.add(Answer { to: sender.id, from: receiver.name, text, heard: Heard::Answer, aloud });
            }
            // Someone who switched to the other bot meanwhile sees what it was asked and what it said.
            let is_idle = || matches!(this.now().view.phase, Phase::Ready | Phase::Listening);
            let is_here = || this.now().current() == receiver.id && is_idle();
            let brain = this.now().brains.get(&receiver.id).cloned().filter(|_| is_here());
            if let Some(brain) = brain {
                let now = this.history(&brain).await;
                if !now.is_empty() && is_here() {
                    this.change().view.lines = now;
                }
            }
            this.look_again();
            this.speak_up_when_quiet();
        });
    }

    /// Has the speaker hear what another bot has been saying and doing. Only reads: the other bot isn't asked anything.
    fn read(self: &Rc<Self>, speaker: &str, bot: Profile, aloud: bool) {
        self.change().exchanges += 1;
        let (this, speaker, before) = (self.clone(), speaker.to_string(), self.restarts_of(speaker));
        self.spawn(async move {
            let found = match this.brain_of(&bot) {
                Ok(brain) => brain.digest(&bot.name).await,
                Err(error) => Err(error),
            };
            let text = found.unwrap_or_else(|error| format!("Its conversation couldn't be read: {error}"));
            if this.restarts_of(&speaker) == before {
                this.notice(&speaker, Attention::Message);
                this.change().answers.add(Answer { to: speaker, from: bot.name, text, heard: Heard::Conversation, aloud });
            }
            this.look_again();
            this.speak_up_when_quiet();
        });
    }

    async fn ask_another(
        self: &Rc<Self>, message: &str, sender: &Profile, receiver: &Profile, input: &Input,
    ) -> t3bot_core::Result<String> {
        let other = self.brain_of(receiver)?;
        let bots: Vec<_> = self.now().view.roster.bots().iter().map(|bot| bot.name.clone()).collect();
        let bots: Vec<_> = bots.iter().map(String::as_str).collect();
        let outcome = match other.receive(message, &sender.name, &receiver.name, &bots, input.images()).await {
            Err(Error::SignedOut) => {
                self.sign_out();
                other.receive(message, &sender.name, &receiver.name, &bots, input.images()).await?
            }
            outcome => outcome?,
        };
        _ = self.wake(&receiver.id, &other).await;
        // Anything else needs the user to be there.
        let is_allowed = |order: &&Order| {
            matches!(order, Order::Watch(_) | Order::Name(_) | Order::Icon(_) | Order::Voice(_) | Order::Speed(_) | Order::Job(_))
        };
        let allowed = outcome.orders.iter().filter(is_allowed).cloned().collect();
        self.carry_out(allowed, outcome.began, &receiver.id, &other, Input::Spoken, false).await;
        // Bots often write their answer as a message back to the one that asked. That is the answer itself.
        let is_sender = |to: &str| self.now().view.roster.named(&tidy(to)).is_some_and(|bot| bot.id == sender.id);
        let replies: Vec<_> = outcome
            .orders
            .iter()
            .filter_map(|order| match order {
                Order::Send { to, message } if is_sender(to) && !message.is_empty() => Some(message.as_str()),
                _ => None,
            })
            .collect();
        // Say what it wanted done, so the bot that asked can offer it to the user.
        let wanted: Vec<_> = outcome
            .orders
            .iter()
            .filter_map(|order| match order {
                Order::Tell(thread, words) => Some(format!("to pass on to thread {}: “{words}”", thread.id)),
                Order::Send { to, .. } if is_sender(to) => None,
                Order::Send { to, message } => Some(format!("to send a message to {to}: “{message}”")),
                Order::Switch(name) => Some(format!("to put the user through to {name}")),
                Order::Delete(name) => Some(format!("to delete {name}")),
                _ => None,
            })
            .collect();
        let mut said = outcome.speech();
        if said.starts_with(NOT_FOR_ME) {
            said.clear();
        }
        let said = [said].into_iter().chain(replies.into_iter().map(String::from)).filter(|part| !part.is_empty());
        let mut said = said.collect::<Vec<_>>().join("\n\n");
        if !wanted.is_empty() {
            let gap = if said.is_empty() { "" } else { " " };
            said += &format!("{gap}It wanted {}, which it can only do when the user asks it.", wanted.join(", and "));
        }
        let gap = if said.is_empty() { "" } else { "\n\n" };
        // What it did is in its own conversation too, for the user to see there.
        let news = match outcome.ending {
            Ending::Finished => Attention::Finished,
            Ending::Asking => Attention::Question,
            Ending::Working | Ending::Stopped => Attention::Message,
        };
        self.notice(&receiver.id, news);
        Ok(match outcome.ending {
            Ending::Finished if said.is_empty() => "It's done, without anything to add.".into(),
            Ending::Finished => said,
            Ending::Working => format!("{said}{gap}It's still working on part of this in the background."),
            Ending::Asking => {
                let question = match other.thread() {
                    Some(thread) => other.question(&thread).await,
                    None => "It is waiting for the user's answer or approval in T3 Code.".into(),
                };
                format!("{said}{gap}{question}")
            }
            Ending::Stopped => format!("{said}{gap}It stopped before it finished."),
        })
    }
}
