//! The sound of this computer.

use std::{
    cell::{Cell, RefCell},
    panic::AssertUnwindSafe,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use futures_util::{FutureExt, future::LocalBoxFuture};
use guccibot_core::Error;
use tokio::{
    sync::mpsc,
    task::{AbortHandle, spawn_local},
    time::{sleep, timeout_at},
};

use super::{
    Above, Manner, Order, Report, Sentence, Speech, Spoken, Take, Use,
    microphone::{LOST, Microphone, Recording, Sound, TOO_SHORT},
    mouth::Mouth,
};
use crate::{
    bot::{LoadEars, LoadVoice, Senses},
    elevenlabs::ElevenLabs,
    elsewhere,
    voice::{self, Ears, Line, Progress, is_complete, level},
};

pub(super) const NOT_READY: &str = "I'm still getting ready.";
const NO_MICROPHONE: &str = "I'm not allowed to use the microphone.";

type Result<T, E = Error> = std::result::Result<T, E>;

pub struct Near(Rc<Inside>);

pub(super) struct Inside {
    line: Arc<dyn Line>,
    may_listen: fn() -> LocalBoxFuture<'static, bool>,
    load_voice: Option<LoadVoice>,
    load_ears: LoadEars,
    elevenlabs: Option<Arc<ElevenLabs>>,
    /// Where the models are.
    models: PathBuf,
    /// How long a second is.
    pub second: Duration,
    pub above: Rc<dyn Above>,
    pub microphone: Microphone,
    /// Or why there are none. The same goes for the mouth.
    ears: RefCell<Result<Arc<dyn Ears>, String>>,
    mouth: RefCell<Result<Rc<Mouth>, String>>,
    preparing: RefCell<Option<AbortHandle>>,
    /// What it's getting ready now, in words for the user.
    getting: RefCell<Option<String>>,
    /// A recording, until its words are there. A call can begin meanwhile.
    recording: Task,
    call: Task,
}

type Task = RefCell<Option<(Take, AbortHandle)>>;

impl Drop for Near {
    fn drop(&mut self) {
        let this = &self.0;
        let tasks = [&this.recording, &this.call].map(|task| task.take().map(|(_, task)| task));
        tasks.into_iter().chain([this.preparing.take()]).flatten().for_each(|task| task.abort());
        this.microphone.close();
        this.stop_talking();
    }
}

impl Near {
    pub fn new(senses: &Senses, models: PathBuf, second: Duration, above: Rc<dyn Above>) -> Self {
        Self(Rc::new(Inside {
            line: senses.line.clone(),
            may_listen: senses.may_listen,
            load_voice: senses.load_voice.clone(),
            load_ears: senses.load_ears.clone(),
            elevenlabs: senses.elevenlabs.clone(),
            models,
            second,
            above,
            microphone: Microphone::new(senses.line.clone()),
            ears: RefCell::new(Err(NOT_READY.into())),
            mouth: RefCell::new(Err(NOT_READY.into())),
            preparing: RefCell::default(),
            getting: RefCell::default(),
            recording: RefCell::default(),
            call: RefCell::default(),
        }))
    }

    /// How many sentences it got so far.
    pub fn count(&self) -> usize {
        self.0.mouth().map_or(0, |mouth| mouth.count())
    }

    /// How far it is with the sentences from this one on.
    pub fn since(&self, start: usize) -> Spoken {
        self.0.mouth().map(|mouth| mouth.since(start)).unwrap_or_default()
    }

    /// Counts a sentence that nobody wants to hear any more.
    pub fn skip(&self) {
        if let Some(mouth) = self.0.mouth() {
            mouth.skip("");
        }
    }
}

impl Speech for Near {
    fn order(&self, order: Order) {
        let this = &self.0;
        match order {
            Order::GetReady => this.get_ready(),
            Order::StandBy(is_on) => this.line.stand_by(is_on),
            Order::Listen { take, to } => this.listen(take, to),
            Order::LetGo(take) => this.let_go(take),
            Order::GoOn(take) => this.go_on(take),
            Order::StopListening(take) => this.stop_listening(take),
            Order::Say(sentence) => this.say(sentence),
            Order::StopTalking => this.stop_talking(),
        }
    }

    fn is_talking(&self) -> bool {
        self.0.mouth().is_some_and(|mouth| mouth.is_talking())
    }

    fn start_reply(&self) {
        if let Some(mouth) = self.0.mouth() {
            mouth.start_reply();
        }
    }

    fn heard_of_reply(&self) -> String {
        self.0.mouth().map(|mouth| mouth.heard_of_reply()).unwrap_or_default()
    }

    fn finish(&self) -> LocalBoxFuture<'static, ()> {
        let mouth = self.0.mouth();
        async move {
            if let Some(mouth) = mouth {
                mouth.finish().await;
            }
        }
        .boxed_local()
    }

    fn has_sample(&self) -> bool {
        self.0.mouth().is_some_and(|mouth| mouth.has_elevenlabs())
    }
}

