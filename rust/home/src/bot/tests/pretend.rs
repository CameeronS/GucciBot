//! A made-up microphone, speakers, ears and voice. A sound carries the number of the words in it, so nothing has to
//! be recorded, recognized or heard for real.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Instant,
};

use futures_util::FutureExt;

use super::super::senses::Senses;
use crate::voice::{BLOCK, Ears, Heard, Line, Progress, RATE, Sense, Voice};

/// How loud someone at the desk is, and a TV across the room.
pub const NEAR: f32 = 0.3;
pub const FAR: f32 = 0.004;
/// Too little voice for words.
pub const COUGH: usize = 1;

#[derive(Clone, Default)]
pub struct Pretend(Arc<Mutex<Desk>>);

#[derive(Default)]
pub struct Desk {
    /// What was ever said, by the user or the bot. A sound has the number of its words in here.
    words: Vec<String>,
    listener: Option<(bool, Heard)>,
    pub stands_by: bool,
    /// What it hears right before the next recording while it stands by.
    before: Vec<f32>,
    /// What the speakers still have to play, by number of the sentence.
    queue: VecDeque<(usize, String)>,
    last_heard: Option<usize>,
    /// The speakers stay at this sentence, or wait before it, until they're let go.
    stays_at: String,
    waits_before: String,
    pub is_low: bool,
    /// What the user has heard.
    pub heard: Vec<String>,
    /// What was made into sound, and with which voice.
    pub made: Vec<(String, String)>,
    /// Each sentence the speakers got, with its words and how many samples it had.
    pub played: Vec<(usize, String, usize)>,
    /// Silence can have a mark in it, numbered so one that's looked at again doesn't count. The last one made and
    /// the last one looked at.
    marks: (usize, usize),
    pub no_microphone: Option<String>,
    pub no_ears: Option<String>,
    pub no_voice: Option<String>,
    pub is_deaf: bool,
    pub panics: bool,
    pub denies_microphone: bool,
    /// When words were last made out, and when the speakers last got a new sentence.
    made_out: Option<Instant>,
    began: Option<Instant>,
    /// What went to the clipboard.
    pub copied: Vec<String>,
}

impl Desk {
    fn number(&mut self, words: &str) -> f32 {
        self.words.push(words.into());
        self.words.len() as f32 / 10_000.0
    }

    fn words(&self, number: f32) -> Option<&String> {
        self.words.get(((number * 10_000.0).round() as usize).checked_sub(1)?)
    }

    fn play_on(&mut self) {
        while let Some((sentence, words)) = self.queue.front().cloned() {
            if words == self.waits_before {
                return;
            }
            if self.last_heard != Some(sentence) {
                self.last_heard = Some(sentence);
                self.heard.push(words.clone());
            }
            if words == self.stays_at {
                return;
            }
            self.queue.pop_front();
        }
    }
}

impl Pretend {
    pub fn desk(&self) -> std::sync::MutexGuard<'_, Desk> {
        self.0.lock().unwrap()
    }

    pub fn senses(&self) -> Senses {
        let (voice, ears, clipboard) = (self.clone(), self.clone(), self.clone());
        let is_allowed = !self.desk().denies_microphone;
        Senses {
            elevenlabs: None,
            line: Arc::new(self.clone()),
            may_listen: if is_allowed { || async { true }.boxed_local() } else { || async { false }.boxed_local() },
            load_voice: Some(Arc::new(move |_| match voice.desk().no_voice.clone() {
                Some(why) => Err(why),
                None => Ok(Arc::new(voice.clone())),
            })),
            load_ears: Arc::new(move |_, progress| {
                progress(Progress { part: 0.42, bytes: Some(488_251_891) });
                match ears.desk().no_ears.clone() {
                    Some(why) => Err(why),
                    None => Ok(Arc::new(ears.clone())),
                }
            }),
            hotkey: Arc::new(|_| true),
            copy: Arc::new(move |text| {
                clipboard.desk().copied.push(text);
                Ok(())
            }),
            launch_at_login: None,
        }
    }

    /// Whether it's open, and for a call.
    pub fn microphone(&self) -> Option<bool> {
        self.desk().listener.as_ref().map(|(is_call, _)| *is_call)
    }

    pub fn feed(&self, block: &[f32]) {
        let mut desk = self.desk();
        let (_, heard) = desk.listener.as_mut().expect("an open microphone");
        // Real ones bring their sound in much smaller pieces.
        block.chunks(512).for_each(heard);
    }

    /// The user says this, a word every quarter second.
    pub fn say(&self, words: &str) {
        self.say_as(words, NEAR, words.split(' ').count().max(3));
    }

    pub fn say_as(&self, words: &str, loudness: f32, blocks: usize) {
        // All at once, as the app may close the microphone on hearing the first of it.
        self.feed(&self.block(words, loudness).repeat(blocks));
    }

    fn block(&self, words: &str, loudness: f32) -> Vec<f32> {
        let number = self.desk().number(words);
        let mut block = vec![loudness; BLOCK];
        // Small enough to leave the loudness alone.
        (block[0], block[1]) = (0.9 / 10_000.0, number);
        block
    }

    /// The user starts with this just before they press the key.
    pub fn say_early(&self, words: &str) {
        let block = self.block(words, NEAR);
        self.desk().before = block;
    }

    /// The room goes on for a moment after the key was let go.
    pub fn hush(&self) {
        if self.microphone().is_some() {
            self.feed(&[0.0; BLOCK]);
        }
    }

    /// The user is quiet for this many quarter seconds. Returns once the app has looked at all of it.
    pub async fn quiet(&self, blocks: usize) {
        let mut block = vec![0.0; BLOCK];
        (1..blocks).for_each(|_| self.feed(&block));
        let mark = {
            let marks = &mut self.desk().marks;
            marks.0 += 1;
            marks.0
        };
        block[2] = mark as f32 / 10_000.0;
        self.feed(&block);
        let start = std::time::Instant::now();
        while self.desk().marks.1 < mark {
            assert!(start.elapsed().as_secs() < 15, "nobody listens");
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
    }

    /// The microphone stops by itself.
    pub fn lose_microphone(&self) {
        self.desk().listener = None;
    }

    pub fn stay_at(&self, words: &str) {
        self.desk().stays_at = words.into();
    }

    pub fn wait_before(&self, words: &str) {
        self.desk().waits_before = words.into();
    }

    pub fn go_on(&self) {
        let desk = &mut *self.desk();
        (desk.stays_at, desk.waits_before) = Default::default();
        desk.play_on();
    }

    pub fn heard(&self) -> Vec<String> {
        self.desk().heard.clone()
    }

    pub fn has_heard(&self, words: &str) -> bool {
        self.desk().heard.iter().any(|it| it == words)
    }

    /// When it last made out words, and when the last sentence began.
    pub fn times(&self) -> (Instant, Instant) {
        let desk = self.desk();
        (desk.made_out.unwrap(), desk.began.unwrap())
    }

    /// How many samples the speakers last got for these words. The voice makes 2,400 for each sentence.
    pub fn length_of(&self, words: &str) -> Option<usize> {
        self.desk().played.iter().rev().find(|(_, it, _)| it == words).map(|(_, _, length)| *length)
    }
}

