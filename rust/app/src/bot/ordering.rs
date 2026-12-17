//! Carrying out what the bots ask for, and messages between them.

use std::rc::Rc;

use t3bot_core::{
    Error,
    brain::{Brain, Input, NOT_FOR_ME, sent_line},
    deletion::Deletion,
    orders::Order,
    overview::Contact,
    roster::Profile,
    voices,
};

use super::{Answer, Bots, bots::tidy, icon};
use crate::view::Phase;

const MOST_EXCHANGES: usize = 6;

/// An order that couldn't be carried out, until the bot that wrote it hears why.
pub struct Undelivered {
    pub to: String,
    pub why: String,
    pub can_retry: bool,
    pub input: Input,
}

impl Bots {
    /// A delivery already under way finishes even if the user interrupts or switches bots. Its confirmation must
    /// not change the new conversation.
    pub(super) fn carry_out(
        self: &Rc<Self>, orders: Vec<Order>, speaker: &str, brain: &Brain, input: Input,
    ) -> impl Future<Output = ()> + use<> {
        let (this, speaker, brain) = (self.clone(), speaker.to_string(), brain.clone());
        let (owner, before) = (self.now().turn.clone(), self.restarts_of(&speaker));
        async move {
            if brain.is_signed_out() {
                this.sign_out();
            }
            this.file_work();
            let is_still_here = || this.now().current() == speaker && owner.as_ref().is_none_or(|turn| !turn.is_stopped.get());
            // Every order that doesn't work ends here. The user hears of it wherever they are now, and the bot that
            // wrote it hears why, so it can try again or tell them.
            let refuse = |line: &str, reason: &str, can_retry: bool| {
                let is_here = is_still_here();
                let state = &mut *this.change();
                let from = state.view.roster.get(&speaker).map_or("A bot", |bot| &bot.name);
                state.view.problem = Some(if is_here { reason.into() } else { format!("{from}: {reason}") });
                let mut why = format!("{line} wasn't carried out. {reason}");
                if !can_retry {
                    why += " It may have arrived all the same, so don't send it again unless the user agrees.";
                }
                if state.restarts.get(&speaker).copied() == before {
                    state.undelivered.push(Undelivered { to: speaker.clone(), why, can_retry, input: input.clone() });
                }
            };
            let named = |name: &str| this.now().view.roster.named(&tidy(name)).cloned();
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
                    Order::Watch(thread) => {
                        // Look once, so a wrong id isn't watched in silence for a day. A thread that can't be reached
                        // right now may still be there, so it's watched all the same.
                        if let Err(error @ Error::MissingThread(_)) = brain.look(&thread).await {
                            refuse(&format!("(watch {})", thread.id), &error.to_string(), true);
                            continue;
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
                    Order::Create { name, job } => match this.make(&name, &job, None) {
                        Some(id) => subject = id,
                        None => this.change().view.problem = Some(format!("You already have a bot called {name}.")),
                    },
                    Order::Switch(name) => {
                        let Some(next) = named(&name) else {
                            refuse(&format!("(switch {name})"), &format!("There's no bot called {name}."), true);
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
                            Err(error) => this.change().view.problem = Some(error.to_string()),
                        }
                    }
                    Order::Voice(name) => {
                        let Some(new) = voices::named(&name) else {
                            refuse(&format!("(voice {name})"), &format!("There's no voice called {name}."), true);
                            continue;
                        };
                        this.edit(&subject, |bot| bot.voice = new.into());
                    }
                    Order::Send { to: name, message } => {
                        let line = format!("(send {name})");
                        let sender = this.now().view.roster.get(&speaker).cloned();
                        let Some((sender, to)) = sender.zip(named(&name)).filter(|(_, to)| to.id != speaker) else {
                            refuse(&line, &format!("There's no other bot called {name}."), true);
                            continue;
                        };
                        if message.is_empty() {
                            let reason = format!("There was no message after the line to send to {}.", to.name);
                            refuse(&line, &reason, true);
                            continue;
                        }
                        if this.now().exchanges >= MOST_EXCHANGES {
                            let warning = "We've gone back and forth a lot, so I'll stop here unless you want more.";
                            this.change().view.problem = Some(warning.into());
                            return;
                        }
                        if is_still_here() {
                            this.change().add_line(false, &sent_line(&message, Some(&to.name)), vec![]);
                        }
                        this.send(message, sender, to, input.clone());
                    }
                    Order::Tell(thread, message) => {
                        let to = {
                            let state = this.now();
                            let found = state.view.contact.iter().chain(&state.view.contacts).find(|it| it.thread == thread);
                            let latest = || state.overview.as_ref()?.contacts().into_iter().find(|it| it.thread == thread);
                            found.cloned().or_else(latest)
                        };
                        let name = to.as_ref().map_or("that thread", |to| &to.name).to_string();
                        let place = thread.environment.as_ref().map(|machine| format!(" on {machine}")).unwrap_or_default();
                        let line = format!("(tell {}{place})", thread.id);
                        if message.is_empty() {
                            refuse(&line, &format!("There was no message after the line to send to {name}."), true);
                            continue;
                        }
                        if let Err(error) = brain.tell(&thread, &message, &input).await {
                            // Anything but a missing thread, such as a timeout, could mean it did arrive.
                            refuse(&line, &error.to_string(), matches!(error, Error::MissingThread(_)));
                            continue;
                        }
                        if is_still_here() {
                            let contact = Contact { thread: thread.clone(), name: name.clone(), machine: String::new() };
                            let state = &mut *this.change();
                            state.view.contact = to.or(Some(contact));
                            state.add_line(false, &sent_line(&message, Some(&name)), vec![]);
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
                    return refuse(&line, &format!("There's no bot called {name}."), true);
                };
                if bot.id == speaker {
                    return refuse(&line, "A bot can't delete itself.", true);
                }
                if !bots.contains(&bot) {
                    bots.push(bot);
                }
            }
            let asked = Deletion { speaker: speaker.clone(), bots };
            if is_still_here() {
                let question = asked.question().join(" ");
                this.ask_about(asked, &question);
            } else if this.restarts_of(&speaker) == before {
                this.report(&asked, "The user was busy, so they haven't been asked.");
            }
        }
    }

    fn restarts_of(&self, bot: &str) -> Option<usize> {
        self.now().restarts.get(bot).copied()
    }

    /// Gives a message to another bot, which thinks about it on its own while the user carries on.
    fn send(self: &Rc<Self>, message: String, sender: Profile, receiver: Profile, input: Input) {
        self.change().exchanges += 1;
        let (this, before) = (self.clone(), self.restarts_of(&sender.id));
        self.spawn(async move {
            let text = match this.ask_another(&message, &sender, &receiver, &input).await {
                Ok(answer) => answer,
                Err(error) => format!("It couldn't be reached: {error}"),
            };
            if this.restarts_of(&sender.id) == before {
                this.change().answers.add(Answer { to: sender.id, from: receiver.name, text });
            }
            // Someone who switched to the other bot meanwhile sees what it was asked and what it said.
            let is_here = || this.now().current() == receiver.id && this.now().view.phase == Phase::Ready;
            let brain = this.now().brains.get(&receiver.id).cloned().filter(|_| is_here());
            if let Some(brain) = brain {
                let now = this.history(&brain).await;
                if !now.is_empty() && is_here() {
                    this.change().view.lines = now;
                }
            }
            this.speak_up_when_quiet();
        });
    }

    async fn ask_another(
        self: &Rc<Self>, message: &str, sender: &Profile, receiver: &Profile, input: &Input,
    ) -> t3bot_core::Result<String> {
        let other = self.brain_of(receiver)?;
        let outcome = match other.receive(message, &sender.name, &receiver.name, input.images()).await {
            Err(Error::SignedOut) => {
                self.sign_out();
                other.receive(message, &sender.name, &receiver.name, input.images()).await?
            }
            outcome => outcome?,
        };
        _ = self.wake(&receiver.id, &other).await;
        // Anything else needs the user to be there.
        let is_allowed =
            |order: &&Order| matches!(order, Order::Watch(_) | Order::Name(_) | Order::Icon(_) | Order::Voice(_) | Order::Job(_));
        let allowed = outcome.orders.iter().filter(is_allowed).cloned().collect();
        self.carry_out(allowed, &receiver.id, &other, Input::Spoken).await;
        // Say what it wanted done, so the bot that asked can offer it to the user.
        let wanted: Vec<_> = outcome
            .orders
            .iter()
            .filter_map(|order| match order {
                Order::Tell(thread, words) => Some(format!("to pass on to thread {}: “{words}”", thread.id)),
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
        if !wanted.is_empty() {
            let gap = if said.is_empty() { "" } else { " " };
            said += &format!("{gap}It wanted {}, which it can only do when the user asks it.", wanted.join(", and "));
        }
        Ok(match outcome.status.as_str() {
            "completed" if said.is_empty() => "It's done, without anything to add.".into(),
            "completed" => said,
            "waiting" => "It's waiting for the user's answer in its thread in T3 Code.".into(),
            _ => "It stopped before it finished.".into(),
        })
    }
}