impl Inside {
    pub fn mouth(&self) -> Option<Rc<Mouth>> {
        self.mouth.borrow().as_ref().ok().cloned()
    }

    pub fn tell(&self, report: Report) {
        self.above.hear(report);
    }

    fn spawn(self: &Rc<Self>, work: impl Future<Output = ()> + 'static) -> AbortHandle {
        let this = self.clone();
        let task = async move {
            if AssertUnwindSafe(work).catch_unwind().await.is_err() {
                this.tell(Report::Broke);
            }
        };
        spawn_local(task).abort_handle()
    }

    // MARK: Getting ready

    fn get_ready(self: &Rc<Self>) {
        if self.preparing.borrow().as_ref().is_some_and(|task| !task.is_finished()) {
            // It may be another seat that asks now, which hasn't heard of this yet.
            if self.mouth().is_some() {
                self.tell(Report::Voice(Ok(())));
            }
            let getting = self.getting.borrow().clone();
            return getting.into_iter().for_each(|what| self.tell(Report::GettingReady(what)));
        }
        if self.load_voice.is_some() && self.mouth.borrow().is_err() {
            self.gets("Getting the voice ready…");
        }
        let this = self.clone();
        let task = self.spawn(async move {
            let voice = this.load_voice().await;
            let ears = this.load_ears().await;
            this.getting.take();
            this.tell(Report::Ready([voice, ears].into_iter().filter_map(Result::err).collect()));
        });
        self.preparing.replace(Some(task));
    }

    fn gets(&self, what: impl Into<String>) {
        let what = what.into();
        self.getting.replace(Some(what.clone()));
        self.tell(Report::GettingReady(what));
    }

    async fn load_voice(&self) -> Result<(), String> {
        let Some(load) = self.load_voice.clone() else { return Ok(()) };
        if self.mouth().is_some() {
            self.tell(Report::Voice(Ok(())));
            return Ok(());
        }
        let models = self.models.clone();
        let voice = elsewhere(move || load(&models)).await;
        let stream = self.elevenlabs.clone().map(voice::elevenlabs::Stream::new);
        let mouth = voice.map(|voice| Rc::new(Mouth::new(voice, self.line.clone(), "", stream)));
        let result = mouth.as_ref().map(|_| ()).map_err(String::clone);
        _ = self.mouth.replace(mouth);
        self.tell(Report::Voice(result.clone()));
        result
    }

    /// Without a microphone nobody misses them.
    async fn load_ears(&self) -> Result<(), String> {
        let may_listen = (self.may_listen)().await;
        self.tell(Report::Microphone(may_listen));
        if !may_listen {
            _ = self.ears.replace(Err(NO_MICROPHONE.into()));
            self.tell(Report::Ears(Err(NO_MICROPHONE.into())));
            return Ok(());
        }
        let has_ears = self.ears.borrow().is_ok();
        if has_ears {
            self.tell(Report::Ears(Ok(())));
            return Ok(());
        }
        self.gets("Getting speech recognition ready…");
        let (load, models) = (self.load_ears.clone(), self.models.clone());
        let (progress, mut comes) = mpsc::unbounded_channel();
        let mut loading = std::pin::pin!(elsewhere(move || load(&models, &|it| _ = progress.send(it))));
        let ears = loop {
            tokio::select! {
                ears = &mut loading => break ears,
                Some(progress) = comes.recv() => self.show_download(progress),
            }
        };
        let result = ears.as_ref().map(|_| ()).map_err(String::clone);
        _ = self.ears.replace(ears);
        self.tell(Report::Ears(result.clone()));
        result
    }

    fn show_download(&self, Progress { part, bytes }: Progress) {
        if part < 1.0 {
            let percent = (part * 100.0) as u32;
            // Short enough for one line in the smallest window, with the size kept together.
            self.gets(match bytes {
                Some(it) => format!("Getting speech recognition… {percent}% of {}\u{a0}MB", (it as f64 / 1e6).round()),
                None => format!("Getting speech recognition ready… {percent}%"),
            });
        }
    }

    // MARK: Listening

