//! Makes speech faster or slower without changing its pitch, while it's still being made.
//!
//! It copies short overlapping pieces of the sound and lays them closer together or further apart (WSOLA). Each
//! piece is moved a little, within about one pitch period of a low voice, to where it best continues the piece
//! before it, so the voice's waves line up and nothing clicks or echoes. The pieces are faded in and out so that
//! where they overlap, their weights add up to exactly one: it's never louder than what came in.

use std::f32::consts::TAU;

/// One piece, in seconds. Long enough for two periods of a low voice, short enough that words don't smear.
const PIECE: f32 = 0.025;
/// How far a piece may move to fit, in seconds: a period of a voice at 83 Hz.
const TOLERANCE: f32 = 0.012;

pub struct Stretch(Option<Wsola>);

impl Stretch {
    /// `tempo` is how many times faster the sound goes. At 1 it goes through untouched, without delay.
    pub fn new(tempo: f32, rate: u32) -> Self {
        Self((tempo != 1.0).then(|| Wsola::new(tempo, rate)))
    }

    /// The sound so far that won't change any more.
    pub fn push(&mut self, sound: &[f32]) -> Vec<f32> {
        let Some(wsola) = &mut self.0 else { return sound.to_vec() };
        wsola.input.extend_from_slice(sound);
        let mut made = vec![];
        while wsola.step(&mut made) {}
        wsola.made += made.len();
        made
    }

    /// The rest, once the sound has ended. Altogether, the sound is `tempo` times shorter.
    pub fn finish(&mut self) -> Vec<f32> {
        let Some(wsola) = &mut self.0 else { return vec![] };
        let length = (wsola.start + wsola.input.len()) as f64 / wsola.tempo;
        let wanted = (length.round() as usize).saturating_sub(wsola.made);
        let mut made = vec![];
        while made.len() < wanted {
            if !wsola.step(&mut made) {
                // Silence after the end, so the last pieces can be laid down too.
                wsola.input.resize(wsola.input.len() + wsola.size, 0.0);
            }
        }
        made.truncate(wanted);
        wsola.made += made.len();
        made
    }
}

struct Wsola {
    tempo: f64,
    /// The length of a piece. Pieces are laid down half a piece apart.
    size: usize,
    tolerance: usize,
    /// Rises over the first half of a piece and falls over the second.
    fade: Vec<f32>,
    /// What came in and may still be needed.
    input: Vec<f32>,
    /// Where `input` starts in all that came in.
    start: usize,
    /// How many pieces have been laid down.
    pieces: usize,
    /// Where the last one came from in all that came in.
    last: Option<usize>,
    /// The second half of the last piece, faded out, waiting for the next one to overlap it.
    tail: Vec<f32>,
    made: usize,
}

impl Wsola {
    fn new(tempo: f32, rate: u32) -> Self {
        let half = (rate as f32 * PIECE / 2.0).round() as usize;
        let size = half * 2;
        let fade = (0..size).map(|n| 0.5 - 0.5 * (TAU * n as f32 / size as f32).cos()).collect();
        Self {
            tempo: f64::from(tempo),
            size,
            tolerance: (rate as f32 * TOLERANCE).round() as usize,
            fade,
            input: vec![],
            start: 0,
            pieces: 0,
            last: None,
            tail: vec![0.0; half],
            made: 0,
        }
    }

