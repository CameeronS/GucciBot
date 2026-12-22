//! What the app hears and speaks with.

use std::{path::Path, sync::Arc};

use futures_util::future::LocalBoxFuture;

use crate::voice::{Ears, Line, Progress, Voice};

pub struct Senses {
    pub elevenlabs: Option<Arc<crate::elevenlabs::ElevenLabs>>,
    pub line: Arc<dyn Line>,
    /// Asks to use the microphone, and says whether that's allowed.
    pub may_listen: fn() -> LocalBoxFuture<'static, bool>,
    pub load_voice: LoadVoice,
    pub load_ears: LoadEars,
}

/// Gets the voice ready with the models in this folder, or says in plain words why it can't. May take minutes.
pub type LoadVoice = Arc<dyn Fn(&Path) -> Result<Arc<dyn Voice>, String> + Send + Sync>;
/// The same for the ears, and tells how far along it is.
pub type LoadEars = Arc<dyn Fn(&Path, &(dyn Fn(Progress) + Sync)) -> Result<Arc<dyn Ears>, String> + Send + Sync>;