    fn listen(self: &Rc<Self>, take: Take, to: Use) {
        let Ok(ears) = self.ears.borrow().clone() else { return };
        let recording = self.microphone.begin(take, to, self.second);
        let this = self.clone();
        let task = self.spawn(async move {
            let result = match to {
                Use::Talk => this.record_all(recording, &ears).await,
                Use::Dictation => this.take_down(recording, &ears).await,
                Use::Call => return this.follow(recording, ears).await,
            };
            this.tell(match result {
                Ok(words) => Report::Words(take, words),
                Err(error) => Report::Failed(take, error.to_string()),
            });
        });
        let place = if to == Use::Call { &self.call } else { &self.recording };
        place.replace(Some((take, task)));
    }

    fn let_go(&self, take: Take) {
        let recording = self.microphone.now();
        if recording.take != take {
            return;
        }
        if recording.to == Use::Dictation || recording.is_locked.get() || !recording.is_tap(self.second) {
            self.microphone.let_go();
            self.tell(Report::MakingOut(take));
        } else if recording.is_second {
            recording.is_locked.set(true);
            self.tell(Report::Locked(take));
        } else {
            self.stop_listening(take);
            self.microphone.tapped();
            self.tell(Report::Dropped(take));
        }
    }

    fn go_on(&self, take: Take) {
        let recording = self.microphone.now();
        if recording.take == take && recording.is_open.get() && recording.let_go.take().is_some() {
            self.tell(Report::GoesOn(take));
        }
    }

    pub fn stop_listening(&self, take: Take) {
        for place in [&self.recording, &self.call] {
            if let Some((_, task)) = place.borrow_mut().take_if(|(now, _)| *now == take) {
                task.abort();
            }
        }
        let recording = self.microphone.now();
        if recording.take == take {
            self.close_microphone();
            if recording.to == Use::Call
                && let Some(mouth) = self.mouth()
            {
                mouth.set_low(false);
            }
        }
    }

    fn close_microphone(&self) {
        if self.microphone.close() {
            self.tell(Report::Level(None));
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
                Some((_, at)) => timeout_at((at + self.second * 7 / 10).into(), sound.next()).await.unwrap_or(None),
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

    pub fn show_level(&self, piece: &[f32]) {
        if self.microphone.now().is_open.get() {
            self.tell(Report::Level(Some(level(piece))));
        }
    }

    async fn record_all(&self, recording: Rc<Recording>, ears: &Arc<dyn Ears>) -> Result<String> {
        let (sound, all) = (self.microphone.open(recording).await?, RefCell::default());
        if !self.record(sound, &all, |_| ()).await {
            return Err(Error::new(LOST));
        }
        make_out(ears, all.take()).await
    }

    /// Tells the words so far, and gives all of them once the microphone closes.
    async fn take_down(&self, recording: Rc<Recording>, ears: &Arc<dyn Ears>) -> Result<String> {
        let take = recording.take;
        let sound = self.microphone.open(recording).await?;
        let (all, is_new) = (RefCell::new(vec![]), Cell::new(false));
        let record = self.record(sound, &all, |piece| is_new.set(is_new.get() || level(piece) > 0.05));
        let preview = async {
            loop {
                sleep(self.second * 17 / 20).await;
                if !is_new.replace(false) {
                    continue;
                }
                let so_far = all.borrow().clone();
                if let Ok(words) = make_out(ears, so_far).await
                    && !words.is_empty()
                {
                    self.tell(Report::SoFar(take, words));
                }
            }
        };
        tokio::select! {
            // A microphone that's gone ends it too, and then there's still everything up to there.
            _ = record => {}
            () = preview => {}
        }
        self.tell(Report::MakingOut(take));
        let all = all.take();
        if all.len() <= TOO_SHORT { Ok(String::new()) } else { make_out(ears, all).await }
    }

    // MARK: Speaking

    fn say(self: &Rc<Self>, Sentence { words, voice, speed, manner }: Sentence) {
        let Some(mouth) = self.mouth() else { return };
        if let Some(nearest) = mouth.nearest(&voice) {
            mouth.set_voice(nearest);
        }
        mouth.set_speed(speed);
        match manner {
            Manner::Usual => mouth.say(&words),
            Manner::Private => {
                let hush = self.microphone.hush();
                mouth.say_private(&words);
                self.spawn(async move {
                    mouth.finish().await;
                    // Allow the speaker and microphone buffers to drain.
                    sleep(Duration::from_millis(200)).await;
                    drop(hush);
                });
            }
            Manner::Sample if mouth.preview_elevenlabs() => {}
            Manner::Name | Manner::Sample => mouth.preview_local(&voice),
        }
    }

    fn stop_talking(&self) {
        if let Some(mouth) = self.mouth() {
            mouth.stop();
        }
    }
}

pub(super) async fn make_out(ears: &Arc<dyn Ears>, sound: Vec<f32>) -> Result<String> {
    let ears = ears.clone();
    elsewhere(move || voice::words(&ears, &sound)).await.map_err(Error::new)
}
