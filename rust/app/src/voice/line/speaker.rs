//! What's waiting to be said, and how much of it was really heard.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use super::resampler::Resampler;

const LOW: f32 = 0.3;
/// How long a room and a microphone still have the last of a sound.
const LINGER: Duration = Duration::from_millis(60);

#[derive(Default)]
pub struct Speaker {
    /// Everything that hasn't been heard completely yet.
    chunks: VecDeque<Chunk>,
    /// The chunk and the sample in it that the speakers get next.
    next: (usize, usize),
    /// How much of the first chunk was heard.
    heard: usize,
    /// Sound takes a moment from here to the ear, over Bluetooth a fifth of a second. This is when each piece
    /// the speakers got will have been heard, and how long it is.
    given: VecDeque<(Instant, usize)>,
    reached: Option<usize>,
    /// When the last of what was playing as it stopped has been heard.
    quiet_at: Option<Instant>,
    pub is_low: bool,
    volume: f32,
    resampler: Option<Resampler>,
}

struct Chunk {
    sound: Vec<f32>,
    rate: u32,
    sentence: usize,
}

impl Speaker {
    pub fn add(&mut self, sound: Vec<f32>, rate: u32, sentence: usize) {
        self.chunks.push_back(Chunk { sound, rate, sentence });
    }

    /// Fills the next piece for the speakers, which starts to be heard after `delay`. Runs where the sound
    /// device waits for it, so it only takes what's there.
    pub fn fill(&mut self, piece: &mut [f32], rate: u32, delay: Duration, now: Instant) {
        let volume = if self.is_low { LOW } else { 1.0 };
        // Takes a few milliseconds to get there, as a jump would click.
        let ease = 1.0 / (0.005 * rate as f32);
        let mut count = 0;
        for sample in piece.iter_mut() {
            if let Some(chunk) = self.chunks.get(self.next.0)
                && self.resampler.as_ref().is_none_or(|it| it.from != chunk.rate)
            {
                self.resampler = Some(Resampler::new(chunk.rate, rate));
            }
            let (chunks, next) = (&self.chunks, &mut self.next);
            let more = || {
                let Some(chunk) = chunks.get(next.0) else { return Some(0.0) };
                let sample = chunk.sound[next.1];
                count += 1;
                *next = if next.1 + 1 < chunk.sound.len() { (next.0, next.1 + 1) } else { (next.0 + 1, 0) };
                Some(sample)
            };
            self.volume += (volume - self.volume) * ease;
            *sample = self.resampler.as_mut().and_then(|it| it.next(more)).unwrap_or(0.0) * self.volume;
        }
        if count > 0 {
            self.given.push_back((now + delay + Duration::from_secs_f64(piece.len() as f64 / rate as f64), count));
        }
    }

    /// Forgets what was heard by now.
    fn settle(&mut self, now: Instant) {
        while let Some((_, count)) = self.given.pop_front_if(|(at, _)| *at <= now) {
            self.heard += count;
            while let Some(chunk) = self.chunks.front() {
                if self.heard > 0 {
                    self.reached = Some(chunk.sentence);
                }
                if self.heard < chunk.sound.len() {
                    break;
                }
                self.heard -= chunk.sound.len();
                self.next.0 -= 1;
                self.chunks.pop_front();
            }
        }
    }

    pub fn is_playing(&mut self, now: Instant) -> bool {
        self.settle(now);
        !self.chunks.is_empty()
    }

    /// Whether a microphone still hears what was playing as it stopped.
    pub fn is_fading(&self, now: Instant) -> bool {
        self.quiet_at.is_some_and(|it| now < it + LINGER)
    }

    pub fn reached(&mut self, now: Instant) -> Option<usize> {
        self.settle(now);
        self.reached
    }

    /// Goes back to the first sound that wasn't heard, for other speakers.
    pub fn rewind(&mut self, now: Instant) {
        self.settle(now);
        self.given.clear();
        self.next = (0, self.heard);
        self.resampler = None;
        self.volume = 0.0;
    }

