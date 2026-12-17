//! The real `Voice`: Phonon, on the processor.

use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use ptts::{
    checkpoint::{Checkpoint, ResolveOptions},
    preprocess::Lang,
    synth::{DeviceKind, Quant, SpeechOptions, Synth},
};

use super::{Voice, models};

const DEFAULT: &str = "Harper";

struct Phonon {
    synth: Synth,
    names: Vec<String>,
}

/// Loads the voice, and downloads it first when it isn't in the folder `models` yet. `progress` goes from 0 to 1
/// while it does. Takes a while, so it belongs on a thread of its own.
pub fn load(models: &Path, progress: impl Fn(f64)) -> Result<Arc<dyn Voice>, String> {
    static LOADED: Mutex<Option<Arc<dyn Voice>>> = Mutex::new(None);
    models::once(&LOADED, || {
        let voice = Phonon::load(&models::voice(models, &progress)?).map_err(|error| error.to_string())?;
        // The first run is slow; do it now.
        voice.speak("Ready.", DEFAULT, &mut |_| true)?;
        Ok(Arc::new(voice))
    })
}

impl Phonon {
    fn load(folder: &Path) -> ptts::Result<Self> {
        let files = Checkpoint::resolve(folder, ResolveOptions { quant: Quant::Q80, weights: None })?;
        let mut synth = files.builder(Lang::En).device(DeviceKind::Cpu).build()?;
        files.register_voices(&mut synth);
        let mut names = synth.voices();
        names.retain(|name| name != "default");
        names.sort();
        Ok(Self { synth, names })
    }
}

impl Voice for Phonon {
    fn names(&self) -> Vec<String> {
        self.names.clone()
    }

    fn speak(&self, text: &str, name: &str, sound: &mut dyn FnMut(&[f32]) -> bool) -> Result<(), String> {
        let name = if self.names.iter().any(|it| it == name) { name } else { DEFAULT };
        let parts = self.synth.stream_with(text, &SpeechOptions::default().voice(name)).map_err(|error| error.to_string())?;
        for part in parts {
            if !sound(&part.map_err(|error| error.to_string())?) {
                break;
            }
        }
        Ok(())
    }

    fn rate(&self) -> u32 {
        self.synth.sample_rate()
    }
}