    /// Lays down the next piece, and adds the half piece that is now final to `made`. False when that needs more
    /// sound first.
    fn step(&mut self, made: &mut Vec<f32>) -> bool {
        let half = self.size / 2;
        let planned = (self.pieces as f64 * self.tempo * half as f64).round() as usize;
        // Where the last piece would have gone on: the piece that fits best looks most like that.
        let natural = self.last.map(|last| last + half);
        let end = self.start + self.input.len();
        // The first piece is laid down where it is, so the first sound comes as soon as there's one piece.
        if natural.map_or(planned, |natural| natural.max(planned + self.tolerance)) + self.size > end {
            return false;
        }
        let at = natural.map_or(planned, |natural| self.best(planned, natural));
        let piece = &self.input[at - self.start..][..self.size];
        // The very first piece doesn't fade in: there's nothing before it.
        let first = self.last.is_none();
        made.extend((0..half).map(|n| self.tail[n] + if first { piece[n] } else { self.fade[n] * piece[n] }));
        for n in 0..half {
            self.tail[n] = self.fade[half + n] * piece[half + n];
        }
        self.last = Some(at);
        self.pieces += 1;
        // Forget what neither the next piece nor what it's compared with can need.
        let next = (self.pieces as f64 * self.tempo * half as f64).round() as usize;
        let needed = next.saturating_sub(self.tolerance).min(at + half).max(self.start);
        self.input.drain(..needed - self.start);
        self.start = needed;
        true
    }

    /// Where near `planned` a piece best continues the one that ended at `natural`.
    fn best(&self, planned: usize, natural: usize) -> usize {
        let wanted = &self.input[natural - self.start..][..self.size];
        let first = planned.saturating_sub(self.tolerance).max(self.start);
        let last = planned + self.tolerance;
        let score = |at: usize| likeness(wanted, &self.input[at - self.start..][..self.size]);
        // Every other place first, then its neighbours. Ties keep the planned place, as in silence.
        let mut best = (planned, score(planned));
        for at in (first..=last).step_by(2) {
            let found = score(at);
            if found > best.1 {
                best = (at, found);
            }
        }
        let around = best.0;
        for at in [around.saturating_sub(1).max(first), (around + 1).min(last)] {
            let found = score(at);
            if found > best.1 {
                best = (at, found);
            }
        }
        best.0
    }
}

