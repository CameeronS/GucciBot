//! Hearing and speaking. Three things differ per system or need real devices: the `Line`, the `Ears` and
//! the `Voice`. Everything else works the same on top of them, also with made-up ones in the tests.
//! All sound that's heard is one channel of 16,000 samples a second, which is what the speech models expect.

pub mod ears;
pub mod elevenlabs;
pub mod line;
#[cfg(test)]
mod measure;
pub mod models;
pub mod speech;
pub mod stretch;

use std::sync::Arc;

pub const RATE: usize = 16_000;

pub type Heard = Box<dyn FnMut(&[f32]) + Send>;

/// The microphone and the speakers. The speakers stay open between replies, because opening them takes about
/// half a second. When either changes, as when a headset comes or goes, it carries on with the new ones and
/// whatever hasn't been heard yet.
pub trait Line: Send + Sync {
    /// Opens the microphone, in place of whoever listened before. In a call the bot's own voice is taken out
    /// of what it hears. May take a moment, so don't call it where nothing may wait.
    fn listen(&self, is_call: bool, heard: Heard) -> Result<(), String>;
    /// Lets go of the microphone. Once this returns, `heard` is no longer called.
    fn stop_listening(&self);
    /// Adds sound to what's being said. `sentence` is its number.
    fn play(&self, sound: &[f32], rate: u32, sentence: usize);
    /// Drops everything that hasn't been heard yet, and is loud again for what comes next.
    fn stop_playing(&self);
    /// Talks softly while it's unclear whether someone is cutting in.
    fn set_low(&self, is_low: bool);
    fn is_playing(&self) -> bool;
    /// The sentence being heard, or the last one that was.
    fn reached(&self) -> Option<usize>;
}

/// Turns sound into words. These calls take a while, so they belong on a thread of their own.
pub trait Ears: Send + Sync {
    fn transcribe(&self, sound: &[f32]) -> Result<String, String>;
    /// Starts following a new stream of sound.
    fn sense(&self) -> Box<dyn Sense>;
}

pub trait Sense: Send {
    /// How surely there's a voice in the next `BLOCK` of the stream, from 0 to 1.
    fn voice(&mut self, block: &[f32]) -> f32;
}

pub trait Voice: Send + Sync {
    fn names(&self) -> Vec<String>;
    /// Hands over the sound while it's being made, until `sound` returns false. Takes a while, like `Ears`.
    fn speak(&self, text: &str, name: &str, sound: &mut dyn FnMut(&[f32]) -> bool) -> Result<(), String>;
    /// Samples a second in what `speak` makes.
    fn rate(&self) -> u32;
}

/// Loudness from 0 to 1. -50 dB is quiet, -10 dB is loud.
pub fn level(sound: &[f32]) -> f32 {
    let power = sound.iter().map(|it| it * it).sum::<f32>() / sound.len().max(1) as f32;
    ((10.0 * (power + 1e-9).log10() + 50.0) / 40.0).clamp(0.0, 1.0)
}

/// What someone said, or nothing when there was no voice. Without this check the speech model turns a moment
/// of plain room noise into "Yeah." or "Um".
pub fn words(ears: &Arc<dyn Ears>, sound: &[f32]) -> Result<String, String> {
    let mut turns = TurnDetector::new(ears.sense());
    turns.push(sound);
    turns.push(&[0.0; BLOCK]);
    while turns.voice < ENOUGH_VOICE {
        if turns.next().is_none() {
            return Ok(String::new());
        }
    }
    let padded = |before: usize| {
        // The model needs a second of sound, and hears last words better with silence after them.
        let after = 4_800.max(RATE.saturating_sub(before + sound.len()));
        [&vec![0.0; before], sound, &vec![0.0; after]].concat()
    };
    let text = ears.transcribe(&padded(0))?;
    // There was a voice, so nothing is wrong. Short words sometimes need more quiet before them.
    let text = if text.trim().is_empty() { ears.transcribe(&padded(RATE / 2))? } else { text };
    Ok(text.trim().to_string())
}

/// About a quarter second.
pub const BLOCK: usize = 4_096;
const BLOCK_SECONDS: f64 = BLOCK as f64 / RATE as f64;
const THRESHOLD: f32 = 0.6;
const SHORT_PAUSE: f64 = 0.5;
/// Even a short "no" scores about 2. A cough, click or thump rarely gets past 1.4.
pub const ENOUGH_VOICE: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Silence,
    Started,
    Talking,
    Paused,
}

/// Follows a never-ending stream of sound and says when someone is talking. It only knows voices from other
/// sounds; whether they're done talking is up to whoever listens.
pub struct TurnDetector {
    /// Everything since just before they started talking.
    pub turn: Vec<f32>,
    pub is_talking: bool,
    /// How much of this turn is clearly a voice, in quarter seconds.
    pub voice: f32,
    /// For how many seconds they've been quiet within this turn.
    pub silence: f64,
    /// The loudest quarter second of this turn, from 0 to 1.
    pub loudness: f32,
    voiceless: f64,
    faint: f64,
    sense: Box<dyn Sense>,
    pending: Vec<f32>,
}

