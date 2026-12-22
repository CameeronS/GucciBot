//! The real `Ears`: FluidAudio on a Mac, sherpa-onnx with Silero on Windows.

#[cfg(target_os = "macos")]
mod fluid;
#[cfg(any(windows, test))]
mod parakeet;
#[cfg(any(windows, all(test, feature = "sherpa")))]
mod sherpa;
#[cfg(any(windows, test))]
mod silero;
#[cfg(test)]
mod trial;

use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use super::{BLOCK, Ears, Progress, RATE, models};

/// Loads the ears, and downloads them first when they aren't there yet, saying how far along it is. On Windows
/// they go in the folder `models`; a Mac uses FluidAudio's own folder, like the Swift app. Takes a while, so it
/// belongs on a thread of its own.
pub fn load(models: &Path, progress: impl Fn(Progress) + Sync) -> Result<Arc<dyn Ears>, String> {
    static LOADED: Mutex<Option<Arc<dyn Ears>>> = Mutex::new(None);
    models::once(&LOADED, || {
        #[cfg(target_os = "macos")]
        let ears = {
            _ = models;
            warmed(fluid::Fluid::load(&progress)?)?
        };
        #[cfg(windows)]
        let ears = {
            let folder = models.to_owned();
            let open: parakeet::Open =
                Arc::new(move |parakeet| warmed(sherpa::Sherpa::load(parakeet, &models::silero(&folder)?)?));
            parakeet::hear(models, models::parakeet(), open, &progress, std::time::Duration::from_secs(600))?
        };
        // The tests run on Linux too, with pretend ears.
        #[cfg(not(any(windows, target_os = "macos")))]
        let ears: Arc<dyn Ears> = Err("GucciBot can only hear on a Mac or Windows.")?;
        Ok(ears)
    })
}

/// The first time they hear is slow, so that's done here.
fn warmed(ears: impl Ears + 'static) -> Result<Arc<dyn Ears>, String> {
    ears.transcribe(&[0.0; RATE])?;
    ears.sense().voice(&[0.0; BLOCK]);
    Ok(Arc::new(ears))
}
