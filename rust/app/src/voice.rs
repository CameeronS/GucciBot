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

use std::{ops::Range, sync::Arc};

pub const RATE: usize = 16_000;

pub type Heard = Box<dyn FnMut(&[f32]) + Send>;

/// The microphone and the speakers. The speakers stay open between replies, because opening them takes about
/// half a second. When either changes, as when a headset comes or goes, it carries on with the new ones and
/// whatever hasn't been heard yet.
pub trait Line: Send + Sync {
    /// Opens the microphone, in place of whoever listened before. In a call the bot's own voice is taken out
    /// of what it hears. May take a moment, so don't call it where nothing may wait. Returns what it heard right
    /// before, at most `BEFORE`, when it was standing by.
    fn listen(&self, is_call: bool, heard: Heard) -> Result<Vec<f32>, String>;
    /// Lets go of the microphone, unless it stands by. Once this returns, `heard` is no longer called.
    fn stop_listening(&self);
    /// Whether to keep the microphone open between recordings, so the next one starts at once and has the first
    /// word. Only the last bit is remembered, and never leaves the memory.
    fn stand_by(&self, is_on: bool);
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

/// How far getting the ears ready is: `part` goes from 0 to 1, and `bytes` is all that's downloaded, when that's
/// known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub part: f64,
    pub bytes: Option<u64>,
}

pub trait Sense: Send {
    /// How surely there's a voice in the next `BLOCK` of the stream, from 0 to 1. None when it can't tell.
    fn voice(&mut self, block: &[f32]) -> Option<f32>;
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

/// How much from before the key was pressed goes into a recording: people start talking as they press it.
pub const BEFORE: usize = RATE * 45 / 100;
/// How long a recording goes on after the key was let go. People often do that on their last word.
const AFTER: Range<usize> = RATE / 5..RATE * 3 / 5;
/// 30 ms, short enough for the gaps between words and long enough for the lowest voice.
const MOMENT: usize = RATE * 3 / 100;
/// Quieter than this isn't someone at the microphone, in dB.
const QUIET: f32 = -50.0;
/// How much louder a voice is than the room, in dB.
const ABOVE_ROOM: f32 = 12.0;

/// How loud each moment is, in dB.
fn moments(sound: &[f32]) -> impl Iterator<Item = f32> {
    let power = |it: &[f32]| it.iter().map(|it| it * it).sum::<f32>() / it.len() as f32;
    sound.rchunks_exact(MOMENT).map(move |it| 10.0 * (power(it) + 1e-12).log10())
}

/// Whether something at the end of this sound is loud, and stands out from the room as it was in the rest of it.
fn ends_loud(sound: &[f32], end: usize) -> bool {
    let mut all: Vec<f32> = moments(sound).collect();
    let loudest = all.iter().take(end / MOMENT).copied().fold(f32::MIN, f32::max);
    let place = all.len() / 10;
    loudest >= QUIET && loudest >= *all.select_nth_unstable_by(place, f32::total_cmp).1 + ABOVE_ROOM
}

/// Whether a recording is complete, with this many samples from before the key was let go: not while they're still
/// talking, within limits.
pub fn is_complete(sound: &[f32], before: usize) -> bool {
    let after = sound.len().saturating_sub(before);
    after >= AFTER.end || after >= AFTER.start && !ends_loud(sound, RATE / 8)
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
    let hear = |before: usize| {
        let text = ears.transcribe(&padded(before))?;
        // A lone full stop isn't a word.
        Ok::<_, String>(Some(text.trim().to_string()).filter(|text| text.contains(char::is_alphanumeric)))
    };
    // There was a voice, so nothing is wrong. Short words sometimes need more quiet before them.
    Ok(hear(0)?.map_or_else(|| hear(RATE / 2), |text| Ok(Some(text)))?.unwrap_or_default())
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
    /// The last few seconds, for when `sense` can't tell.
    room: Vec<f32>,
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
            room: vec![],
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
        self.room.extend(&heard);
        self.room.drain(..self.room.len().saturating_sub(BLOCK * 12));
        // Without the model, anything that stands out from the room may be a voice.
        let chance = self.sense.voice(&heard).unwrap_or_else(|| if ends_loud(&self.room, BLOCK) { 0.9 } else { 0.0 });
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
        fn voice(&mut self, block: &[f32]) -> Option<f32> {
            Some(block[0])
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

    /// Bursts like words, 180 ms each with gaps of 60 ms.
    fn talk(count: usize) -> Vec<f32> {
        (0..count).map(|it| if it % (RATE * 24 / 100) < RATE * 18 / 100 { 0.2 } else { 0.001 }).collect()
    }

    #[test]
    fn a_recording_goes_on_until_the_last_word_is_in() {
        let ends_after = |after: &[f32]| {
            let sound = [&vec![0.001; RATE / 2], &talk(RATE), after].concat();
            let before = sound.len() - after.len();
            let is_over = |it: &usize| is_complete(&sound[..before + it * RATE / 1_000], before);
            (0..=after.len() * 1_000 / RATE).step_by(10).find(is_over)
        };
        let quiet = vec![0.001; RATE];
        assert_eq!(ends_after(&quiet), Some(200));
        let (word, rest) = (talk(RATE * 3 / 10), &quiet);
        let end = ends_after(&[&word[..], rest].concat()).unwrap();
        assert!((300..=450).contains(&end), "{end}");
        assert_eq!(ends_after(&talk(RATE)), Some(600));
        // The same noise as all along is the room, however loud.
        let fan = vec![0.1; RATE];
        assert!(is_complete(&[&fan[..], &fan[..RATE / 5]].concat(), RATE));
    }

    #[test]
    fn without_the_model_it_goes_by_loudness() {
        struct Lost;
        impl Sense for Lost {
            fn voice(&mut self, _: &[f32]) -> Option<f32> {
                None
            }
        }
        let hears = |sound: &[f32]| {
            let mut turns = TurnDetector::new(Box::new(Lost));
            turns.push(&vec![0.001; BLOCK * 2]);
            turns.push(sound);
            while turns.next().is_some() {}
            turns.voice >= ENOUGH_VOICE
        };
        assert!(hears(&talk(RATE)));
        assert!(!hears(&vec![0.0; RATE * 2]));
        assert!(!hears(&vec![0.002; RATE * 2]), "a quiet room");
        assert!(!hears(&[vec![0.3; RATE / 50], vec![0.001; RATE]].concat()), "a click");
        // Too soft for someone at the microphone.
        assert!(!hears(&talk(RATE).iter().map(|it| it * 0.01).collect::<Vec<_>>()));
    }

    #[test]
    fn a_lone_full_stop_is_not_a_word() {
        struct Dot;
        impl Ears for Dot {
            fn transcribe(&self, _: &[f32]) -> Result<String, String> {
                Ok(" . ".into())
            }
            fn sense(&self) -> Box<dyn Sense> {
                Box::new(FirstSample)
            }
        }
        let sound = [block(0.9, 0.3), block(0.9, 0.3)].concat();
        assert_eq!(words(&(Arc::new(Dot) as Arc<dyn Ears>), &sound).unwrap(), "");
    }

    #[test]
    fn words_need_a_voice_and_get_a_second_try_after_some_quiet() {
        let ears: Arc<dyn Ears> = Arc::new(FirstSample);
        assert_eq!(words(&ears, &block(0.9, 0.3)).unwrap(), "");
        let sound = [block(0.9, 0.3), block(0.9, 0.3)].concat();
        assert_eq!(words(&ears, &sound).unwrap(), format!("after quiet, {}", 8_000 + BLOCK * 2 + 4_800));
    }
}
