//! What the user's voice means: hold-to-talk, dictation into the draft, and calls. The device's sound hears the words and
//! says the answers. See `speech`.

use std::rc::{Rc, Weak};

use guccibot_core::{
    Error, Result,
    brain::{Interruption, Kind},
    tag,
};
use jiff::{SignedDuration, Timestamp};
use tokio::{task::AbortHandle, time::sleep};

use super::{
    Bots, Change, Doing,
    answering::Message,
    seats::{Here, Sitting},
};
use crate::{
    speech::{Above, FromDevice, Manner, Moment, Order, QUIET_CALL, Report, Sentence, Stage, Take, Use},
    view::{AskId, Phase},
};

/// A call that goes on, with the microphone or without it.
pub(super) enum Call {
    Open(Take),
    /// With what ends the call when nobody comes back to it.
    Muted(Take, AbortHandle),
}

/// A device elsewhere opened its microphone, and this is what its screen asked then.
struct Begun {
    take: Take,
    asked: Option<AskId>,
}

/// A device's seat, as its sound knows it. It doesn't keep the seat.
pub(super) struct Listener {
    bots: Weak<Bots>,
    seat: Weak<Sitting>,
}

impl Listener {
    pub fn new(here: &Here) -> Self {
        Self { bots: Rc::downgrade(&here.bots), seat: Rc::downgrade(&here.seat) }
    }

    fn here(&self) -> Option<Here> {
        Some(Here { bots: self.bots.upgrade()?, seat: self.seat.upgrade()? })
    }
}

impl Above for Listener {
    fn moment(&self) -> Moment {
        self.here().map_or_else(Moment::default, |here| here.moment())
    }

    fn hear(&self, report: Report) {
        if let Some(here) = self.here() {
            here.hear(report);
        }
    }
}

impl Bots {
    pub(super) fn has_passed(&self, since: Timestamp, seconds: u32) -> bool {
        Timestamp::now().duration_since(since) > SignedDuration::try_from(self.setup.second * seconds).unwrap()
    }