impl Line for Pretend {
    fn listen(&self, is_call: bool, heard: Heard) -> Result<Vec<f32>, String> {
        let desk = &mut *self.desk();
        if let Some(why) = desk.no_microphone.clone() {
            return Err(why);
        }
        desk.listener = Some((is_call, heard));
        Ok(if desk.stands_by { std::mem::take(&mut desk.before) } else { vec![] })
    }

    fn stand_by(&self, is_on: bool) {
        self.desk().stands_by = is_on;
    }

    fn stop_listening(&self) {
        self.desk().listener = None;
    }

    fn play(&self, sound: &[f32], rate: u32, sentence: usize) {
        assert_eq!(rate, 24_000);
        let desk = &mut *self.desk();
        // Sped up or slowed down, only the start of a sentence still says which words it has.
        let words = match desk.played.last_mut() {
            Some((last, words, length)) if *last == sentence => {
                *length += sound.len();
                words.clone()
            }
            _ => {
                let words = desk.words(sound[1]).unwrap().clone();
                desk.played.push((sentence, words.clone(), sound.len()));
                desk.began = Some(Instant::now());
                words
            }
        };
        desk.queue.push_back((sentence, words));
        desk.play_on();
    }

    fn stop_playing(&self) {
        let desk = &mut *self.desk();
        desk.queue.clear();
        desk.is_low = false;
    }

    fn set_low(&self, is_low: bool) {
        self.desk().is_low = is_low;
    }

    fn is_playing(&self) -> bool {
        !self.desk().queue.is_empty()
    }

    fn reached(&self) -> Option<usize> {
        self.desk().last_heard
    }
}

impl Ears for Pretend {
    /// All the words in the sound, each once.
    fn transcribe(&self, sound: &[f32]) -> Result<String, String> {
        let desk = self.desk();
        if desk.is_deaf {
            return Err("I couldn't make that out.".into());
        }
        let is_broken = desk.panics;
        let mut numbers: Vec<f32> = sound.as_chunks::<BLOCK>().0.iter().map(|block| block[1]).collect();
        numbers.dedup();
        let words: Vec<_> = numbers.into_iter().filter_map(|number| desk.words(number).cloned()).collect();
        drop(desk);
        assert!(!is_broken, "on purpose");
        assert!(sound.len() >= RATE);
        self.desk().made_out = Some(Instant::now());
        Ok(words.join(" "))
    }

    fn sense(&self) -> Box<dyn Sense> {
        Box::new(self.clone())
    }
}

impl Sense for Pretend {
    fn voice(&mut self, block: &[f32]) -> Option<f32> {
        let is_silent = block[0] == 0.0;
        if is_silent && block[2] > 0.0 {
            let marks = &mut self.desk().marks;
            marks.1 = marks.1.max((block[2] * 10_000.0).round() as usize);
        }
        Some(block[0] * 10_000.0)
    }
}

impl Voice for Pretend {
    fn names(&self) -> Vec<String> {
        ["Harper", "Alfie", "Zoey"].map(String::from).to_vec()
    }

    fn speak(&self, text: &str, name: &str, sound: &mut dyn FnMut(&[f32]) -> bool) -> Result<(), String> {
        let number = {
            let desk = &mut *self.desk();
            desk.made.push((text.into(), name.into()));
            desk.number(text)
        };
        // A tenth of a second, in two parts.
        let start = [[0.0, number].as_slice(), &[0.0; 1_198]].concat();
        _ = sound(&start) && sound(&[0.0; 1_200]);
        Ok(())
    }

    fn rate(&self) -> u32 {
        24_000
    }
}
