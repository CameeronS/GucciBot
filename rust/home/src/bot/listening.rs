//! The user's voice: hold-to-talk, dictation into the draft, and calls.

use std::{
    cell::{Cell, RefCell},
    mem,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use guccibot_core::{
    Error, Result,
    brain::{Interruption, Kind},
    manners, tag,
};
use jiff::{SignedDuration, Timestamp};
use tokio::{
    sync::{Notify, mpsc as queue, oneshot},
    time::{sleep, timeout, timeout_at},
};

use super::{Bots, Change, Doing, answering::Message, elsewhere, mouth::Mouth, seats::Here};
use crate::{
    view::{Pause, Phase},
    voice::{BLOCK, ENOUGH_VOICE, Ears, Heard, Line, RATE, Step, TurnDetector, is_complete, level, words},
};

/// Anything shorter is a key hit by accident, or half of a double tap.
const TOO_SHORT: usize = RATE * 3 / 10;
/// Two minutes is plenty for one turn, and stops a noisy room from going on forever.
const TOO_LONG: usize = RATE * 120;
/// How many quiet seconds end a call.
const QUIET_CALL: u32 = 300;
/// With a microphone that stopped by itself, nobody would ever end the recording.
const LOST: &str = "I lost the microphone. Try again.";

// MARK: The microphone

/// Opens and closes the microphone one after the other on a thread of its own, because that can take a while.
pub struct Microphone {
    asks: mpsc::Sender<Ask>,
    private_playback: Arc<AtomicUsize>,
    /// The last one, which may be over.
    recording: RefCell<Rc<Recording>>,
    /// When the key was last let go right after it was pressed.
    tapped: Cell<Option<Instant>>,
}

enum Ask {
    Open { is_call: bool, heard: Heard, done: oneshot::Sender<Result<Vec<f32>>> },
    Close,
}

/// One use of the microphone, from before it opens.
struct Recording {
    is_open: Cell<bool>,
    since: Instant,
    /// The key was pressed right after a tap.
    is_second: bool,
    /// How many samples there are since the key was pressed.
    count: Arc<AtomicUsize>,
    /// How many there were when the key was let go, and when that was. It then goes on for a moment.
    let_go: Cell<Option<(usize, Instant)>>,
    changed: Notify,
}

/// What an open microphone hears, until it's closed.
struct Sound {
    recording: Rc<Recording>,
    coming: queue::UnboundedReceiver<Vec<f32>>,
    piece: Vec<f32>,
    /// How many samples are from before the key was pressed.
    before: usize,
}

impl Recording {
    fn new(is_second: bool) -> Rc<Self> {
        Rc::new(Self {
            is_open: Cell::new(false),
            since: Instant::now(),
            is_second,
            count: Arc::default(),
            let_go: Cell::new(None),
            changed: Notify::new(),
        })
    }

    /// The microphone may take a moment to open, so a press counts for as long as either of them says.
    fn is_tap(&self, second: Duration) -> bool {
        self.count.load(SeqCst) <= TOO_SHORT && self.since.elapsed() <= second * 3 / 10
    }
}

impl Sound {
    /// The next tenth of a second. It loses nothing when it's stopped half way.
    async fn next(&mut self) -> Option<Vec<f32>> {
        while self.piece.len() < RATE / 10 {
            let Some(more) = self.coming.recv().await else { break };
            self.piece.extend(more);
        }
        Some(mem::take(&mut self.piece)).filter(|piece| !piece.is_empty())
    }
}

impl Microphone {
    pub fn new(line: Arc<dyn Line>) -> Self {
        let (asks, asked) = mpsc::channel();
        let work = move || {
            for ask in asked {
                match ask {
                    Ask::Open { is_call, heard, done } => _ = done.send(line.listen(is_call, heard).map_err(Error::new)),
                    Ask::Close => line.stop_listening(),
                }
            }
            line.stop_listening();
        };
        thread::Builder::new().name("microphone".into()).spawn(work).expect("a thread for the microphone");
        Self { asks, private_playback: Arc::default(), recording: RefCell::new(Recording::new(false)), tapped: Cell::default() }
    }

    fn now(&self) -> Rc<Recording> {
        self.recording.borrow().clone()
    }

    /// Starts a recording, which `open` then opens the microphone for. They may let go of the key before that.
    fn begin(&self, is_second: bool) -> Rc<Recording> {
        let new = Recording::new(is_second);
        // The line closes the microphone for it by itself.
        self.recording.replace(new.clone()).is_open.set(false);
        new
    }

    async fn open(&self, is_call: bool, recording: Rc<Recording>) -> Result<Sound> {
        let (feed, coming) = queue::unbounded_channel();
        let count = recording.count.clone();
        let private = self.private_playback.clone();
        let heard = move |sound: &[f32]| {
            count.fetch_add(sound.len(), SeqCst);
            // Discard at capture, before queued samples can outlive playback.
            _ = feed.send(if private.load(SeqCst) == 0 { sound.to_vec() } else { vec![0.0; sound.len()] });
        };
        let (done, result) = oneshot::channel();
        recording.is_open.set(true);
        _ = self.asks.send(Ask::Open { is_call, heard: Box::new(heard), done });
        match result.await {
            Ok(Ok(piece)) => Ok(Sound { recording, coming, before: piece.len(), piece }),
            Ok(Err(error)) => {
                recording.is_open.set(false);
                Err(error)
            }
            Err(_) => Err(Error::new(LOST)),
        }
    }

    /// Returns whether it was open.
    fn close(&self) -> bool {
        self.now().is_open.replace(false) && self.asks.send(Ask::Close).is_ok()
    }

    /// The recording goes on until the last word is in.
    fn let_go(&self) {
        let now = self.now();
        now.let_go.set(Some((now.count.load(SeqCst), Instant::now())));
        now.changed.notify_one();
    }
}

impl Pause {
    fn seconds(self) -> f64 {
        match self {
            Pause::Short => 0.75,
            Pause::Normal => 1.0,
            Pause::Long => 2.0,
        }
    }
}

async fn make_out(ears: &Arc<dyn Ears>, sound: Vec<f32>) -> Result<String> {
    let ears = ears.clone();
    elsewhere(move || words(&ears, &sound)).await.map_err(Error::new)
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
    /// Both halves of a conversation by voice, or why that can't be.
    fn ears_and_mouth(&self) -> Result<(Arc<dyn Ears>, Rc<Mouth>)> {
        let own = self.own();
        Ok((own.ears.clone()?, own.mouth.clone()?))
    }

    pub(super) fn close_microphone(&self) {
        if self.own().is_locked {
            self.change_own().is_locked = false;
        }
        if self.device().microphone.close() {
            self.tell(Change::Level(None));
        }
    }

    /// Keeps the microphone ready for the next recording, if the user wants that. Mute really lets go of it.
    pub(super) fn keep_ready(&self) {
        let is_wanted = {
            let own = self.own();
            own.likes.keeps_ready && own.has_microphone && !own.is_muted && own.ears.is_ok()
        };
        self.device().senses.line.stand_by(is_wanted);
    }

    fn show_level(&self, piece: &[f32]) {
        if self.device().microphone.now().is_open.get() {
            self.tell(Change::Level(Some(level(piece))));
        }
    }

    /// Adds what the microphone hears until the recording is over, and closes it then. Returns whether someone
    /// ended it, rather than the microphone.
    async fn record(&self, mut sound: Sound, all: &RefCell<Vec<f32>>, mut heard: impl FnMut(&[f32])) -> bool {
        let recording = sound.recording.clone();
        loop {
            let piece = match recording.let_go.get() {
                None => tokio::select! {
                    piece = sound.next() => piece,
                    () = recording.changed.notified() => continue,
                },
                // The microphone may have gone quiet altogether.
                Some((_, at)) => timeout_at((at + self.setup.second * 7 / 10).into(), sound.next()).await.unwrap_or(None),
            };
            let Some(piece) = piece else { break };
            if recording.let_go.get().is_none() {
                self.show_level(&piece);
            }
            heard(&piece);
            let mut all = all.borrow_mut();
            all.extend(piece);
            if recording.let_go.get().is_some_and(|(count, _)| is_complete(&all, sound.before + count)) {
                break;
            }
        }
        let is_lost = recording.is_open.get() && recording.let_go.get().is_none();
        // Something else may use the microphone by now.
        if recording.is_open.get() {
            self.close_microphone();
        }
        !is_lost
    }

    // MARK: Hold-to-talk

    /// Records until `send_recording`. In a call it's listening already, so this only makes the bot stop talking.
    pub(super) fn talk(&self) {
        if self.own().is_locked {
            return self.send_recording();
        }
        let device = self.device();
        let recording = device.microphone.now();
        if self.phase() == Phase::Thinking && recording.is_open.get() && recording.let_go.take().is_some() {
            // They go on before the last recording was over.
            return self.does(Doing::Recording);
        }
        let (phase, is_call) = (self.phase(), self.own().call.is_some());
        let is_recording = phase == Phase::Listening && !is_call;
        if !phase.is_open() || phase.is_dictating() || is_recording {
            return;
        }
        let (ears, _) = match self.ears_and_mouth() {
            Ok(both) => both,
            Err(why) => return self.problem(why.to_string()),
        };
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
        let is_second = device.microphone.tapped.take().is_some_and(|at| at.elapsed() <= self.setup.second * 3 / 10);
        let recording = device.microphone.begin(is_second);
        self.start_doing(async move |this| {
            let (sound, all) = (device.microphone.open(false, recording).await?, RefCell::default());
            if !this.record(sound, &all, |_| ()).await {
                return Err(Error::new(LOST));
            }
            let text = make_out(&ears, all.take()).await?;
            if text.is_empty() {
                this.settle()
            } else {
                this.reply(Message::spoken(text))
            }
            Ok(())
        });
    }

    /// The key was let go. After two taps the recording goes on until the next one.
    pub(super) fn send_recording(&self) {
        if !self.is_recording() {
            return;
        }
        let microphone = &self.device().microphone;
        let recording = microphone.now();
        if self.own().is_locked || !recording.is_tap(self.setup.second) {
            self.does(Doing::MakingOut);
            self.change_own().is_locked = false;
            microphone.let_go();
        } else if recording.is_second {
            self.change_own().is_locked = true;
        } else {
            self.cancel_recording();
            microphone.tapped.set(Some(Instant::now()));
        }
    }

    /// For the bot, with the hotkey. A call only listens.
    fn is_recording(&self) -> bool {
        self.phase() == Phase::Listening && !self.own().is_hands_free
    }

    pub(super) fn cancel_recording(&self) {
        if self.is_recording() {
            self.stop_doing();
            self.close_microphone();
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
        self.own().mouth.as_ref().map(|mouth| mouth.heard_of_reply()).unwrap_or_default()
    }

    #[cfg(feature = "direct")]
    pub(super) fn say_private(&self, words: &str) {
        let Ok(mouth) = self.own().mouth.clone() else { return };
        let playing = self.device().microphone.private_playback.clone();
        playing.fetch_add(1, SeqCst);
        mouth.say_private(words);
        self.spawn(async move {
            mouth.finish().await;
            // Allow the speaker and microphone buffers to drain.
            sleep(Duration::from_millis(200)).await;
            playing.fetch_sub(1, SeqCst);
        });
    }

    pub(super) fn say_aloud(&self, words: &str) {
        if let Ok(mouth) = &self.own().mouth {
            mouth.say(words);
        }
    }

    /// Waits until the bot is done talking.
    pub(super) async fn finish_talking(&self) {
        let mouth = self.own().mouth.clone();
        if let Ok(mouth) = mouth {
            mouth.finish().await;
        }
    }

    // MARK: Dictation

    /// The chat's microphone only edits the draft. In particular, letting go of the hotkey must never send it.
    pub(super) fn start_dictation(&self) {
        let is_free = {
            let own = self.own();
            own.has_microphone && !own.is_hands_free && !own.draft.is_sending
        };
        if self.phase() != Phase::Ready || !is_free {
            return;
        }
        let ears = self.own().ears.clone();
        let ears = match ears {
            Ok(ears) => ears,
            Err(why) => return self.problem(why.to_string()),
        };
        self.does(Doing::Dictating);
        {
            let draft = &mut self.change_own().draft;
            (draft.problem, draft.dictation) = (None, Some(String::new()));
        }
        let device = self.device();
        let recording = device.microphone.begin(false);
        self.start_doing(async move |this| {
            match device.microphone.open(false, recording).await {
                Ok(sound) => {
                    let result = this.take_down(sound, ears).await;
                    this.accept(result);
                }
                Err(error) => {
                    let draft = &mut this.change_own().draft;
                    (draft.problem, draft.dictation) = (Some(error.to_string()), None);
                }
            }
            this.settle();
            Ok(())
        });
    }

    /// Shows the words so far in the draft, and returns all of them once the microphone closes.
    async fn take_down(&self, sound: Sound, ears: Arc<dyn Ears>) -> Result<String> {
        let (all, is_new) = (RefCell::new(vec![]), Cell::new(false));
        let record = self.record(sound, &all, |piece| is_new.set(is_new.get() || level(piece) > 0.05));
        let preview = async {
            loop {
                sleep(self.setup.second * 17 / 20).await;
                if !is_new.replace(false) {
                    continue;
                }
                let so_far = all.borrow().clone();
                if let Ok(words) = make_out(&ears, so_far).await
                    && !words.is_empty()
                {
                    let words = self.tag(&words);
                    self.change_own().draft.dictation = Some(words);
                }
            }
        };
        tokio::select! {
            // A microphone that's gone ends it too, and then there's still everything up to there.
            _ = record => {}
            () = preview => {}
        }
        self.does(Doing::Transcribing);
        let all = all.take();
        if all.len() <= TOO_SHORT { Ok(String::new()) } else { make_out(&ears, all).await.map(|words| self.tag(&words)) }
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
            self.does(Doing::Transcribing);
            self.device().microphone.let_go();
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
        self.close_microphone();
        self.change_own().draft.dictation = None;
    }

    // MARK: Calls

    pub(super) fn set_hands_free(&self, on: bool) {
        if self.phase().is_dictating() || !self.now().is_up() || on == self.own().is_hands_free {
            return;
        }
        if let Err(why) = self.ears_and_mouth() {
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
            self.take_call();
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
        if !self.own().is_hands_free {
            return;
        }
        let is_muted = !self.own().is_muted;
        self.change_own().is_muted = is_muted;
        // Unmuted, the call has the microphone, and standing by can wait for its end.
        if is_muted {
            self.keep_ready();
        }
        self.leave_call();
        if !is_muted {
            return self.take_call();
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
        self.seat.change_own().call = Some(call);
        self.speak_up_when_quiet();
    }

    fn take_call(&self) {
        let this = self.clone();
        let call = self.spawn(async move {
            if let Err(error) = this.listen().await {
                this.fail(error);
            }
        });
        self.seat.change_own().call = Some(call);
    }

    /// Stops listening, but not what the bot is doing.
    pub(super) fn leave_call(&self) {
        {
            let own = &mut *self.change_own();
            if let Some(call) = own.call.take() {
                call.abort();
            }
            own.is_hearing_speech = false;
        }
        self.close_microphone();
        if let Ok(mouth) = &self.own().mouth {
            mouth.set_low(false);
        }
    }

    fn end_quiet_call(&self) {
        self.problem("I turned hands-free off after five quiet minutes.");
        self.set_hands_free(false);
    }

    /// Listens for as long as the call goes on, also while the bot thinks and talks.
    async fn listen(&self) -> Result<()> {
        let (ears, mouth) = self.ears_and_mouth()?;
        let device = self.device();
        let mut sound = device.microphone.open(true, device.microphone.begin(false)).await?;
        if matches!(self.phase(), Phase::Ready | Phase::Listening) {
            self.settle();
        }
        let start = ears.clone();
        let mut turns = elsewhere(move || TurnDetector::new(start.sense())).await;
        let mut words = Words { ears, mouth, text: String::new(), is_sure: false, overlap: 0.0, usual: 0.25 };
        let (mut last_heard, mut unread) = (Timestamp::now(), 0);
        // How much voice it takes before the next check.
        let mut check_at = ENOUGH_VOICE;
        loop {
            // A lost microphone is silent until there's another one, and the call still has to end by itself.
            let piece = match timeout(self.setup.second, sound.next()).await {
                Ok(piece) => piece.ok_or_else(|| Error::new(LOST))?,
                Err(_) => vec![],
            };
            if !piece.is_empty() {
                self.show_level(&piece);
            }
            turns.push(&piece);
            unread += piece.len();
            while unread >= BLOCK {
                unread -= BLOCK;
                let step;
                (turns, step) = elsewhere(move || {
                    let step = turns.next();
                    (turns, step)
                })
                .await;
                let Some(step) = step else { break };
                if step == Step::Started {
                    (check_at, words.overlap) = (ENOUGH_VOICE, 0.0);
                }
                if words.mouth.is_talking() {
                    words.overlap = turns.voice;
                }
                match step {
                    Step::Silence => {}
                    Step::Started | Step::Talking => {
                        if !self.is_faint(&turns, &words) {
                            words.mouth.set_low(true);
                        }
                        // Keep checking, until it's clear that they mean it.
                        if !words.is_sure && turns.silence == 0.0 && turns.voice >= check_at {
                            check_at = turns.voice + 0.9;
                            words.is_sure = !self.understand(&turns, &words).await?.is_empty();
                        }
                    }
                    Step::Paused => {
                        words.text = self.understand(&turns, &words).await?;
                        if words.text.is_empty() { self.forget(&mut turns, &mut words) } else { words.is_sure = true }
                    }
                }
                if words.is_sure && !self.own().is_hearing_speech {
                    last_heard = Timestamp::now();
                    if matches!(self.phase(), Phase::Loading(_) | Phase::Opening) {
                        self.forget(&mut turns, &mut words);
                        continue;
                    }
                    self.cut_in(true);
                    {
                        let own = &mut *self.change_own();
                        own.rests();
                        (own.problem, own.is_hearing_speech) = (None, true);
                    }
                    self.get_ready();
                }
                // Wait longer when they stopped in the middle of a sentence.
                let extra = if manners::sounds_unfinished(&words.text) { 1.0 } else { 0.0 };
                let is_done = turns.silence >= self.own().likes.pause.seconds() + extra;
                let is_too_long = turns.turn.len() > TOO_LONG;
                if words.is_sure && turns.is_talking && (is_done || is_too_long) {
                    if is_too_long {
                        words.text = self.understand(&turns, &words).await?;
                    }
                    let said = mem::take(&mut words.text);
                    if !said.is_empty() {
                        words.usual = turns.loudness;
                    }
                    self.forget(&mut turns, &mut words);
                    if said.is_empty() { self.settle() } else { self.reply(Message::spoken(said)) }
                }
            }
            let is_quiet = self.phase() == Phase::Listening && !turns.is_talking;
            if is_quiet && self.has_passed(last_heard, QUIET_CALL) {
                self.end_quiet_call();
                return Ok(());
            }
        }
    }

    /// While the bot thinks or talks, only a voice about as loud as the last person's can cut in. A TV across the
    /// room is quieter, and what leaks through of the bot's own voice is far quieter still. A yes from the TV must
    /// not delete anything either.
    fn is_faint(&self, turns: &TurnDetector, words: &Words) -> bool {
        let is_busy = words.mouth.is_talking()
            || matches!(self.phase(), Phase::Thinking | Phase::Speaking)
            || self.now().is_asked(&self.own().current);
        is_busy && turns.loudness < (words.usual * 0.7).max(0.08)
    }

    fn forget(&self, turns: &mut TurnDetector, words: &mut Words) {
        turns.reset();
        words.text.clear();
        words.is_sure = false;
        self.change_own().is_hearing_speech = false;
        words.mouth.set_low(false);
    }

    /// Words from someone other than the bot. While it talks, they also have to be worth stopping for.
    async fn understand(&self, turns: &TurnDetector, so_far: &Words) -> Result<String> {
        if self.is_faint(turns, so_far) {
            return Ok(String::new());
        }
        let mouth = &so_far.mouth;
        let was_replying = mouth.is_talking() || so_far.overlap > 0.0 || self.phase() == Phase::Speaking;
        let was_thinking = self.phase() == Phase::Thinking;
        let heard = make_out(&so_far.ears, turns.turn.clone()).await?;
        let recent = mouth.recent_words();
        let is_itself = if turns.voice - so_far.overlap < ENOUGH_VOICE {
            manners::is_echo(&heard, &recent)
        } else {
            was_replying && recent.to_lowercase().contains(&heard.to_lowercase()) && heard.split_whitespace().count() >= 3
        };
        let is_ignored = is_itself
            || (was_replying || mouth.is_talking()) && !manners::is_cutting_in(&heard)
            || was_thinking && manners::is_nod(&heard);
        Ok(if is_ignored { String::new() } else { heard })
    }
}

/// What someone is saying in a call.
struct Words {
    ears: Arc<dyn Ears>,
    mouth: Rc<Mouth>,
    text: String,
    /// Whether it's really someone talking to the bot.
    is_sure: bool,
    /// How much of their voice came while the bot talked.
    overlap: f32,
    /// How loud the last person to say something was.
    usual: f32,
}