/// How much `piece` looks like `wanted`, whatever its loudness. Only every other sample, which is plenty for a voice.
fn likeness(wanted: &[f32], piece: &[f32]) -> f32 {
    let (mut together, mut power) = (0.0, 0.0);
    for n in (0..piece.len()).step_by(2) {
        together += wanted[n] * piece[n];
        power += piece[n] * piece[n];
    }
    together / (power + 1e-9f32).sqrt()
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    const RATE: u32 = 24_000;

    /// The pitch of a voiced stretch, from where it best repeats itself, between 60 and 400 Hz.
    fn pitch(sound: &[f32], rate: u32) -> f32 {
        let (shortest, longest) = (rate as usize / 400, rate as usize / 60);
        let length = sound.len() - longest - 1;
        let likeness = |lag: usize| {
            let (mut together, mut a, mut b) = (0.0f64, 1e-12f64, 1e-12f64);
            for n in 0..length {
                let (x, y) = (f64::from(sound[n]), f64::from(sound[n + lag]));
                (together, a, b) = (together + x * y, a + x * x, b + y * y);
            }
            together / (a * b).sqrt()
        };
        let scores: Vec<f64> = (shortest - 1..=longest + 1).map(likeness).collect();
        // The first lag close to the best one, so a whole number of periods doesn't win by chance.
        let top = scores.iter().copied().fold(f64::MIN, f64::max);
        let at = (1..scores.len() - 1)
            .find(|&i| scores[i] > 0.9 * top && scores[i] >= scores[i - 1] && scores[i] >= scores[i + 1])
            .unwrap_or(1);
        let (left, middle, right) = (scores[at - 1], scores[at], scores[at + 1]);
        let shift = 0.5 * (left - right) / (left - 2.0 * middle + right);
        rate as f32 / ((shortest - 1 + at) as f64 + shift) as f32
    }

    /// A voice-like tone at `pitch(t)` Hz, with five harmonics that get softer.
    fn tone(seconds: f64, pitch: impl Fn(f64) -> f64) -> Vec<f32> {
        let mut phase = 0.0;
        (0..(seconds * f64::from(RATE)) as usize)
            .map(|n| {
                phase += TAU * pitch(n as f64 / f64::from(RATE)) / f64::from(RATE);
                (1..=5).map(|h| 0.6 / h as f64 * (phase * h as f64).sin()).sum::<f64>() as f32 * 0.5
            })
            .collect()
    }

    fn stretched(sound: &[f32], tempo: f32, chunk: usize) -> Vec<f32> {
        let mut stretch = Stretch::new(tempo, RATE);
        let mut out: Vec<f32> = sound.chunks(chunk).flat_map(|it| stretch.push(it)).collect();
        out.extend(stretch.finish());
        out
    }

    fn peak(sound: &[f32]) -> f32 {
        sound.iter().fold(0.0, |peak, it| peak.max(it.abs()))
    }

    #[test]
    fn at_normal_speed_the_sound_goes_through_untouched() {
        let sound = tone(0.5, |_| 120.0);
        let mut stretch = Stretch::new(1.0, RATE);
        assert_eq!(stretch.push(&sound[..10]), &sound[..10]);
        assert_eq!(stretch.push(&sound[10..]), &sound[10..]);
        assert!(stretch.finish().is_empty());
    }

    #[test]
    fn a_steady_voice_keeps_its_pitch_and_loudness_faster_and_slower() {
        let sound = tone(1.5, |_| 120.0);
        let heard = pitch(&sound[RATE as usize / 2..][..4_800], RATE);
        assert!((heard - 120.0).abs() < 0.5, "{heard}");
        for tempo in [0.7, 0.85, 1.15, 1.25, 1.5] {
            let out = stretched(&sound, tempo, 4_000);
            assert_eq!(out.len(), (sound.len() as f64 / f64::from(tempo)).round() as usize, "{tempo}");
            assert_eq!(&out[..100], &sound[..100], "the first sound starts as it was");
            for at in [0.3, 0.5, 0.7] {
                let middle = &out[(out.len() as f32 * at) as usize..][..4_800];
                let heard = pitch(middle, RATE);
                assert!((heard - 120.0).abs() < 120.0 * 0.02, "{tempo}× at {at}: {heard} Hz");
            }
            assert!(peak(&out) <= peak(&sound) * 1.001, "{tempo}×: {} over {}", peak(&out), peak(&sound));
        }
    }

    #[test]
    fn a_rising_voice_rises_just_as_high_in_less_or_more_time() {
        // From 100 to 250 Hz over two seconds.
        let rising = |t: f64| 100.0 + 75.0 * t;
        let sound = tone(2.0, rising);
        for tempo in [0.7, 1.5] {
            let out = stretched(&sound, tempo, 1_234);
            for seconds in [0.4, 0.8, 1.2] {
                let then = seconds / f64::from(tempo);
                let Some(middle) = out.get((then * f64::from(RATE)) as usize..).and_then(|it| it.get(..2_400)) else {
                    continue;
                };
                // The pitch it had in the middle of the piece that was measured.
                let expected = rising(seconds + 0.05 * f64::from(tempo)) as f32;
                let heard = pitch(middle, RATE);
                assert!((heard - expected).abs() < expected * 0.04, "{tempo}× at {seconds}s: {heard} Hz, not {expected}");
            }
        }
    }

    #[test]
    fn however_the_sound_arrives_it_comes_out_the_same() {
        let sound = tone(1.0, |t| 90.0 + 40.0 * t);
        for tempo in [0.7, 1.3] {
            let whole = stretched(&sound, tempo, sound.len());
            for chunk in [1, 333, 4_096] {
                assert_eq!(stretched(&sound, tempo, chunk), whole, "{tempo}× in chunks of {chunk}");
            }
        }
    }

    #[test]
    fn short_and_empty_sounds_still_end_at_the_right_length() {
        for length in [0, 1, 300, 700] {
            let sound = vec![0.25; length];
            let out = stretched(&sound, 1.5, 64);
            assert_eq!(out.len(), (length as f64 / 1.5).round() as usize);
            assert!(out.iter().all(|it| it.abs() <= 0.25 * 1.001));
        }
    }
}
