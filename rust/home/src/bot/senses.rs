//! What a device hears and speaks with, and what else the app may do on it.

use std::{path::Path, sync::Arc};

use futures_util::future::LocalBoxFuture;

use crate::voice::{Ears, Heard, Line, Progress, Voice};

pub struct Senses {
    pub elevenlabs: Option<Arc<crate::elevenlabs::ElevenLabs>>,
    pub line: Arc<dyn Line>,
    /// Asks to use the microphone, and says whether that's allowed.
    pub may_listen: fn() -> LocalBoxFuture<'static, bool>,
    /// None for a device that never speaks.
    pub load_voice: Option<LoadVoice>,
    pub load_ears: LoadEars,
    pub hotkey: Hotkey,
    pub copy: Copies,
    pub launch_at_login: Option<LaunchAtLogin>,
}

/// Has the system tell the app about these keys from now on and no others, and returns whether it will.
pub type Hotkey = Arc<dyn Fn(Option<&str>) -> bool + Send + Sync>;

/// Puts this on the clipboard, or says why it couldn't.
pub type Copies = Arc<dyn Fn(String) -> Result<(), String> + Send + Sync>;

/// Whether the system opens the app when the user logs in. A device that can't has none of this.
pub struct LaunchAtLogin {
    pub is_on: fn() -> bool,
    pub set: fn(bool) -> Result<(), String>,
}

/// Gets the voice ready with the models in this folder, or says in plain words why it can't. May take minutes.
pub type LoadVoice = Arc<dyn Fn(&Path) -> Result<Arc<dyn Voice>, String> + Send + Sync>;
/// The same for the ears, and tells how far along it is.
pub type LoadEars = Arc<dyn Fn(&Path, &(dyn Fn(Progress) + Sync)) -> Result<Arc<dyn Ears>, String> + Send + Sync>;

pub(super) const NOTHING_HERE: &str = "That doesn't work on this device.";

impl Senses {
    /// For a device that only shows the chats.
    pub fn none() -> Self {
        Self {
            elevenlabs: None,
            line: Arc::new(Silence),
            may_listen: || Box::pin(async { false }),
            load_voice: None,
            load_ears: Arc::new(|_, _| Err(NOTHING_HERE.into())),
            hotkey: Arc::new(|_| false),
            copy: Arc::new(|_| Err(NOTHING_HERE.into())),
            launch_at_login: None,
        }
    }
}

struct Silence;

impl Line for Silence {
    fn listen(&self, _: bool, _: Heard) -> Result<Vec<f32>, String> {
        Err(NOTHING_HERE.into())
    }

    fn stop_listening(&self) {}

    fn stand_by(&self, _: bool) {}

    fn play(&self, _: &[f32], _: u32, _: usize) {}

    fn stop_playing(&self) {}

    fn set_low(&self, _: bool) {}

    fn is_playing(&self) -> bool {
        false
    }

    fn reached(&self) -> Option<usize> {
        None
    }
}
