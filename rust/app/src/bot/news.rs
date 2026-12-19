//! What the threads did, told in the chat of the bot whose thread it is.

use std::rc::Rc;

use t3bot_core::{
    Error, Result,
    brain::{Ending, Outcome},
    label,
    roster::Profile,
    watcher::News,
};
use tokio::time::sleep;

use super::{Bots, State};
use crate::view::{Attention, Phase};

/// How many seconds until a bot whose home couldn't be reached is told again.
const AGAIN: u32 = 120;

/// Why a bot isn't told any news right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hold {
    /// It's being told some.
    Telling,
    /// It couldn't be told. The news stays until the user opens its chat, or its home may be back.
    Failed,
}

/// Whether the bot's home may be back later.
pub(super) fn may_pass(error: &Error) -> bool {
    matches!(error, Error::Unreachable(_) | Error::Closed(_))
}

impl State {
    /// The bot that started the thread, even when another one passed something on to it since. Without it, the bot that
    /// did, and then the first one.
    fn owner_of(&self, news: &News) -> &str {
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

    /// The user opened this bot's chat, so it's worth another try.
    pub(super) fn try_news_again(&mut self, bot: &str) {
        self.holds.retain(|it, hold| it != bot || *hold == Hold::Telling);
    }
}

impl Bots {
    /// Tells the other bots their news in their own chats, while the user carries on with this one.
    pub(super) fn pass_on_news(self: &Rc<Self>) {
        // Until it has started, it can't reach them.
        while self.now().brain.is_some() {
            let next = {
                let state = self.now();
                state.view.roster.others().into_iter().find_map(|bot| Some((bot.clone(), state.news_for(&bot.id)?.clone())))
            };
            let Some((bot, news)) = next else { return };
            self.state.borrow_mut().holds.insert(bot.id.clone(), Hold::Telling);
            let this = self.clone();
            self.spawn(async move { this.tell_owner(bot, news).await });
        }
    }

    async fn tell_owner(self: &Rc<Self>, bot: Profile, news: News) {
        let told = self.announce_to(&bot, &news).await;
        self.state.borrow_mut().holds.remove(&bot.id);
        // It may have been deleted meanwhile, and then the news is for another one.
        let is_there = self.now().view.roster.get(&bot.id).is_some();
        match told {
            _ if !is_there => {}
            Ok(outcome) => {
                let is_question = news.needs_answer || outcome.ending == Ending::Asking;
                {
                    let state = &mut *self.state.borrow_mut();
                    state.news.remove_all(|it| *it == news);
                    if state.view.is_hands_free && state.view.speaks_up {
                        let thread = label::take_off(&news.name, &state.labels_known());
                        let what = if is_question { "a question" } else { "news" };
                        state.mentions.push((bot.id.clone(), format!("{} has {what} about {thread}.", bot.name)));
                    }
                }
                self.save();
                self.notice(&bot.id, if is_question { Attention::Question } else { Attention::Finished });
            }
            Err(error) => {
                eprintln!("T3Bot couldn't tell a bot about its thread: {error}");
                if may_pass(&error) {
                    self.hold_news(&bot.id);
                } else {
                    self.state.borrow_mut().holds.insert(bot.id.clone(), Hold::Failed);
                    self.notice(&bot.id, if news.needs_answer { Attention::Question } else { Attention::Finished });
                }
            }
        }
        self.look_again();
        self.pass_on_news();
        self.speak_up_when_quiet();
        // They may have opened this chat meanwhile, and be in the middle of something there.
        let is_busy = || self.now().current() == bot.id && !matches!(self.now().view.phase, Phase::Ready | Phase::Listening);
        while is_busy() {
            sleep(self.setup.second / 4).await;
        }
        self.show_latest(&bot.id).await;
    }

    async fn announce_to(self: &Rc<Self>, bot: &Profile, news: &News) -> Result<Outcome> {
        let brain = self.brain_of(bot)?;
        let outcome = self.one_at_a_time(&bot.id, async || brain.announce(news, |_| ()).await).await?;
        self.wake(&bot.id, &brain).await?;
        match outcome.ending {
            Ending::Stopped => Err(Error::new("It stopped before it finished.")),
            _ => Ok(outcome),
        }
    }

    /// Keeps the news of a bot whose home can't be reached, and tries again in a while.
    pub(super) fn hold_news(self: &Rc<Self>, bot: &str) {
        self.state.borrow_mut().holds.insert(bot.into(), Hold::Failed);
        let (this, bot) = (self.clone(), bot.to_string());
        self.spawn(async move {
            sleep(this.setup.second * AGAIN).await;
            this.state.borrow_mut().try_news_again(&bot);
            this.pass_on_news();
            this.speak_up_when_quiet();
        });
    }

    /// In a call they may not see the mark on the other bot. Returns whether there was anything to say.
    pub(super) fn mention_news(self: &Rc<Self>) -> bool {
        let words = {
            let state = &mut *self.state.borrow_mut();
            let current = state.view.roster.current().id.clone();
            state.mentions.retain(|(bot, _)| state.view.is_hands_free && *bot != current);
            if state.mentions.is_empty() {
                return false;
            }
            state.mentions.remove(0).1
        };
        self.change().view.phase = Phase::Speaking;
        self.start_turn(async move |this| {
            if let Ok(mouth) = &this.now().mouth {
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
