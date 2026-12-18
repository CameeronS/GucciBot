//! Changes the rate of a never-ending sound, one sample at a time, so there's no click where two chunks meet.

use std::f64::consts::PI;

/// How many samples of the slower side each result looks at, to either side. More keeps more of the high tones.
const REACH: f64 = 24.0;

pub struct Resampler {
    pub from: u32,
    up: usize,
    down: usize,
    /// One filter of `length` for each of the `up` places between two samples where a result can fall.
    filters: Vec<f32>,
    length: usize,
    /// The last `length` samples, kept twice so they can always be read in one go.
    last: Vec<f32>,
    at: usize,
    /// How far the next result lies past the newest sample, in parts of `up`.
    ahead: usize,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let shared = common_divisor(from, to);
        let (up, down) = ((to / shared) as usize, (from / shared) as usize);
        let slower = (to as f64 / from as f64).min(1.0);
        let reach = REACH / slower;
        let length = (reach * 2.0).ceil() as usize;
        // The middle of the fall from all to nothing, just below half of the slower rate.
        let edge = 0.92 * slower;
        let mut filters = Vec::with_capacity(up * length);
        for place in 0..up {
            let filter = (0..length).map(|it| {
                let away = it as f64 + 1.0 - reach - place as f64 / up as f64;
                let wave = if away == 0.0 { edge } else { (PI * edge * away).sin() / (PI * away) };
                wave * window(away / reach)
            });
            let filter: Vec<f64> = filter.collect();
            let sum: f64 = filter.iter().sum();
            filters.extend(filter.iter().map(|it| (it / sum) as f32));
        }
        Self { from, up, down, filters, length, last: vec![0.0; length * 2], at: 0, ahead: up }
    }

    /// The next sample at the new rate. Asks `more` for samples at the old rate as it needs them, and returns
    /// None when there are none left for now.
    pub fn next(&mut self, mut more: impl FnMut() -> Option<f32>) -> Option<f32> {
        while self.ahead >= self.up {
            let sample = more()?;
            (self.last[self.at], self.last[self.at + self.length]) = (sample, sample);
            self.at = (self.at + 1) % self.length;
            self.ahead -= self.up;
        }
        let last = &self.last[self.at..][..self.length];
        let filter = &self.filters[self.ahead * self.length..][..self.length];
        self.ahead += self.down;
        Some(last.iter().zip(filter).map(|(sample, part)| sample * part).sum())
    }

    pub fn all(&mut self, sound: &[f32]) -> Vec<f32> {
        let mut sound = sound.iter().copied();
        std::iter::from_fn(|| self.next(|| sound.next())).collect()
    }
}

fn common_divisor(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { common_divisor(b, a % b) }
}

/// Fades the filter out towards its ends (Kaiser, about 80 dB).
fn window(place: f64) -> f64 {
    bessel(7.86 * (1.0 - place * place).max(0.0).sqrt())
}

fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for step in 1..20 {
        term *= (x / 2.0 / step as f64).powi(2);
        sum += term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(pitch: f64, rate: u32, count: usize) -> Vec<f32> {
        (0..count).map(|it| (2.0 * PI * pitch * it as f64 / rate as f64).sin() as f32).collect()
    }

    /// How loud the best matching tone of this pitch is in the sound, and how loud everything else is.
    fn split(sound: &[f32], pitch: f64, rate: u32) -> (f64, f64) {
        let (mut sine, mut cosine, mut power) = (0.0, 0.0, 0.0);
        for (it, sample) in sound.iter().enumerate() {
            let turn = 2.0 * PI * pitch * it as f64 / rate as f64;
            sine += *sample as f64 * turn.sin();
            cosine += *sample as f64 * turn.cos();
            power += (*sample as f64).powi(2);
        }
        let count = sound.len() as f64;
        let tone = 2.0 * (sine * sine + cosine * cosine) / (count * count);
        (10.0 * (tone * 2.0).log10(), 10.0 * ((power / count - tone).max(1e-12) * 2.0).log10())
    }

    #[test]
    fn a_tone_stays_the_same_tone_in_chunks_of_any_size() {
        for (from, to) in
            [(24_000, 48_000), (24_000, 44_100), (24_000, 16_000), (48_000, 16_000), (44_100, 16_000), (8_000, 16_000)]
        {
            let sound = tone(1_000.0, from, from as usize);
            let mut resampler = Resampler::new(from, to);
            let mut sizes = [1, 480, 7, 333, 1_024].into_iter().cycle();
            let (mut rest, mut result) = (&sound[..], vec![]);
            while !rest.is_empty() {
                let (chunk, after) = rest.split_at(sizes.next().unwrap().min(rest.len()));
                result.extend(resampler.all(chunk));
                rest = after;
            }
            assert!(result.len().abs_diff(to as usize) <= 1, "{from} to {to} gave {}", result.len());
            assert_eq!(result, Resampler::new(from, to).all(&sound));
            let (tone, rest) = split(&result[2_000..][..to as usize / 2], 1_000.0, to);
            assert!(tone.abs() < 0.05 && rest < -60.0, "{from} to {to}: {tone:.2} dB, and {rest:.0} dB of something else");
        }
    }

    #[test]
    fn speech_keeps_its_high_frequencies_at_desktop_output_rates() {
        for rate in [44_100, 48_000] {
            for pitch in [4_000.0, 8_000.0, 10_000.0] {
                let sound = Resampler::new(24_000, rate).all(&tone(pitch, 24_000, 6_000));
                let (gain, noise) = split(&sound[500..][..rate as usize / 5], pitch, rate);
                assert!(gain.abs() < 0.1 && noise < -60.0, "{pitch} Hz at {rate}: {gain:.3} dB, noise {noise:.1} dB");
            }
        }
    }

    #[test]
    fn web_audio_keeps_its_upper_range_on_a_48_khz_headset() {
        let pitch = 14_000.0;
        let input = tone(pitch, 44_100, 11_025);
        let mut resampler = Resampler::new(44_100, 48_000);
        let output: Vec<_> = input.chunks(1152).flat_map(|frame| resampler.all(frame)).collect();
        assert_eq!(output.len(), 12_000);
        let (gain, noise) = split(&output[500..][..9_600], pitch, 48_000);
        assert!(gain.abs() < 0.1 && noise < -60.0, "{gain:.3} dB, noise {noise:.1} dB");
    }

    #[test]
    fn what_the_slower_rate_cannot_hold_is_gone() {
        let loudness = |pitch: f64| {
            let result = Resampler::new(48_000, 16_000).all(&tone(pitch, 48_000, 48_000));
            10.0 * (result[1_000..].iter().map(|it| (*it as f64).powi(2)).sum::<f64>() / 7_500.0).log10()
        };
        assert!(loudness(6_000.0).abs() < 0.5, "{}", loudness(6_000.0));
        assert!(loudness(9_000.0) < -60.0, "{}", loudness(9_000.0));
        assert!(loudness(15_000.0) < -60.0, "{}", loudness(15_000.0));
    }
}
