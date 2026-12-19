//! Parakeet through sherpa-onnx. Its voice detection only says yes or no, so that's `silero`'s job.

use std::{path::Path, sync::Arc};

use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig};

use super::silero::{Silero, Stream};
use crate::voice::{BLOCK, Ears, Progress, RATE, Sense, level, models};

const LONGEST: usize = RATE * 40;

pub struct Sherpa {
    parakeet: OfflineRecognizer,
    /// Without it, `TurnDetector` goes by how loud it is.
    silero: Option<Arc<Silero>>,
}

impl Sherpa {
    pub fn load(models: &Path, progress: &dyn Fn(Progress)) -> Result<Self, String> {
        let (folder, silero) = models::ears(models, progress)?;
        let path = |name: &str| Some(folder.join(name).to_string_lossy().into_owned());
        let mut config = OfflineRecognizerConfig::default();
        config.model_config.transducer = OfflineTransducerModelConfig {
            encoder: path("encoder.int8.onnx"),
            decoder: path("decoder.int8.onnx"),
            joiner: path("joiner.int8.onnx"),
        };
        config.model_config.tokens = path("tokens.txt");
        config.model_config.model_type = Some("nemo_transducer".into());
        config.model_config.num_threads = 4;
        let parakeet = OfflineRecognizer::create(&config).ok_or("I couldn't load what turns your voice into words.")?;
        Ok(Self { parakeet, silero: Silero::load(&silero).map(Arc::new) })
    }
}

impl Ears for Sherpa {
    fn transcribe(&self, sound: &[f32]) -> Result<String, String> {
        // With hardly any sound sherpa-onnx takes the whole program down. FluidAudio refuses as little as this too.
        if sound.len() < RATE * 3 / 10 {
            return Err("That was too short to hear any words.".into());
        }
        let hear = |part: &[f32]| {
            let stream = self.parakeet.create_stream();
            stream.accept_waveform(RATE as i32, part);
            self.parakeet.decode(&stream);
            Ok(stream.get_result().ok_or("I couldn't turn your voice into words.")?.text.trim().to_string())
        };
        Ok(parts(sound).into_iter().map(hear).collect::<Result<Vec<_>, String>>()?.join(" "))
    }

    fn sense(&self) -> Box<dyn Sense> {
        match &self.silero {
            Some(silero) => Box::new(Stream::new(silero.clone())),
            None => Box::new(Lost),
        }
    }
}

/// Stands in for a model that can't be read.
struct Lost;

impl Sense for Lost {
    fn voice(&mut self, _: &[f32]) -> Option<f32> {
        None
    }
}

/// Cuts a long recording at quiet moments, because the memory it takes grows much faster than its length: a
/// gigabyte for two minutes. FluidAudio does this by itself.
fn parts(mut sound: &[f32]) -> Vec<&[f32]> {
    let mut parts = vec![];
    while sound.len() > LONGEST {
        let quietest = (LONGEST / 2..LONGEST - RATE).step_by(BLOCK / 2).min_by(|a, b| {
            let [a, b] = [a, b].map(|at| level(&sound[*at..at + BLOCK]));
            a.total_cmp(&b)
        });
        let (part, rest) = sound.split_at(quietest.unwrap() + BLOCK / 2);
        parts.push(part);
        sound = rest;
    }
    parts.push(sound);
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_long_recordings_where_it_is_quiet() {
        let mut sound = vec![0.5; RATE * 60];
        assert_eq!(parts(&sound[..LONGEST]).len(), 1);
        sound[RATE * 25..RATE * 26].fill(0.0);
        let parts = parts(&sound);
        assert_eq!(parts.concat(), sound);
        assert_eq!(parts.len(), 2);
        assert!((RATE * 25..RATE * 26).contains(&parts[0].len()));
    }
}