    pub fn stop(&mut self) {
        self.quiet_at = self.given.back().map(|(at, _)| *at).or(self.quiet_at);
        self.chunks.clear();
        self.given.clear();
        (self.next, self.heard, self.is_low) = ((0, 0), 0, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// Plays `count` milliseconds at 48 kHz.
    fn play(speaker: &mut Speaker, count: usize, delay: Duration, now: Instant) -> Vec<f32> {
        let mut piece = vec![9.0; count * 48];
        speaker.fill(&mut piece, 48_000, delay, now);
        piece
    }

    fn chunk(count: usize) -> Vec<f32> {
        vec![0.5; count * 24]
    }

    #[test]
    fn follows_what_was_heard_and_not_what_was_handed_over() {
        let (mut speaker, start) = (Speaker::default(), Instant::now());
        speaker.add(chunk(20), 24_000, 4);
        speaker.add(chunk(20), 24_000, 5);
        assert_eq!((speaker.is_playing(start), speaker.reached(start)), (true, None));
        // All of it is handed over at once, but takes 200 ms to get to the ear.
        for part in 0..5 {
            play(&mut speaker, 10, MS * 200, start + MS * 10 * part);
        }
        assert_eq!(speaker.reached(start + MS * 205), None);
        assert_eq!(speaker.reached(start + MS * 211), Some(4));
        assert_eq!(speaker.reached(start + MS * 229), Some(4));
        assert_eq!(speaker.reached(start + MS * 231), Some(5));
        assert!(speaker.is_playing(start + MS * 239));
        assert!(!speaker.is_playing(start + MS * 251));
        assert_eq!(speaker.reached(start + MS * 999), Some(5));
    }

    #[test]
    fn stops_at_once_and_is_loud_again() {
        let (mut speaker, now) = (Speaker::default(), Instant::now());
        speaker.add(chunk(100), 24_000, 0);
        speaker.is_low = true;
        assert!((play(&mut speaker, 50, MS, now).last().unwrap() - 0.15).abs() < 0.001);
        speaker.stop();
        assert!(!speaker.is_playing(now));
        assert!(play(&mut speaker, 10, MS, now)[100..].iter().all(|it| it.abs() < 0.001));
        speaker.add(chunk(100), 24_000, 1);
        assert!((play(&mut speaker, 50, MS, now).last().unwrap() - 0.5).abs() < 0.001);
    }

    #[test]
    fn other_speakers_get_exactly_what_was_not_heard_yet() {
        let (mut speaker, start) = (Speaker::default(), Instant::now());
        let slope: Vec<f32> = (0..24_000).map(|it| it as f32 / 24_000.0).collect();
        slope.chunks(1_000).for_each(|it| speaker.add(it.to_vec(), 24_000, 0));
        // Half a second was handed over, and the last 100 ms of that were still on their way.
        for part in 0..50 {
            play(&mut speaker, 10, MS * 100, start + MS * 10 * part);
        }
        speaker.rewind(start + MS * 501);
        let mut piece = vec![0.0; 1_600];
        speaker.fill(&mut piece, 16_000, MS, start + MS * 501);
        assert!((piece.last().unwrap() - 0.5).abs() < 0.01, "{:?}", piece.last());
    }

    #[test]
    fn chunks_meet_without_a_click() {
        let (mut speaker, now) = (Speaker::default(), Instant::now());
        let tone: Vec<f32> = (0..24_000).map(|it| (it as f32 * 0.05).sin()).collect();
        tone.chunks(777).for_each(|it| speaker.add(it.to_vec(), 24_000, 0));
        let sound: Vec<f32> = (0..90).flat_map(|_| play(&mut speaker, 11, MS, now)).collect();
        let jump = sound[2_400..].windows(2).map(|it| (it[1] - it[0]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.026, "{jump}");
    }
}
