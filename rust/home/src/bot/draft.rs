//! A bot's draft survives closing the window, switching bots and failed sends.

use guccibot_core::chat_image::{ChatImage, MAX_COUNT};
use tokio::sync::oneshot;

use super::{Attachment, elsewhere, seats::Here};
use crate::view::Draft;

impl Draft {
    pub(super) fn is_empty(&self) -> bool {
        self.images.is_empty() && self.text.trim().is_empty()
    }

    pub(super) fn can_send(&self) -> bool {
        !self.is_empty() && !self.is_sending && !self.is_importing() && self.dictation.is_none()
    }

    pub(super) fn clear(&mut self) {
        self.text.clear();
        self.images.clear();
        self.problem = None;
        self.is_sending = false;
        self.revision += 1;
    }
}

impl Here {
    pub(super) fn edit_queued(&self, id: &str) {
        let own = &mut *self.change_own();
        let draft = &mut own.draft;
        let is_busy = draft.is_importing() || draft.is_sending || draft.dictation.is_some();
        if own.glance.is_some() || !draft.is_empty() || is_busy {
            return;
        }
        if let Some(message) = self.change().chat(&own.current).queue.remove(id) {
            draft.text = message.text;
            draft.images = message.images;
            draft.problem = None;
            draft.revision += 1;
            own.contact = message.contact;
        }
    }

    /// Pictures from a file dialog, a drop or the clipboard. `done` hears when they're in the draft.
    pub(super) fn attach(&self, files: Vec<Attachment>, done: oneshot::Sender<()>) {
        let bot = {
            let own = &mut *self.change_own();
            // The draft in the window is the only one to add to, and another bot's chat has none during a call.
            if own.glance.is_some() {
                return;
            }
            let draft = &mut own.draft;
            if draft.is_sending || files.is_empty() {
                return;
            }
            if files.len() + draft.importing + draft.images.len() > MAX_COUNT {
                draft.problem = Some(format!("Attach up to {MAX_COUNT} images per message."));
                return;
            }
            draft.importing += files.len();
            draft.problem = None;
            own.current.clone()
        };
        let this = self.clone();
        self.spawn(async move {
            for Attachment { name, data } in files {
                let image = elsewhere(move || ChatImage::new(&data, &name)).await.map(|image| this.keep(image));
                let own = &mut *this.change_own();
                let Some(draft) = own.draft_of(&bot) else { return };
                draft.importing = draft.importing.saturating_sub(1);
                match image {
                    Ok(image) => draft.images.push(image),
                    Err(error) => draft.problem = Some(error.to_string()),
                }
            }
            _ = done.send(());
        });
    }
}
