//! What the threads did, told in the chat of the bot whose thread it is.

use std::{
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

use guccibot_core::{
    Error, Result,
    brain::{Brain, Ending, Event, Input, Outcome},
    label,
    roster::Profile,
    watcher::News,
};
use tokio::{
    sync::mpsc::UnboundedSender,
    time::{Instant, sleep},
};

use super::{Bots, Doing, State, seats::Here};
use crate::view::Attention;

/// How many seconds until a bot whose home couldn't be reached is told again.
const AGAIN: u32 = 120;

/// Why a bot isn't told any news right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hold {
    /// It's being told some.
    Telling,
    /// It couldn't be told. The news stays until the user opens its chat.
    Failed,
    /// Its home couldn't be reached then, but may be back.
    Away(Instant),
}

impl State {
    /// The bot that started the thread, even when another one passed something on to it since. Without it, the bot that
    /// did, and then the first one.
    pub(super) fn owner_of(&self, news: &News) -> &str {
        let roster = &self.view.roster;
        let known = self.labels.iter().find(|label| label.thread == news.thread).and_then(|label| label.owner.as_ref());
        let starter = match known {
            Some(id) => roster.get(id),
            // An earlier version or another computer knows which bot it was. Here there's only its name on the thread.
            None => label::in_front(&news.name).find_map(|name| roster.named(name)),
        };
        let owner = starter.or_else(|| roster.get(news.owner.as_ref()?));
        &owner.unwrap_or(&roster.bots()[0]).id
    }

    /// The next news to tell this bot, unless it can't be told any now.
    pub(super) fn news_for(&self, bot: &str) -> Option<&News> {
        let mut waiting = self.news.waiting().iter();
        if self.holds.contains_key(bot) { None } else { waiting.find(|news| self.owner_of(news) == bot) }
    }
}

impl Bots {
    /// The user opened this bot's chat, so it's worth another try, and they see what's new.
    pub(super) fn try_news_again(&self, bot: &str) {
        self.state.borrow_mut().holds.retain(|it, hold| it != bot || *hold == Hold::Telling);
        self.change_all(|own| own.mentions.retain(|(it, _)| it != bot));
    }

    /// Tells the bots that nobody talks to their news in their own chats. The others hear it once they're quiet.
    pub(super) fn pass_on_news(self: &Rc<Self>) {
        // Until it has started, it can't reach them.
        while self.now().is_up() {
            let next = {
                let state = self.now();
                let mut others = state.view.roster.bots().iter().filter(|bot| !self.is_open(&bot.id));
                others.find_map(|bot| Some((bot.clone(), state.news_for(&bot.id)?.clone())))
            };
            let Some((bot, news)) = next else { return };
            // Already now, or this would find the same news again.
            self.state.borrow_mut().holds.insert(bot.id.clone(), Hold::Telling);
            let this = self.clone();
            self.spawn(async move { this.tell_owner(bot, news).await });
        }
    }

    async fn tell_owner(self: &Rc<Self>, bot: Profile, news: News) {
        let brain = self.brain_of(&bot);
        if let Err(error) = self.deliver(&bot.id, brain.clone(), news, None).await {
            log::warn!("GucciBot couldn't tell a bot about its thread: {error}");
        }
        let Ok(brain) = brain else { return };
        if self.now().brains.get(&bot.id).is_some_and(|known| known.is_same(&brain)) {
            _ = self.wake(&bot.id, &brain).await;
        }
        // They may have opened this chat meanwhile, and be in the middle of something there.
        let is_busy = || self.is_open(&bot.id) && (!self.now().is_up() || self.now().work_of(&bot.id).is_some());
        while is_busy() {
            sleep(self.setup.second / 4).await;
        }
        self.show_latest(&bot.id).await;
    }

    /// Tells a bot its news, to the end, even when the user moves on meanwhile. With `events` its chat is open and
    /// shows the reply as it comes, and carries out its orders after it. Otherwise they're carried out here.
    pub(super) async fn deliver(
        self: &Rc<Self>, bot: &str, brain: Result<Brain>, news: News, events: Option<UnboundedSender<Event>>,
    ) -> Result<Outcome> {
        self.state.borrow_mut().holds.insert(bot.into(), Hold::Telling);
        let (this, bot) = (self.clone(), bot.to_string());
        self.see_through(async move {
            let has_arrived = AtomicBool::new(false);
            let tell = async |brain: &Brain, progress: UnboundedSender<Event>| {
                let note = |event| {
                    if event == Event::Submitted {
                        has_arrived.store(true, Relaxed);
                    }
                    // Once they've left the chat that showed the reply, it's a turn like any other.
                    let open = events.as_ref().filter(|events| !events.is_closed());
                    _ = open.unwrap_or(&progress).send(event);
                };
                brain.announce(&news, note).await
            };
            let told = match &brain {
                Ok(brain) => this.one_at_a_time(&bot, async |progress| tell(brain, progress).await).await,
                Err(error) => Err(error.clone()),
            };
            let is_shown = events.as_ref().is_some_and(|events| !events.is_closed());
            this.delivered(&bot, &news, &told, has_arrived.into_inner(), events.is_some(), is_shown);
            // The user is elsewhere, or stopped it, so it only speaks up about what doesn't work.
            if let (Ok(brain), Ok(outcome), false) = (&brain, &told, is_shown) {
                this.carry_out(outcome.orders.clone(), outcome.began, &bot, brain, Input::Spoken).await;
            }
            told
        })
        .await
    }

