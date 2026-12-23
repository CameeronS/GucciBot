//! Carrying out what the bots ask for, and messages between them.

use std::rc::Rc;

use futures_util::{
    FutureExt,
    future::{LocalBoxFuture, join_all},
};
use guccibot_core::{
    Error, Result,
    brain::{Brain, Ending, Event, Heard, Input, Kind, NOT_FOR_ME, Outcome},
    deletion::Deletion,
    orders::{Order, Service},
    overview::Contact,
    roster::Profile,
    rules::Proposal,
    speed::Speed,
    voices,
};
use jiff::Timestamp;
use tokio::sync::mpsc::UnboundedSender;

use super::{
    Answer, Asked, Bots, Doing,
    bots::{taken, tidy},
    icon, rules,
    seats::Here,
    secrets,
};
use crate::view::{Attention, Phase};

const MOST_EXCHANGES: usize = 6;
const JOB_UNCHANGED: &str = "The job hasn't changed. Only the user can edit it in Bot settings → Bot Profile.";
const CHATTY: &str = "We've gone back and forth a lot, so I'll stop here unless you want more.";
/// For an order the bot shouldn't try again by itself.
const WHEN_ASKED: &str = "Don't try it again unless the user asks.";
const MAY_HAVE_ARRIVED: &str = "It may have arrived all the same, so don't send it again unless the user agrees.";

/// The line of an order about mail or the calendar, and what it has the app do.
pub(super) fn errand(order: &Order) -> Option<(String, String)> {
    Some(match order {
        Order::Mail { service: Service::Gmail, search, .. } => (format!("(mail {search})"), "look in Gmail".into()),
        Order::Mail { service: Service::Outlook, search, .. } => (format!("(outlook {search})"), "look in Outlook".into()),
        Order::Calendar { when, .. } => (format!("(calendar {when})"), "look at the calendar".into()),
        Order::Email { to, .. } => (format!("(email {})", to.join(", ")), "prepare an email".into()),
        Order::Event { when, .. } => (format!("(event {when})"), "prepare an event".into()),
        _ => return None,
    })
}

/// An order that couldn't be carried out, until the bot that wrote it hears why.
pub struct Undelivered {
    pub to: String,
    pub why: String,
    pub can_retry: bool,
    pub input: Input,
}

impl Here {
    /// A delivery already under way finishes even if the user interrupts or switches bots. Its confirmation must
    /// not change the new conversation or make a sound in it. `began` is when the turn did that the orders are from.
    pub(super) fn carry_out(
        &self, orders: Vec<Order>, began: Timestamp, speaker: &str, brain: &Brain, input: Input, aloud: bool,
    ) -> impl Future<Output = ()> + use<> {
        self.bots.carry_out_for(Some(self.clone()), orders, began, speaker, brain, input, aloud)
    }
}

impl Bots {
    /// Has Notion do what's about the calendar when this bot can't use the one in Outlook.
    pub(super) fn find_calendar(&self, bot: &str, orders: Vec<Order>) -> Vec<Order> {
        if self.has_calendar(bot) { orders } else { orders.into_iter().map(Order::in_notion).collect() }
    }

