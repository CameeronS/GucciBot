//! What's going on, in three parts that change by themselves: the home starts, a bot works and a device does something
//! with its user. The page sees all of it as one [`Phase`].

use super::{Bots, State};
use crate::view::Phase;

/// How far the home is with starting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Start {
    Loading(String),
    /// A new install, until the user has chosen what runs the bots.
    #[cfg_attr(not(feature = "direct"), allow(dead_code))]
    Choosing,
    Done,
    Broken(String),
}

/// What a bot does in its chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Work {
    /// Such as starting over. Nobody can talk to it meanwhile.
    Loading(String),
    /// Its chat is being read. Everything else goes on as usual.
    Opening,
    Thinking,
}

/// What a device does with its user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Doing {
    /// Getting its voice or ears.
    Loading(String),
    /// For the bot, with the hotkey. A call only listens.
    Recording,
    /// Turning the recording into words.
    MakingOut,
    /// Taking down words for the draft.
    Dictating,
    Transcribing,
    Speaking,
}

impl Bots {
    pub(super) fn starts(&self, start: Start) {
        {
            let state = &mut *self.change();
            state.chats.values_mut().for_each(|chat| chat.work = None);
            // It counts once the bots are no longer held.
            #[cfg(feature = "direct")]
            if let Some(hold) = &mut state.hold {
                hold.before = start;
            } else {
                state.start = start;
            }
            #[cfg(not(feature = "direct"))]
            {
                state.start = start;
            }
        }
        self.change_all(|own| {
            own.stops_doing();
            own.is_on_the_line = false;
        });
    }
}

impl State {
    pub(super) fn is_up(&self) -> bool {
        self.start == Start::Done
    }

    /// Whether the app knows what runs the bots, so a device can get ready while the first one wakes up.
    pub(super) fn knows_models(&self) -> bool {
        !self.models.is_empty() && matches!(self.start, Start::Loading(_) | Start::Done)
    }

    pub(super) fn work_of(&self, bot: &str) -> Option<&Work> {
        self.chats.get(bot)?.work.as_ref()
    }
}

pub(super) fn seen(start: &Start, work: Option<&Work>, doing: Option<&Doing>, is_on_the_line: bool) -> Phase {
    match (start, doing, work) {
        (Start::Broken(why), ..) => Phase::Broken(why.clone()),
        (Start::Choosing, ..) => Phase::Choosing,
        // The device gets its voice while the home starts, and that takes longest.
        (_, Some(Doing::Loading(what)), _) | (Start::Loading(what), ..) => Phase::Loading(what.clone()),
        (Start::Done, Some(Doing::Recording), _) => Phase::Listening,
        (Start::Done, Some(Doing::Dictating), _) => Phase::Dictating,
        (Start::Done, Some(Doing::Transcribing), _) => Phase::Transcribing,
        (Start::Done, Some(Doing::Speaking), _) => Phase::Speaking,
        (Start::Done, Some(Doing::MakingOut), _) | (Start::Done, None, Some(Work::Thinking)) => Phase::Thinking,
        (Start::Done, None, Some(Work::Loading(what))) => Phase::Loading(what.clone()),
        (Start::Done, None, Some(Work::Opening)) => Phase::Opening,
        (Start::Done, None, None) if is_on_the_line => Phase::Listening,
        (Start::Done, None, None) => Phase::Ready,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_sees_what_matters_most_now() {
        let what = || "Getting the voice ready…".to_string();
        let starting = Start::Loading("Starting up…".into());
        assert_eq!(seen(&starting, None, None, false), Phase::Loading("Starting up…".into()));
        assert_eq!(seen(&starting, None, Some(&Doing::Loading(what())), false), Phase::Loading(what()));
        assert_eq!(seen(&Start::Choosing, None, Some(&Doing::Loading(what())), false), Phase::Choosing);
        let broken = Start::Broken("No provider".into());
        assert_eq!(seen(&broken, Some(&Work::Thinking), Some(&Doing::Speaking), true), Phase::Broken("No provider".into()));

        let done = |work, doing, is_on_the_line| seen(&Start::Done, work, doing, is_on_the_line);
        assert_eq!(done(None, None, false), Phase::Ready);
        assert_eq!(done(None, None, true), Phase::Listening);
        assert_eq!(done(Some(&Work::Thinking), None, true), Phase::Thinking);
        // The bot goes on with its turn while it says the first sentences.
        assert_eq!(done(Some(&Work::Thinking), Some(&Doing::Speaking), true), Phase::Speaking);
        assert_eq!(done(Some(&Work::Opening), None, true), Phase::Opening);
        assert_eq!(done(None, Some(&Doing::MakingOut), false), Phase::Thinking);
    }
}