    fn delivered(
        self: &Rc<Self>, bot: &str, news: &News, told: &Result<Outcome>, has_arrived: bool, was_open: bool, is_shown: bool,
    ) {
        self.state.borrow_mut().holds.remove(bot);
        let is_here = self.is_open(bot);
        let is_question = news.needs_answer || told.as_ref().is_ok_and(|outcome| outcome.ending == Ending::Asking);
        let mark = if is_question { Attention::Question } else { Attention::Finished };
        match told {
            // It was deleted meanwhile, so the news is for another one.
            _ if self.now().view.roster.get(bot).is_none() => {}
            // `say` knows what they heard of it. What they talked over comes up again.
            Ok(_) if is_here && was_open => {
                if is_shown && told.as_ref().is_ok_and(|outcome| outcome.ending == Ending::Stopped) {
                    self.drop_news(news);
                }
            }
            Ok(outcome) if outcome.ending != Ending::Stopped => {
                self.drop_news(news);
                self.mention_later(bot, news, is_question);
                self.notice(bot, mark);
            }
            // The bot has it, only its reply couldn't be read.
            Err(_) if has_arrived => {
                self.drop_news(news);
                self.notice(bot, mark);
            }
            Err(Error::Unreachable(_) | Error::Closed(_)) => self.hold_news(bot),
            // A lasting fault would bring it up forever.
            _ if is_shown => self.drop_news(news),
            // The open chat says what's wrong.
            _ if is_here => {}
            _ => {
                self.state.borrow_mut().holds.insert(bot.into(), Hold::Failed);
                self.notice(bot, mark);
            }
        }
        self.look_again();
        self.pass_on_news();
        self.speak_up_when_quiet();
    }

    fn drop_news(&self, news: &News) {
        self.state.borrow_mut().news.remove_all(|it| it == news);
        self.save();
    }

    /// Keeps the news of a bot whose home can't be reached, and tries again in a while.
    fn hold_news(self: &Rc<Self>, bot: &str) {
        let hold = Hold::Away(Instant::now());
        self.state.borrow_mut().holds.insert(bot.into(), hold);
        let (this, bot) = (self.clone(), bot.to_string());
        self.spawn(async move {
            sleep(this.setup.second * AGAIN).await;
            if this.now().holds.get(&bot) == Some(&hold) {
                this.state.borrow_mut().holds.remove(&bot);
                this.pass_on_news();
                this.speak_up_when_quiet();
            }
        });
    }

    fn mention_later(&self, bot: &str, news: &News, is_question: bool) {
        let (name, thread) = {
            let state = self.now();
            let name = state.view.roster.get(bot).map(|bot| bot.name.clone());
            (name, label::take_off(&news.name, &state.labels_known()))
        };
        let what = if is_question { "a question" } else { "news" };
        self.change_all(|own| {
            if own.is_hands_free && own.likes.speaks_up {
                let who = match &name {
                    Some(name) if own.current != bot => format!("{name} has"),
                    _ => "I have".into(),
                };
                own.mentions.push((bot.into(), format!("{who} {what} about {thread}.")));
            }
        });
    }
}

impl Here {
    /// In a call they may not see the mark on the other bot. Returns whether there was anything to say.
    pub(super) fn mention_news(&self) -> bool {
        let words = {
            let own = &mut *self.seat.change_own();
            if !own.is_hands_free {
                own.mentions.clear();
            }
            if own.mentions.is_empty() {
                return false;
            }
            own.mentions.remove(0).1
        };
        self.does(Doing::Speaking);
        self.start_doing(async move |this| {
            if let Ok(mouth) = &this.own().mouth {
                mouth.start_reply();
            }
            this.say_aloud(&words);
            this.finish_talking().await;
            this.settle();
            Ok(())
        });
        true
    }
}