impl TurnDetector {
    pub fn new(sense: Box<dyn Sense>) -> Self {
        Self {
            turn: vec![],
            is_talking: false,
            voice: 0.0,
            silence: 0.0,
            loudness: 0.0,
            voiceless: 0.0,
            faint: 0.0,
            sense,
            pending: vec![],
        }
    }

    pub fn push(&mut self, sound: &[f32]) {
        self.pending.extend(sound);
    }

    /// Looks at the next quarter second, or returns None when it needs more sound first.
    pub fn next(&mut self) -> Option<Step> {
        if self.pending.len() < BLOCK {
            return None;
        }
        let heard: Vec<f32> = self.pending.drain(..BLOCK).collect();
        let chance = self.sense.voice(&heard);
        let level = level(&heard);
        let is_voice = chance >= if self.is_talking { THRESHOLD - 0.15 } else { THRESHOLD };

        self.turn.extend(heard);
        if !self.is_talking {
            // Keep a little from before they started, so the first word isn't clipped.
            self.turn.drain(..self.turn.len().saturating_sub(BLOCK * 3));
        }
        if self.is_talking || is_voice {
            self.voice += chance;
            if is_voice {
                self.loudness = self.loudness.max(level);
            }
        }
        if !self.is_talking {
            self.is_talking = is_voice;
            return Some(if is_voice { Step::Started } else { Step::Silence });
        }
        let before = self.silence;
        self.voiceless = if is_voice { 0.0 } else { self.voiceless + BLOCK_SECONDS };
        // A much quieter voice is probably someone else, such as a TV. It can stretch a turn a little, but
        // mustn't keep it going.
        self.faint = if level < self.loudness - 0.18 { self.faint + BLOCK_SECONDS } else { 0.0 };
        self.silence = self.voiceless.max(self.faint - 1.5);
        Some(if before < SHORT_PAUSE && self.silence >= SHORT_PAUSE { Step::Paused } else { Step::Talking })
    }

    /// Forgets this turn, but not the sound that's still to be looked at.
    pub fn reset(&mut self) {
        self.turn.clear();
        self.is_talking = false;
        (self.voice, self.loudness) = (0.0, 0.0);
        (self.silence, self.voiceless, self.faint) = (0.0, 0.0, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Takes the first sample of a block as how surely it's a voice.
    struct FirstSample;

    impl Sense for FirstSample {
        fn voice(&mut self, block: &[f32]) -> f32 {
            block[0]
        }
    }

    impl Ears for FirstSample {
        fn transcribe(&self, sound: &[f32]) -> Result<String, String> {
            Ok(if sound[0] == 0.0 { format!(" after quiet, {} ", sound.len()) } else { String::new() })
        }

        fn sense(&self) -> Box<dyn Sense> {
            Box::new(FirstSample)
        }
    }

    fn block(chance: f32, loudness: f32) -> Vec<f32> {
        let mut block = vec![loudness; BLOCK];
        block[0] = chance;
        block
    }

    fn follow(turns: &mut TurnDetector, blocks: &[(f32, f32)]) -> Vec<Step> {
        blocks.iter().for_each(|(chance, loudness)| turns.push(&block(*chance, *loudness)));
        std::iter::from_fn(|| turns.next()).collect()
    }

    #[test]
    fn a_turn_starts_pauses_and_keeps_its_first_word() {
        let mut turns = TurnDetector::new(Box::new(FirstSample));
        let steps = follow(&mut turns, &[(0.0, 0.0); 5]);
        assert_eq!(steps, [Step::Silence; 5]);
        let steps = follow(&mut turns, &[(0.9, 0.3), (0.5, 0.3), (0.1, 0.0), (0.1, 0.0), (0.1, 0.0)]);
        assert_eq!(steps, [Step::Started, Step::Talking, Step::Talking, Step::Paused, Step::Talking]);
        assert_eq!(turns.turn.len(), BLOCK * 7);
        assert!((turns.voice - 1.7).abs() < 0.001);
        turns.reset();
        assert_eq!(follow(&mut turns, &[(0.5, 0.3)]), [Step::Silence]);
    }

    #[test]
    fn a_tv_in_the_background_does_not_keep_a_turn_going() {
        let mut turns = TurnDetector::new(Box::new(FirstSample));
        follow(&mut turns, &[(0.9, 0.3), (0.9, 0.3)]);
        let steps = follow(&mut turns, &[(0.9, 0.01); 8]);
        assert_eq!(steps.iter().position(|it| *it == Step::Paused), Some(7));
    }

    #[test]
    fn words_need_a_voice_and_get_a_second_try_after_some_quiet() {
        let ears: Arc<dyn Ears> = Arc::new(FirstSample);
        assert_eq!(words(&ears, &block(0.9, 0.3)).unwrap(), "");
        let sound = [block(0.9, 0.3), block(0.9, 0.3)].concat();
        assert_eq!(words(&ears, &sound).unwrap(), format!("after quiet, {}", 8_000 + BLOCK * 2 + 4_800));
    }
}