    /// The same as [`Here::carry_out`], for what no device asked for.
    pub(super) fn carry_out(
        self: &Rc<Self>, orders: Vec<Order>, began: Timestamp, speaker: &str, brain: &Brain, input: Input,
    ) -> impl Future<Output = ()> + use<> {
        self.carry_out_for(None, orders, began, speaker, brain, input, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn carry_out_for(
        self: &Rc<Self>, asker: Option<Here>, orders: Vec<Order>, began: Timestamp, speaker: &str, brain: &Brain, input: Input,
        aloud: bool,
    ) -> impl Future<Output = ()> + use<> {
        let (this, speaker, brain) = (self.clone(), speaker.to_string(), brain.clone());
        let owner = self.now().chats.get(&speaker).and_then(|chat| chat.turn.clone());
        let before = self.restarts_of(&speaker);
        // The turn may also give it another name, but this is the one that started the threads.
        let name = self.now().view.roster.get(&speaker).map(|bot| bot.name.clone());
        let orders = self.find_calendar(&speaker, orders);
        async move {
            if brain.is_signed_out() {
                this.sign_out();
            }
            this.file_work();
            let is_there = |here: &Here| {
                let is_stopped = owner.as_ref().is_some_and(|turn| turn.is_stopped.get());
                here.current() == speaker && !is_stopped && !here.phase().is_dictating()
            };
            // The one that asked, or else one with the chat open, as long as its user is still there for this.
            let still_here = || {
                let here = asker.clone().or_else(|| this.seats_at(&speaker).into_iter().next());
                here.filter(is_there)
            };
            // Any of them sees what's new in the chat.
            let is_seen = || this.seats_at(&speaker).iter().any(is_there);
            let is_user_talking = |here: &Here| {
                let (phase, own) = (here.phase(), here.own());
                phase.is_dictating() || phase == Phase::Listening && (own.call.is_none() || own.is_hearing_speech)
            };
            let is_asker_talking = || asker.as_ref().is_some_and(is_user_talking);
            let confirm = |words: &str| {
                if let Some(here) = asker.as_ref().filter(|_| aloud) {
                    here.does(Doing::Speaking);
                    here.say_aloud(words);
                }
            };
            // They asked for another voice or speed, so they hear it, in a call or not.
            let preview = || {
                if let Some(here) = still_here() {
                    here.say_aloud("How's this?");
                }
            };
            let show_problem = |why: &str| {
                let asker = asker.clone().filter(|here| here.seat.is_here());
                let seats = asker.map_or_else(|| this.seats_at(&speaker), |here| vec![here]);
                if seats.is_empty() { this.problem_everywhere(why) } else { seats.iter().for_each(|here| here.problem(why)) }
            };
            // In its next turn, unless it has started over since.
            let tell_bot = |why: String, can_retry: bool| {
                if this.restarts_of(&speaker) == before {
                    let order = Undelivered { to: speaker.clone(), why, can_retry, input: input.clone() };
                    this.state.borrow_mut().undelivered.push(order);
                }
            };
            // Every order that doesn't work ends here. The user hears of it wherever they are now, and the bot that
            // wrote it hears why, so it can try again or tell them. `not_again` is why it shouldn't try again by itself.
            let refuse = |line: &str, reason: &str, said: &str, not_again: Option<&str>| {
                let is_here = still_here().is_some();
                let from = this.now().view.roster.get(&speaker).map_or("A bot".into(), |bot| bot.name.clone());
                // Never talk over them, or into a recording. The bot brings it up in its next reply instead.
                let can_say = aloud && !is_asker_talking();
                if let Some(here) = asker.as_ref().filter(|_| can_say) {
                    here.say_aloud(&format!("Sorry, {} {said}.", if is_here { "I" } else { &from }));
                }
                show_problem(&if is_here { reason.into() } else { format!("{from}: {reason}") });
                let mut why = format!("{line} wasn't carried out. {reason}");
                if let Some(not_again) = not_again {
                    why += &format!(" {not_again}");
                }
                if aloud && !can_say {
                    why += " The user hasn't heard about this yet, so tell them.";
                }
                tell_bot(why, not_again.is_none());
            };
            let named = |name: &str| this.now().view.roster.named(&tidy(name)).cloned();
            // A new bot thinks with the same model as the one they talk to.
            let like = || asker.as_ref().map_or_else(|| this.first_open(), Here::current);
            // Bots could otherwise keep each other busy without end. The user hears of it once, and the bot of each line.
            let mut has_warned = false;
            let mut is_chatty = |line: &str| {
                if this.now().exchanges < MOST_EXCHANGES {
                    return false;
                }
                if !std::mem::replace(&mut has_warned, true) {
                    match &asker {
                        Some(here) if aloud && !is_asker_talking() => here.say_aloud(CHATTY),
                        _ => show_problem(CHATTY),
                    }
                }
                tell_bot(format!("{line} wasn't carried out. The bots had gone back and forth a lot. {WHEN_ASKED}"), false);
                true
            };
            // An icon or voice right after a new bot is for that bot.
            let mut subject = speaker.clone();
            let (mut doomed, mut proposals) = (vec![], vec![]);
            for order in orders {
                match order {
                    Order::Usage => {
                        if is_chatty("(usage)") {
                            continue;
                        }
                        this.change().exchanges += 1;
                        let report = crate::usage::snapshot(&this.setup.t3_home).await;
                        if this.restarts_of(&speaker) == before {
                            this.change().answers.add(Answer {
                                to: speaker.clone(),
                                from: "GucciBot".into(),
                                text: report.text,
                                heard: Heard::Usage,
                            });
                        }
                    }
                    Order::Back => {
                        if let Some(here) = still_here() {
                            here.change_own().contact = None;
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
                                refuse(&format!("(watch {})", thread.id), &error.to_string(), said, None);
                                continue;
                            }
                            Ok(found) => {
                                if let Some(name) = &name {
                                    this.sign(&thread, &found.thread, &speaker, name, began);
                                }
                            }
                            Err(_) => {}
                        }
                        this.keep_an_eye_on(&speaker, thread);
                    }
                    Order::Name(new) => {
                        if !this.rename(&speaker, &new) {
                            show_problem(&taken(&tidy(&new)));
                        }
                    }
                    Order::Tag(tag) => this.edit(&speaker, |bot| bot.tag = tag),
                    // All at once below, as one question.
                    Order::Delete(name) => doomed.push(name),
                    // Asked about below, after the rest.
                    Order::Rule(change) => {
                        let line = rules::written(&change);
                        let number = rules::number(&change);
                        match change.find(&this.rules_of(&speaker)) {
                            Some(change) => {
                                let Some(speaker_name) = this.now().view.roster.get(&speaker).map(|bot| bot.name.clone()) else {
                                    return;
                                };
                                proposals.push((line, Asked::Rules(Proposal { speaker: speaker.clone(), speaker_name, change })));
                            }
                            None => {
                                let reason = format!("There's no rule {}.", number.unwrap_or_default());
                                refuse(&line, &reason, "couldn't find that rule", None);
                            }
                        }
                    }
                    Order::SaveSkill { name, body } => {
                        let line = format!("(save skill {name})");
                        match this.propose_skill(speaker.clone(), name, body) {
                            Ok(proposal) => proposals.push((line, Asked::Skill(proposal))),
                            Err(why) => refuse(&line, &why, "couldn't save that skill", Some(WHEN_ASKED)),
                        }
                    }
                    Order::Secret { name, why } => {
                        let line = format!("(secret {name})");
                        if this.now().on_team(&speaker) {
                            refuse(&line, secrets::TEAM, "can't use the Vault on a team", Some(WHEN_ASKED));
                            continue;
                        }
                        let open = this.now().view.secret.as_ref().map(|asked| (asked.bot.clone(), asked.name.clone()));
                        if open.is_some_and(|open| open != (speaker.clone(), name.clone())) {
                            let why = format!("{line} wasn't carried out. The user is asked for one secret at a time.");
                            tell_bot(format!("{why} Ask again once they've answered."), false);
                            continue;
                        }
                        this.ask_for_secret(&speaker, name, why);
                    }
                    Order::Ask(question) => {
                        if this.restarts_of(&speaker) != before || this.now().view.roster.get(&speaker).is_none() {
                            continue;
                        }
                        if this.now().view.question.is_some() {
                            let why =
                                format!("(ask {}) wasn't carried out. The user answers one question at a time.", question.text);
                            tell_bot(format!("{why} Ask again once they've answered."), false);
                            continue;
                        }
                        let spoken = question.spoken();
                        this.ask_question(&speaker, question);
                        if still_here().is_some_and(|here| !is_user_talking(&here)) {
                            confirm(&spoken);
                        }
                    }
                    Order::Job(_) => {
                        show_problem(JOB_UNCHANGED);
                        if still_here().is_some_and(|here| !is_user_talking(&here)) {
                            confirm(JOB_UNCHANGED);
                        }
                        tell_bot(JOB_UNCHANGED.into(), false);
                    }
                    Order::Create { name, job } => match this.make(&like(), &name, &job, None, None) {
                        Some(id) => {
                            // The job is its first task, from the bot that made it, so it starts now.
                            let bots = {
                                let state = this.now();
                                state.view.roster.get(&speaker).cloned().zip(state.view.roster.get(&id).cloned())
                            };
                            if let Some((sender, new)) = bots.filter(|(_, new)| !new.job.is_empty()) {
                                this.send(new.job.clone(), sender, new, input.clone());
                            }
                            subject = id;
                        }
                        None => {
                            let line =
                                if job.is_empty() { format!("(new bot {name})") } else { format!("(new bot {name}: {job})") };
                            let reason = format!("There's already a bot called {name}.");
                            refuse(&line, &reason, &format!("couldn't make another {name}"), None);
                        }
                    },
                    Order::Switch(name) => {
                        let Some(next) = named(&name) else {
                            let reason = format!("There's no bot called {name}.");
                            refuse(&format!("(switch {name})"), &reason, &format!("couldn't find {name}"), None);
                            continue;
                        };
                        let Some(here) = still_here() else {
                            let reason = format!("The user had moved on by then, so they weren't put through to {}.", next.name);
                            let said = format!("couldn't put you through to {}", next.name);
                            refuse(&format!("(switch {name})"), &reason, &said, Some(WHEN_ASKED));
                            continue;
                        };
                        here.change_own().put_through = Some(next.id);
                    }
                    Order::Icon(place) if place == icon::ORIGINAL => this.set_icon(None, &subject),
                    Order::Icon(place) => {
                        // A bot from before they each had a folder may still be working in the first one's.
                        let folders = [this.setup.folder(&speaker), this.setup.folder(super::FIRST_ID)];
                        match icon::get(&place, &folders).await {
                            Ok(new) => this.set_icon(Some(new), &subject),
                            Err(error) => {
                                refuse(&format!("(icon {place})"), &error.to_string(), "couldn't use that picture", None)
                            }
                        }
                    }
                    Order::Voice(name) => {
                        let Some(new) = voices::named(&name) else {
                            let reason = format!("There's no voice called {name}.");
                            refuse(&format!("(voice {name})"), &reason, "couldn't find that voice", None);
                            continue;
                        };
                        this.edit(&subject, |bot| bot.voice = new.into());
                        // Another bot gets its voice when the user is put through to it.
                        this.seats_at(&subject).iter().for_each(Here::tune);
                        if subject == speaker {
                            preview();
                        }
                    }
                    Order::Speed(text) => {
                        let new = match text.parse::<Speed>() {
                            Ok(new) => new,
                            Err(reason) => {
                                refuse(&format!("(speed {text})"), &reason, "can't talk at that speed", None);
                                continue;
                            }
                        };
                        this.edit(&subject, |bot| bot.speed = Some(new));
                        this.seats_at(&subject).iter().for_each(Here::tune);
                        if subject == speaker {
                            preview();
                        }
                    }
                    Order::Send { to: name, message } => {
                        let line = format!("(send {name})");
                        let sender = this.now().view.roster.get(&speaker).cloned();
                        let Some((sender, to)) = sender.zip(named(&name)).filter(|(_, to)| to.id != speaker) else {
                            let reason = format!("There's no other bot called {name}.");
                            refuse(&line, &reason, &format!("couldn't find {name}"), None);
                            continue;
                        };
                        if message.is_empty() {
                            let reason = format!("There was no message after the line to send to {}.", to.name);
                            refuse(&line, &reason, &format!("couldn't send that to {}", to.name), None);
                            continue;
                        }
                        if is_chatty(&line) {
                            continue;
                        }
                        if is_seen() {
                            this.change().add_line(&speaker, Kind::Sent(to.name.clone()), &message, vec![]);
                        }
                        if still_here().is_some() {
                            confirm(&format!("Sent to {}.", to.name));
                        }
                        this.send(message, sender, to, input.clone());
                    }
                    Order::Notion(_) => refuse(
                        "(notion)",
                        "Ask me directly about Notion.",
                        "couldn’t use Notion",
                        Some("Only on a direct request."),
                    ),
                    order @ (Order::Mail { .. } | Order::Email { .. } | Order::Calendar { .. } | Order::Event { .. }) => {
                        let (line, what) = errand(&order).unwrap_or_default();
                        if let Err(reason) = this.carry_out_mail(&speaker, order) {
                            refuse(&line, &reason, &format!("couldn't {what}"), None);
                        }
                    }
                    Order::Read(name) => {
                        let Some(bot) = named(&name).filter(|bot| bot.id != speaker) else {
                            let reason = format!("There's no other bot called {name}.");
                            refuse(&format!("(read {name})"), &reason, &format!("couldn't find {name}"), None);
                            continue;
                        };
                        if is_chatty(&format!("(read {name})")) {
                            continue;
                        }
                        this.read(&speaker, bot);
                    }
                    Order::Tell(thread, message) => {
                        let talking_to = {
                            let here = asker.clone().or_else(|| this.seats_at(&speaker).into_iter().next());
                            here.and_then(|here| here.own().contact.clone())
                        };
                        let to = {
                            let state = this.now();
                            let found = talking_to.iter().chain(&state.view.contacts).find(|it| it.thread == thread);
                            let latest = || state.contacts(state.overview.as_ref()?).into_iter().find(|it| it.thread == thread);
                            found.cloned().or_else(latest)
                        };
                        let is_same = talking_to.as_ref().is_some_and(|it| it.thread == thread);
                        let name = to.as_ref().map_or("that thread", |to| &to.name).to_string();
                        let place = thread.environment.as_ref().map(|machine| format!(" on {machine}")).unwrap_or_default();
                        let line = format!("(tell {}{place})", thread.id);
                        if message.is_empty() {
                            let reason = format!("There was no message after the line to send to {name}.");
                            refuse(&line, &reason, &format!("couldn't send that to {name}"), None);
                            continue;
                        }
                        if let Err(error) = brain.tell(&thread, &message, &input).await {
                            // Anything but a missing thread, such as a timeout, could mean it did arrive.
                            let not_again = (!matches!(error, Error::MissingThread(_))).then_some(MAY_HAVE_ARRIVED);
                            refuse(&line, &error.to_string(), &format!("couldn't send that to {name}"), not_again);
                            continue;
                        }
                        if is_seen() {
                            this.change().add_line(&speaker, Kind::SentThread(name.clone()), &message, vec![]);
                        }
                        if let Some(here) = still_here() {
                            let contact = Contact { thread: thread.clone(), name: name.clone(), machine: String::new() };
                            {
                                let own = &mut *here.change_own();
                                (own.contact, own.last_passed_on) = (to.or(Some(contact)), Timestamp::now());
                            }
                            confirm(&if is_same { "Sent.".into() } else { format!("Sent to {name}.") });
                        }
                        this.keep_an_eye_on(&speaker, thread);
                    }
                }
            }
            // One question at a time. The bot hears of the other changes once the user has answered.
            let first = (doomed.is_empty() && !proposals.is_empty()).then(|| proposals.remove(0));
            for (line, _) in proposals {
                let why = format!(
                    "{line} wasn't carried out. The user is asked about one thing at a time, so ask about this once they've answered."
                );
                tell_bot(why, true);
            }
            let asked = if let Some((line, asked)) = first {
                // The rule was removed in the window meanwhile.
                if this.question(&asked).is_empty() {
                    return refuse(&line, "That rule is gone now.", "couldn't find that rule", None);
                }
                asked
            } else if doomed.is_empty() {
                return;
            } else {
                let line = doomed.iter().map(|name| format!("(delete {name})")).collect::<Vec<_>>().join(" ");
                let mut bots: Vec<Profile> = vec![];
                for name in doomed {
                    let Some(bot) = named(&name) else {
                        let reason = format!("There's no bot called {name}.");
                        return refuse(&line, &reason, &format!("couldn't find {name}"), None);
                    };
                    if bot.id == speaker {
                        return refuse(&line, "A bot can't delete itself.", "can't delete myself", None);
                    }
                    if !bots.contains(&bot) {
                        bots.push(bot);
                    }
                }
                Asked::Deletion(Deletion { speaker: speaker.clone(), bots })
            };
            if let Some(here) = still_here().filter(|here| !is_user_talking(here)) {
                let question = this.question(&asked);
                here.ask_about(asked, &question, aloud);
            } else if this.restarts_of(&speaker) == before {
                this.report(&asked, "The user was busy, so they haven't been asked.");
            }
        }
    }

    pub(super) fn restarts_of(&self, bot: &str) -> Option<usize> {
        self.now().restarts.get(bot).copied()
    }

    /// Gives a message to another bot, which thinks about it on its own while the user carries on.
    fn send(self: &Rc<Self>, message: String, sender: Profile, receiver: Profile, input: Input) {
        self.change().exchanges += 1;
        let (this, before) = (self.clone(), self.restarts_of(&sender.id));
        self.spawn(async move {
            let text = this.ask_another(&message, &sender, &[], &receiver, &input).await;
            if this.restarts_of(&sender.id) == before {
                this.notice(&sender.id, Attention::Message);
                this.change().answers.add(Answer { to: sender.id, from: receiver.name, text, heard: Heard::Answer });
            }
            this.look_again();
            this.speak_up_when_quiet();
        });
    }

    /// Has the speaker hear what another bot has been saying and doing. Only reads: the other bot isn't asked anything.
    fn read(self: &Rc<Self>, speaker: &str, bot: Profile) {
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
                this.change().answers.add(Answer { to: speaker, from: bot.name, text, heard: Heard::Conversation });
            }
            this.look_again();
            this.speak_up_when_quiet();
        });
    }

    /// Has a bot answer another one, or says why it couldn't. `above` are the bots that wait for the sender's own answer.
    fn ask_another<'a>(
        self: &'a Rc<Self>, message: &'a str, sender: &'a Profile, above: &'a [Profile], receiver: &'a Profile, input: &'a Input,
    ) -> LocalBoxFuture<'a, String> {
        let answer = self.answer_from(message, sender, above, receiver, input);
        answer.map(|answer| answer.unwrap_or_else(|error| format!("It couldn't be reached: {error}"))).boxed_local()
    }

    async fn answer_from(
        self: &Rc<Self>, message: &str, sender: &Profile, above: &[Profile], receiver: &Profile, input: &Input,
    ) -> Result<String> {
        let (other, before) = (self.brain_of(receiver)?, self.restarts_of(&receiver.id));
        let roster = self.now().view.roster.clone();
        let others: Vec<_> = roster.bots().iter().filter(|bot| bot.id != receiver.id).collect();
        let team = roster.team_of(&receiver.id);
        let receive = async |progress: UnboundedSender<Event>| {
            let note = |event| _ = progress.send(event);
            other.receive(message, &sender.name, &receiver.name, &others, team.as_ref(), input.images(), note).await
        };
        let received = self.one_at_a_time(&receiver.id, receive).await;
        self.remember_told_rules(&receiver.id, &other);
        let mut outcome = received?;
        let (mut said, mut wanted, mut held_back) = (vec![], vec![], vec![]);
        let asking: Vec<_> = above.iter().chain([sender]).cloned().collect();
        let ending =
            loop {
                _ = self.wake(&receiver.id, &other).await;
                // Anything else needs the user to be there.
                let is_allowed = |order: &&Order| {
                    matches!(
                        order,
                        Order::Watch(_) | Order::Name(_) | Order::Tag(_) | Order::Icon(_) | Order::Voice(_) | Order::Speed(_)
                    )
                };
                let allowed = outcome.orders.iter().filter(is_allowed).cloned().collect();
                self.carry_out(allowed, outcome.began, &receiver.id, &other, Input::Spoken).await;
                let speech = outcome.speech();
                if !speech.starts_with(NOT_FOR_ME) {
                    said.push(speech);
                }
                let mut questions = vec![];
                // Say what it wanted done, so the bot that asked can offer it to the user.
                for order in self.find_calendar(&receiver.id, outcome.orders) {
                    match order {
                        Order::Tell(thread, words) => wanted.push(format!("to pass on to thread {}: “{words}”", thread.id)),
                        Order::Send { to, message } => {
                            let named = self.now().view.roster.named(&tidy(&to)).cloned();
                            match named {
                                // Bots often write their answer as a message back to the one that asked. That is the
                                // answer itself.
                                Some(bot) if bot.id == sender.id => said.push(message),
                                Some(Profile { id, name, .. }) if above.iter().any(|it| it.id == id) => held_back
                                    .push(format!("It has words for {name} too, which waits for this answer: “{message}”")),
                                Some(bot) if !message.is_empty() && self.may_ask(outcome.ending) => {
                                    self.change().exchanges += 1;
                                    questions.push((bot, message));
                                }
                                _ => wanted.push(format!("to send a message to {to}: “{message}”")),
                            }
                        }
                        Order::Switch(name) => wanted.push(format!("to put the user through to {name}")),
                        Order::Delete(name) => wanted.push(format!("to delete {name}")),
                        Order::Usage => held_back.push("Only the user can ask for usage.".into()),
                        Order::Job(_) => held_back.push(JOB_UNCHANGED.into()),
                        // Only the user can start a change to a bot's rules.
                        Order::Rule(change) => wanted.push(rules::wanted(&change)),
                        Order::Create { name, .. } => wanted.push(format!("to make a bot called {name}")),
                        Order::Read(name) => wanted.push(format!("to read {name}'s conversation")),
                        // All these can do is show the user a card.
                        Order::Notion(_) => held_back.push("Only the user can ask about Notion.".into()),
                        order @ (Order::Mail { .. } | Order::Email { .. } | Order::Calendar { .. } | Order::Event { .. }) => {
                            let (_, what) = errand(&order).unwrap_or_default();
                            let place = match &order {
                                Order::Email { .. } => "It prepared an email, which only the user can send",
                                Order::Event { .. } => "It prepared an event, which only the user can add",
                                _ => &*format!("It had the app {what}. The answer is only for the user"),
                            };
                            let place = format!("{place}, in {}'s chat.", receiver.name);
                            held_back.push(match self.carry_out_mail(&receiver.id, order) {
                                Ok(_) => place,
                                Err(why) => format!("It couldn't {what}. {why}"),
                            });
                        }
                        Order::SaveSkill { .. } => held_back.push("Only the user can ask a bot to save a skill.".into()),
                        Order::Secret { name, .. } => wanted.push(format!("to ask the user for the secret {name}")),
                        Order::Ask(_) => wanted.push("to ask the user a question".into()),
                        // Carried out above. The user isn't talking to a thread through this bot.
                        Order::Watch(_)
                        | Order::Name(_)
                        | Order::Tag(_)
                        | Order::Icon(_)
                        | Order::Voice(_)
                        | Order::Speed(_)
                        | Order::Back => {}
                    }
                }
                if questions.is_empty() {
                    break outcome.ending;
                }
                let answers = join_all(questions.iter().map(async |(bot, message)| {
                    (bot.name.clone(), self.ask_another(message, receiver, &asking, bot, input).await)
                }));
                let answers = answers.await;
                let hear = async |progress: UnboundedSender<Event>| {
                    // Its new conversation, here or on another computer, knows nothing of this.
                    let is_same = self.now().brains.get(&receiver.id).is_some_and(|brain| brain.is_same(&other));
                    if !is_same || self.restarts_of(&receiver.id) != before {
                        return Err(Error::new("It started a new conversation."));
                    }
                    other.hear_bots(&answers, &sender.name, |event| _ = progress.send(event)).await
                };
                let heard = self.one_at_a_time(&receiver.id, hear).await;
                self.remember_told_rules(&receiver.id, &other);
                match heard {
                    Ok(next) => outcome = next,
                    Err(_) => {
                        said.extend(answers.iter().map(|(bot, answer)| format!("It had asked {bot}, which answered: {answer}")));
                        break Ending::Stopped;
                    }
                }
            };
        said.retain(|part| !part.is_empty());
        let mut said = said.join("\n\n");
        if !wanted.is_empty() {
            held_back.insert(0, format!("It wanted {}, which it can only do when the user asks it.", wanted.join(", and ")));
        }
        for sentence in held_back {
            let gap = if said.is_empty() { "" } else { " " };
            said += &format!("{gap}{sentence}");
        }
        let gap = if said.is_empty() { "" } else { "\n\n" };
        // What it did is in its own conversation too, for the user to see there.
        let news = match ending {
            Ending::Finished => Attention::Finished,
            Ending::Asking => Attention::Question,
            Ending::Working | Ending::Stopped => Attention::Message,
        };
        self.notice(&receiver.id, news);
        Ok(match ending {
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

    /// Whether a bot that answers another one can message a third now.
    fn may_ask(&self, ending: Ending) -> bool {
        self.now().exchanges < MOST_EXCHANGES && matches!(ending, Ending::Finished | Ending::Working)
    }

    /// Has a bot hear something from another one, once it's done with what it heard before. Of two messages at once
    /// the first would wait for ever, as its thread goes straight on to the second.
    pub(super) async fn one_at_a_time(
        &self, bot: &str, hear: impl AsyncFn(UnboundedSender<Event>) -> Result<Outcome>,
    ) -> Result<Outcome> {
        let turn = self.state.borrow_mut().hearing.entry(bot.into()).or_default().clone();
        let held = turn.lock().await;
        self.changed.notify_one();
        let work = async |progress: UnboundedSender<Event>| match hear(progress.clone()).await {
            Err(Error::SignedOut) => {
                self.sign_out();
                hear(progress).await
            }
            outcome => outcome,
        };
        let outcome = self.show_progress(bot, work).await;
        drop(held);
        self.changed.notify_one();
        outcome
    }
}

#[cfg(not(feature = "direct"))]
impl Bots {
    fn has_calendar(&self, _: &str) -> bool {
        false
    }

    fn carry_out_mail(&self, _: &str, _: Order) -> std::result::Result<&'static str, String> {
        Err("This version of GucciBot can't use the user's mail.".into())
    }
}
