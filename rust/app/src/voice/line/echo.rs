//! Brings what the microphone hears to the rate everything else works at, and in a call takes the bot's own
//! voice back out of it.

use sonora::{AudioProcessing, Config, StreamConfig, config::EchoCanceller};

use super::{super::RATE, resampler::Resampler};

/// Echo is removed ten milliseconds at a time.
const STEP: usize = RATE / 100;

pub struct Cleaner {
    remover: Option<AudioProcessing>,
    played: Side,
    heard: Side,
}

#[derive(Default)]
struct Side {
    resampler: Option<Resampler>,
    /// Not enough for a step yet.
    rest: Vec<f32>,
}

impl Side {
    fn push(&mut self, sound: &[f32], rate: u32) {
        let resampler = self.resampler.take().filter(|it| it.from == rate);
        let resampler = self.resampler.insert(resampler.unwrap_or_else(|| Resampler::new(rate, RATE as u32)));
        self.rest.extend(resampler.all(sound));
    }

    fn steps(&mut self) -> Vec<f32> {
        self.rest.drain(..self.rest.len() / STEP * STEP).collect()
    }
}

impl Cleaner {
    pub fn new(is_call: bool) -> Self {
        let remover = is_call.then(|| {
            let one = StreamConfig::new(RATE as u32, 1);
            let config = Config { echo_canceller: Some(EchoCanceller::default()), ..Config::default() };
            AudioProcessing::builder().config(config).capture_config(one).render_config(one).build()
        });
        Self { remover, played: Side::default(), heard: Side::default() }
    }

    /// Learns what comes out of the speakers.
    pub fn played(&mut self, sound: &[f32], rate: u32) {
        let Some(remover) = &mut self.remover else { return };
        self.played.push(sound, rate);
        for step in self.played.steps().chunks(STEP) {
            _ = remover.process_render_f32(&[step], &mut [&mut [0.0; STEP]]);
        }
    }

    /// What the microphone heard, without the bot's own voice.
    pub fn heard(&mut self, sound: &[f32], rate: u32) -> Vec<f32> {
        self.heard.push(sound, rate);
        let Some(remover) = &mut self.remover else { return std::mem::take(&mut self.heard.rest) };
        let sound = self.heard.steps();
        let mut clean = sound.clone();
        for (step, clean) in sound.chunks(STEP).zip(clean.chunks_mut(STEP)) {
            _ = remover.process_capture_f32(&[step], &mut [clean]);
        }
        clean
    }
}
