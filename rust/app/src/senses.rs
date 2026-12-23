//! The one place where the real microphone, speakers, ears and voice come from.

use std::sync::Arc;

use futures_util::FutureExt;

use crate::{
    bot::Senses,
    elevenlabs::ElevenLabs,
    voice::{ears, line, speech},
};

pub fn real(elevenlabs: Option<Arc<ElevenLabs>>) -> Senses {
    #[cfg(all(debug_assertions, target_os = "macos"))]
    if guccibot_home::stand_in::is_on() {
        return stand_in::senses(elevenlabs);
    }
    Senses {
        elevenlabs,
        line: Arc::new(line::DeviceLine::new()),
        may_listen: || line::may_listen().boxed_local(),
        load_voice: Some(Arc::new(|models| speech::load(models, |_| ()))),
        load_ears: Arc::new(|models, progress| ears::load(models, progress)),
        ..Senses::none()
    }
}

/// On a Mac a copy that's being verified has a microphone that hears nothing. The real one would have macOS ask the user
/// for it, and the models would be downloaded for each copy.
#[cfg(all(debug_assertions, target_os = "macos"))]
mod stand_in {
    use guccibot_home::voice::{Ears, Sense};

    use super::*;

    struct Deaf;

    pub fn senses(elevenlabs: Option<Arc<ElevenLabs>>) -> Senses {
        let may_listen = || async { true }.boxed_local();
        Senses { elevenlabs, may_listen, load_ears: Arc::new(|_, _| Ok(Arc::new(Deaf))), ..Senses::none() }
    }

    impl Ears for Deaf {
        fn transcribe(&self, _: &[f32]) -> Result<String, String> {
            Ok(String::new())
        }

        fn sense(&self) -> Box<dyn Sense> {
            Box::new(Self)
        }
    }

    impl Sense for Deaf {
        fn voice(&mut self, _: &[f32]) -> Option<f32> {
            None
        }
    }
}