    /// The user's words with the bots they called by name tagged, as they would be when typed.
    pub(super) fn tag(&self, words: &str) -> String {
        let names: Vec<_> = self.now().view.roster.bots().iter().map(|bot| bot.name.clone()).collect();
        tag::from_speech(words, &names.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

impl Here {
    /// Whether they can have a conversation by voice, or why not.
    fn can_talk(&self) -> Result<()> {
        let own = self.own();
        own.ears.clone().and(own.mouth.clone())
    }

    pub(super) fn order(&self, order: Order) {
        self.seat.speech().order(order);
    }

    /// What the device's sound has to know now.
    pub(super) fn moment(&self) -> Moment {
        let stage = match self.phase() {
            Phase::Listening => Stage::Listening,
            Phase::Thinking => Stage::Thinking,
            Phase::Speaking => Stage::Speaking,
            Phase::Loading(_) | Phase::Opening => Stage::Away,
            _ => Stage::Other,
        };
        let (state, own) = (self.now(), self.own());
        Moment {
            stage,
            is_asked: state.is_asked(&own.current),
            asked: state.open_ask(&own.current),
            is_hearing: own.is_hearing_speech,
            is_late: false,
            pause: own.likes.pause,
        }
    }

    /// The device's sound has something to tell. Nobody waits any more for words from an earlier take.
    fn hear(&self, report: Report) {
        let is_recording = |take: Take| self.own().recording == Some(take);
        let is_call = |take: Take| matches!(self.own().call, Some(Call::Open(now)) if now == take);
        match report {
            Report::GettingReady(what) => self.does(Doing::Loading(what)),
            Report::Voice(result) => {
                self.change_own().mouth = result.map_err(Error::new);
                self.tune();
            }
            Report::Microphone(is_allowed) => self.change_own().has_microphone = is_allowed,
            Report::Ears(result) => self.change_own().ears = result.map_err(Error::new),
            Report::Ready(missing) => self.is_prepared(&missing),
            Report::Level(level) => self.tell(Change::Level(level)),
            Report::Dropped(take) if is_recording(take) => {
                {
                    let own = &mut *self.change_own();
                    (own.recording, own.is_locked, own.draft.dictation) = (None, false, None);
                }
                self.settle();
            }
            Report::Locked(take) if is_recording(take) => self.change_own().is_locked = true,
            Report::MakingOut(take) if is_recording(take) => {
                self.does(if self.phase().is_dictating() { Doing::Transcribing } else { Doing::MakingOut });
                self.change_own().is_locked = false;
            }
            Report::GoesOn(take) if is_recording(take) => self.does(Doing::Recording),
            Report::SoFar(take, words) if is_recording(take) => {
                let words = self.tag(&words);
                self.change_own().draft.dictation = Some(words);
            }
            Report::Words(take, words) if is_recording(take) => self.end_recording(Ok(words)),
            Report::Failed(take, why) if is_recording(take) => self.end_recording(Err(Error::new(why))),
            Report::Listening(take) if is_call(take) => {
                if matches!(self.phase(), Phase::Ready | Phase::Listening) {
                    self.settle();
                }
            }
            Report::SpokeUp(take) if is_call(take) => _ = self.listen_to_them(),
            Report::Nobody(take) if is_call(take) => self.change_own().is_hearing_speech = false,
            Report::Words(take, words) if is_call(take) => {
                // A device elsewhere may not know yet what goes on here.
                let is_hearing = self.own().is_hearing_speech;
                if is_hearing || !words.is_empty() && self.listen_to_them() {
                    self.change_own().is_hearing_speech = false;
                    if words.is_empty() { self.settle() } else { self.reply(self.spoken(words)) }
                }
            }
            Report::Aside(take, words) if is_call(take) => {
                if !self.moment().goes_on_after(&words) {
                    self.hear(Report::Words(take, words));
                }
            }
            Report::Quiet(take) if is_call(take) => self.end_quiet_call(),
            Report::Failed(take, why) if is_call(take) => self.fail(Error::new(why)),
            Report::Broke => self.break_down(),
            _ => {}
        }
    }

    /// A device elsewhere tells what its user did there. It opened its own microphone, and closes it when it's of no use.
    pub(super) fn came(&self, word: FromDevice) {
        let take = match word {
            FromDevice::Began { take, to, asked } => {
                match to {
                    Use::Talk if self.own().call.is_none() => self.record(Some(Begun { take, asked })),
                    Use::Talk => {}
                    Use::Dictation => self.dictate(Some(take)),
                    Use::Call => self.go_hands_free(true, Some(Begun { take, asked })),
                }
                take
            }
            FromDevice::Muted(take) => {
                self.mute(true, Some(take));
                take
            }
            FromDevice::Unmuted(take) => {
                self.mute(false, Some(take));
                take
            }
            FromDevice::HungUp => return self.hang_up(),
            FromDevice::CutIn if self.own().call.is_some() => return self.talk(),
            FromDevice::CutIn | FromDevice::Spoken(_) => return,
            FromDevice::Report(report) => return self.hear(report),
        };
        let is_wanted = {
            let own = self.own();
            own.recording == Some(take) || matches!(own.call, Some(Call::Open(now) | Call::Muted(now, _)) if now == take)
        };
        if !is_wanted {
            self.order(Order::StopListening(take));
        }
    }

    /// What the user said, which can answer what they were asked here.
    fn spoken(&self, words: String) -> Message {
        Message::spoken(words, self.own().asked)
    }

    /// They begin to talk, with this on the screen. Returns the take, when it has one already.
    fn begins(&self, begun: Option<Begun>) -> Option<Take> {
        let asked = match &begun {
            Some(begun) => begun.asked,
            None => self.now().open_ask(&self.current()),
        };
        self.seat.change_own().asked = asked;
        begun.map(|begun| begun.take)
    }

    fn next_take(&self) -> Take {
        let own = &mut *self.seat.change_own();
        own.last_take += 1;
        own.last_take
    }

    /// Opens the microphone in place of any recording before, unless that has `begun` on a device elsewhere.
    fn listen(&self, to: Use, begun: Option<Take>) {
        let take = begun.unwrap_or_else(|| self.next_take());
        // It may tell of this take right away.
        if to == Use::Call {
            self.seat.change_own().call = Some(Call::Open(take));
        } else {
            self.seat.change_own().recording = Some(take);
        }
        if begun.is_none() {
            self.order(Order::Listen { take, to });
        }
    }

    /// Nobody wants what was recorded any more, nor its words.
    pub(super) fn drop_recording(&self) {
        let take = {
            let own = &mut *self.seat.change_own();
            own.is_locked = false;
            own.recording.take()
        };
        if let Some(take) = take {
            self.order(Order::StopListening(take));
        }
    }

    /// The words are there, or there won't be any.
    fn end_recording(&self, result: Result<String>) {
        {
            let own = &mut *self.change_own();
            (own.recording, own.is_locked) = (None, false);
        }
        if self.phase().is_dictating() {
            self.accept(result.map(|words| self.tag(&words)));
            return self.settle();
        }
        match result {
            Ok(words) if words.is_empty() => self.settle(),
            Ok(words) => self.reply(self.spoken(words)),
            Err(error) => self.fail(error),
        }
    }

    /// Keeps the microphone ready for the next recording, if the user wants that. Mute really lets go of it, and so does going
    /// to another home.
    pub(super) fn keep_ready(&self) {
        let is_wanted = {
            let own = self.own();
            own.likes.keeps_ready && !own.is_elsewhere && own.has_microphone && !own.is_muted && own.ears.is_ok()
        };
        self.order(Order::StandBy(is_wanted));
    }

    // MARK: Hold-to-talk

    /// Records until `send_recording`. In a call it's listening already, so this only makes the bot stop talking.
    pub(super) fn talk(&self) {
        if self.own().is_locked {
            return self.send_recording();
        }
        if self.phase() == Phase::Thinking {
            let recording = self.own().recording;
            recording.into_iter().for_each(|take| self.order(Order::GoOn(take)));
            if self.is_recording() {
                // They go on before the last recording was over.
                return;
            }
        }
        self.record(None);
    }

    fn record(&self, begun: Option<Begun>) {
        let (phase, is_call) = (self.phase(), self.own().call.is_some());
        let is_recording = phase == Phase::Listening && !is_call;
        if !phase.is_open() || phase.is_dictating() || is_recording {
            return;
        }
        if let Err(why) = self.can_talk() {
            return self.problem(why.to_string());
        }
        if is_call {
            let bot = self.current();
            if !self.is_for_another(&bot) {
                self.told(&bot, true);
            }
            self.cut_in(true);
            return self.settle();
        }
        self.cut_in(true);
        self.does(Doing::Recording);
        self.change_own().problem = None;
        self.get_ready();
        let take = self.begins(begun);
        self.listen(Use::Talk, take);
    }

    /// The key was let go. After two taps the recording goes on until the next one.
    pub(super) fn send_recording(&self) {
        if self.is_recording() {
            self.let_go_of_key();
        }
    }

    fn let_go_of_key(&self) {
        let recording = self.own().recording;
        recording.into_iter().for_each(|take| self.order(Order::LetGo(take)));
    }

    /// For the bot, with the hotkey. A call only listens.
    fn is_recording(&self) -> bool {
        self.phase() == Phase::Listening && !self.own().is_hands_free
    }

    pub(super) fn cancel_recording(&self) {
        if self.is_recording() {
            self.stop_doing();
            self.settle();
        }
    }

    /// Stops a reply part way, and remembers how far it got so the brain knows too.
    pub(super) fn cut_in(&self, trim_to_heard: bool) {
        let (bot, phase, heard) = (self.current(), self.phase(), self.heard_of_reply());
        if !self.is_for_another(&bot) {
            let state = &mut *self.change();
            let chat = state.chat(&bot);
            let last = chat.lines.iter_mut().flatten().last();
            match phase {
                Phase::Thinking if last.as_ref().is_some_and(|line| line.kind == Kind::User && chat.spoken == Some(line.id)) => {
                    chat.interruption = Some(Interruption::StillTalking);
                }
                Phase::Thinking | Phase::Speaking => {
                    if trim_to_heard
                        && let Some(line) = last.filter(|line| line.kind != Kind::User && !heard.is_empty())
                        && line.text.len() > heard.len()
                        && line.text.starts_with(&heard)
                    {
                        line.text = format!("{heard} …");
                    }
                    chat.interruption = Some(Interruption::TalkedOver { heard });
                }
                _ => {}
            }
        }
        self.interrupt();
    }

    pub(super) fn heard_of_reply(&self) -> String {
        self.seat.speech().heard_of_reply()
    }

    /// What the bot says from now on is another reply.
    pub(super) fn start_reply(&self) {
        self.seat.speech().start_reply();
    }

    #[cfg(feature = "direct")]
    pub(super) fn say_private(&self, words: &str) {
        self.say_as(Manner::Private, words);
    }

    pub(super) fn say_aloud(&self, words: &str) {
        self.say_as(Manner::Usual, words);
    }

    /// With the voice that it's tuned to.
    pub(super) fn say_as(&self, manner: Manner, words: &str) {
        let sentence = {
            let own = self.own();
            own.mouth.is_ok().then(|| Sentence { words: words.into(), voice: own.voice.clone(), speed: own.speed, manner })
        };
        if let Some(sentence) = sentence {
            self.order(Order::Say(sentence));
        }
    }

    pub(super) fn stop_talking(&self) {
        self.order(Order::StopTalking);
    }

    /// Waits until this bot has said it all here. Whoever went on to another one doesn't listen to it any more.
    pub(super) async fn hear_out(&self, bot: &str) {
        if self.is_at(bot) {
            self.finish_talking().await;
        }
    }

    /// Waits until nothing is being said here.
    pub(super) async fn finish_talking(&self) {
        let done = self.seat.speech().finish();
        done.await;
    }

    // MARK: Dictation

    /// The chat's microphone only edits the draft. In particular, letting go of the hotkey must never send it.
    pub(super) fn start_dictation(&self) {
        self.dictate(None);
    }

    fn dictate(&self, begun: Option<Take>) {
        let is_free = {
            let own = self.own();
            own.has_microphone && !own.is_hands_free && !own.draft.is_sending
        };
        if self.phase() != Phase::Ready || !is_free {
            return;
        }
        let ears = self.own().ears.clone();
        if let Err(why) = ears {
            return self.problem(why.to_string());
        }
        self.does(Doing::Dictating);
        {
            let draft = &mut self.change_own().draft;
            (draft.problem, draft.dictation) = (None, Some(String::new()));
        }
        self.listen(Use::Dictation, begun);
    }

    /// Adds the words to the draft, or the last preview when that's all there is.
    fn accept(&self, result: Result<String>) {
        let draft = &mut self.change_own().draft;
        let preview = draft.dictation.take().unwrap_or_default();
        let words = match result {
            Ok(words) if !words.is_empty() => words,
            result => {
                draft.problem = Some(match result {
                    _ if !preview.is_empty() => "I couldn’t finish transcribing. Check the preview before sending.".into(),
                    Err(error) => error.to_string(),
                    Ok(_) => "I didn’t hear any words. Try dictating again.".into(),
                });
                preview
            }
        };
        if !words.is_empty() {
            if draft.text.ends_with(|last: char| !last.is_whitespace()) {
                draft.text.push(' ');
            }
            draft.text += &words;
            draft.revision += 1;
        }
    }

    pub(super) fn finish_dictation(&self) {
        if self.phase() == Phase::Dictating {
            self.let_go_of_key();
        }
    }

    pub(super) fn cancel_dictation(&self) {
        if self.phase().is_dictating() {
            self.discard_dictation();
            self.settle();
        }
    }

    pub(super) fn discard_dictation(&self) {
        self.stop_doing();
        self.change_own().draft.dictation = None;
    }

    // MARK: Calls

    pub(super) fn set_hands_free(&self, on: bool) {
        self.go_hands_free(on, None);
    }

    fn go_hands_free(&self, on: bool, begun: Option<Begun>) {
        if self.phase().is_dictating() || !self.now().is_up() || on == self.own().is_hands_free {
            return;
        }
        if let Err(why) = self.can_talk() {
            return self.problem(why.to_string());
        }
        {
            let own = &mut *self.change_own();
            (own.is_hands_free, own.is_muted) = (on, false);
        }
        self.keep_ready();
        let is_listening = self.phase() == Phase::Listening;
        if on {
            self.get_ready();
            // A recording under way makes way for the call.
            if is_listening {
                self.interrupt();
            }
            let take = self.begins(begun);
            self.listen(Use::Call, take);
        } else {
            self.leave_call();
            if is_listening {
                self.settle();
            }
        }
    }

    pub(super) fn hang_up(&self) {
        if !self.own().is_hands_free {
            return;
        }
        let bot = self.current();
        let is_busy = matches!(self.phase(), Phase::Thinking | Phase::Speaking);
        // Another device may wait for it, or see it.
        let is_seen = self.others_at(&bot).iter().any(|here| here.seat.is_here());
        let goes_on = is_busy && (is_seen || self.is_for_another(&bot));
        if goes_on {
            self.let_go();
        } else if is_busy {
            self.stop();
        }
        self.set_hands_free(false);
        if goes_on {
            self.settle();
        }
    }

    /// Mute lets go of the microphone and of what they were saying. The bot can go on talking.
    pub(super) fn toggle_mute(&self) {
        let is_muted = !self.own().is_muted;
        self.mute(is_muted, None);
    }

    fn mute(&self, is_muted: bool, begun: Option<Take>) {
        if !self.own().is_hands_free || self.own().is_muted == is_muted {
            return;
        }
        self.change_own().is_muted = is_muted;
        // Unmuted, the call has the microphone, and standing by can wait for its end.
        if is_muted {
            self.keep_ready();
        }
        self.leave_call();
        if !is_muted {
            return self.listen(Use::Call, begun);
        }
        // The call goes on, and so does the time until it ends by itself.
        let this = self.clone();
        let call = self.spawn(async move {
            let since = Timestamp::now();
            while !this.has_passed(since, QUIET_CALL) {
                sleep(this.setup.second).await;
            }
            this.end_quiet_call();
        });
        let take = begun.unwrap_or_else(|| self.next_take());
        self.seat.change_own().call = Some(Call::Muted(take, call));
        self.speak_up_when_quiet();
    }

    /// Stops listening, but not what the bot is doing.
    pub(super) fn leave_call(&self) {
        let call = {
            let own = &mut *self.change_own();
            own.is_hearing_speech = false;
            own.call.take()
        };
        match call {
            Some(Call::Open(take)) => self.order(Order::StopListening(take)),
            Some(Call::Muted(take, until_it_ends)) => {
                until_it_ends.abort();
                self.order(Order::StopListening(take));
            }
            None => {}
        }
    }

    fn end_quiet_call(&self) {
        self.problem("I turned hands-free off after five quiet minutes.");
        self.set_hands_free(false);
    }

    /// Someone began to talk in the call, and means it. Returns whether the bot can hear them now.
    fn listen_to_them(&self) -> bool {
        if self.own().is_hearing_speech {
            return true;
        }
        if self.moment().stage == Stage::Away {
            return false;
        }
        self.cut_in(true);
        {
            let own = &mut *self.change_own();
            own.rests();
            (own.problem, own.is_hearing_speech) = (None, true);
        }
        self.get_ready();
        true
    }
}
