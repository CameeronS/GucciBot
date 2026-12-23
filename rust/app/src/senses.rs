//! The one place where the real microphone, speakers, ears and voice come from.

use std::sync::Arc;

use futures_util::FutureExt;

use crate::{
    bot::Senses,
    elevenlabs::ElevenLabs,
    voice::{ears, line, speech},
};

pub fn real(elevenlabs: Option<Arc<ElevenLabs>>) -> Senses {
    #[cfg(debug_assertions)]
    if guccibot_home::stand_in::is_on() && (cfg!(target_os = "macos") || guccibot_home::stand_in::is_alone()) {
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

/// On a Mac, and elsewhere when it's alone, a copy that's being verified has a microphone that hears nothing. The real one
/// would have macOS ask the user for it, and the models would be downloaded for each copy.
#[cfg(debug_assertions)]
mod stand_in {
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering::SeqCst},
    };

    use guccibot_home::voice::{Ears, Heard, Line, Sense, Voice};

    use super::*;

    pub fn senses(elevenlabs: Option<Arc<ElevenLabs>>) -> Senses {
        Senses {
            elevenlabs,
            line: Arc::new(Silent::default()),
            may_listen: || async { true }.boxed_local(),
            load_voice: Some(Arc::new(|_| Ok(Arc::new(Mute)))),
            load_ears: Arc::new(|_, _| Ok(Arc::new(Deaf))),
            ..Senses::none()
        }
    }

    /// Nobody ever says anything here, and what's played is over at once.
    #[derive(Default)]
    struct Silent {
        /// Whoever listens takes it for a lost microphone when this is dropped.
        heard: Mutex<Option<Heard>>,
        reached: AtomicUsize,
    }

    impl Line for Silent {
        fn listen(&self, _: bool, heard: Heard) -> Result<Vec<f32>, String> {
            *self.heard.lock().unwrap() = Some(heard);
            Ok(vec![])
        }

        fn stop_listening(&self) {
            *self.heard.lock().unwrap() = None;
        }

        fn stand_by(&self, _: bool) {}

        fn play(&self, _: &[f32], _: u32, sentence: usize) {
            self.reached.store(sentence, SeqCst);
        }

        fn stop_playing(&self) {}

        fn set_low(&self, _: bool) {}

        fn is_playing(&self) -> bool {
            false
        }

        fn reached(&self) -> Option<usize> {
            Some(self.reached.load(SeqCst))
        }
    }

    struct Mute;

    impl Voice for Mute {
        fn names(&self) -> Vec<String> {
            vec!["Harper".into()]
        }

        fn speak(&self, _: &str, _: &str, sound: &mut dyn FnMut(&[f32]) -> bool) -> Result<(), String> {
            sound(&[0.0; 240]);
            Ok(())
        }

        fn rate(&self) -> u32 {
            24_000
        }
    }

    struct Deaf;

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
