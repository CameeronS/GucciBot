//! The one place where the real microphone, speakers, ears and voice come from.

use std::sync::Arc;

use futures_util::FutureExt;

use crate::{
    bot::Senses,
    elevenlabs::ElevenLabs,
    voice::{ears, line, speech},
};

pub fn real(elevenlabs: Option<Arc<ElevenLabs>>) -> Senses {
    Senses {
        elevenlabs,
        line: Arc::new(line::DeviceLine::new()),
        may_listen: || line::may_listen().boxed_local(),
        load_voice: Some(Arc::new(|models| speech::load(models, |_| ()))),
        load_ears: Arc::new(|models, progress| ears::load(models, progress)),
        ..Senses::none()
    }
}
