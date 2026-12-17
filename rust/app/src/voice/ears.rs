//! The real `Ears`: FluidAudio on a Mac, sherpa-onnx with Silero on Windows.

#[cfg(target_os = "macos")]
mod fluid;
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

use super::{BLOCK, Ears, RATE, models};

/// Loads the ears, and downloads them first when they aren't there yet. `progress` goes from 0 to 1 while it
/// does. On Windows they go in the folder `models`; a Mac uses FluidAudio's own folder, like the Swift app.
/// Takes a while, so it belongs on a thread of its own.
pub fn load(models: &Path, progress: impl Fn(f64) + Sync) -> Result<Arc<dyn Ears>, String> {
    static LOADED: Mutex<Option<Arc<dyn Ears>>> = Mutex::new(None);
    models::once(&LOADED, || {
        #[cfg(target_os = "macos")]
        let ears = {
            _ = models;
            fluid::Fluid::load(&progress)?
        };
        #[cfg(windows)]
        let ears = sherpa::Sherpa::load(models, &progress)?;
        // The first run is slow; do it now.
        ears.transcribe(&[0.0; RATE])?;
        ears.sense().voice(&[0.0; BLOCK]);
        Ok(Arc::new(ears))
    })
}
