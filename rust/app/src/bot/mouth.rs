//! Speaks sentences in order, starting each one while it's still being made.

use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::Duration,
};

use tokio::time::sleep;

use crate::voice::{Line, Voice};

pub struct Mouth {
    line: Arc<dyn Line>,
    names: Vec<String>,
    queue: Sender<Sentence>,
    progress: Arc<Mutex<Progress>>,
    said: RefCell<Said>,
}

struct Sentence {
    number: usize,
    text: String,
    /// The voice from when it was queued, so another one only changes what comes after.
    voice: String,
}

#[derive(Default)]
struct Progress {
    /// The sentences before this one have all their sound.
    made: usize,
    /// The sentences before this one may no longer make a sound.
    stopped: usize,
}

#[derive(Default)]
struct Said {
    voice: String,
    sentences: Vec<String>,
    reply_start: usize,
}

impl Mouth {
    pub fn new(maker: Arc<dyn Voice>, line: Arc<dyn Line>, voice: &str) -> Self {
        let (queue, sentences) = channel();
        let progress = Arc::<Mutex<Progress>>::default();
        let (names, to_line, to_progress) = (maker.names(), line.clone(), progress.clone());
        thread::Builder::new()
            .name("mouth".into())
            .spawn(move || speak(sentences, &*maker, &*to_line, &to_progress))
            .expect("a thread for the voice");
        let said = Said { voice: voice.into(), ..Said::default() };
        Self { line, names, queue, progress, said: RefCell::new(said) }
    }

    /// For what's said from now on.
    pub fn set_voice(&self, name: &str) {
        if self.names.iter().any(|known| known == name) {
            self.said.borrow_mut().voice = name.into();
        }
    }

    pub fn say(&self, text: &str) {
        let said = &mut *self.said.borrow_mut();
        _ = self.queue.send(Sentence { number: said.sentences.len(), text: text.into(), voice: said.voice.clone() });
        said.sentences.push(text.into());
    }

    /// Waits until everything queued has actually been heard.
    pub async fn finish(&self) {
        while self.is_making() || self.is_talking() {
            sleep(Duration::from_millis(50)).await;
        }
    }

    fn is_making(&self) -> bool {
        let progress = self.progress.lock().unwrap();
        progress.made.max(progress.stopped) < self.said.borrow().sentences.len()
    }

    /// Whether it's talking or about to.
    pub fn is_talking(&self) -> bool {
        self.line.is_playing()
    }

    pub fn start_reply(&self) {
        let said = &mut *self.said.borrow_mut();
        said.reply_start = said.sentences.len();
    }

    /// The sentences of this reply that were heard, including the one being said now.
    pub fn heard_of_reply(&self) -> String {
        let said = self.said.borrow();
        let reached = self.line.reached().map_or(0, |now| now + 1).min(said.sentences.len());
        said.sentences.get(said.reply_start..reached).map(|heard| heard.join(" ")).unwrap_or_default()
    }

    /// What it's saying now, with the sentences around it, to tell its own voice from someone else's.
    pub fn recent_words(&self) -> String {
        let said = self.said.borrow();
        let now = self.line.reached().unwrap_or(0);
        said.sentences.iter().take(now + 2).skip(now.saturating_sub(2)).map(String::as_str).collect::<Vec<_>>().join(" ")
    }

    /// Talks softly while it's unclear whether someone is cutting in.
    pub fn set_low(&self, is_low: bool) {
        self.line.set_low(is_low);
    }

    pub fn stop(&self) {
        // The sound is added under the same lock, so none of it comes after this.
        let mut progress = self.progress.lock().unwrap();
        progress.stopped = self.said.borrow().sentences.len();
        self.line.stop_playing();
    }
}

fn speak(sentences: Receiver<Sentence>, maker: &dyn Voice, line: &dyn Line, progress: &Mutex<Progress>) {
    let rate = maker.rate();
    for Sentence { number, text, voice } in sentences {
        let mut play = |sound: &[f32]| {
            let progress = progress.lock().unwrap();
            let is_wanted = number >= progress.stopped;
            if is_wanted {
                line.play(sound, rate, number);
            }
            is_wanted
        };
        if number >= progress.lock().unwrap().stopped {
            // Whatever goes wrong here must not keep anyone waiting for the rest.
            match catch_unwind(AssertUnwindSafe(|| maker.speak(&text, &voice, &mut play))) {
                Ok(Ok(())) => {}
                Ok(Err(error)) => eprintln!("T3Bot could not speak: {error}"),
                Err(_) => eprintln!("T3Bot's voice broke down."),
            }
        }
        progress.lock().unwrap().made = number + 1;
    }
}
