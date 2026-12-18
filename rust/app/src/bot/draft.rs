//! A bot's draft survives closing the window, switching bots and failed sends.

use std::{fs, rc::Rc};

use t3bot_core::{
    Error, Result,
    chat_image::{ChatImage, MAX_COUNT},
};

use super::{Attachment, Bots, elsewhere};
use crate::view::Draft;

impl Draft {
    pub(super) fn is_empty(&self) -> bool {
        self.images.is_empty() && self.text.trim().is_empty()
    }

    pub(super) fn can_send(&self) -> bool {
        !self.is_empty() && !self.is_sending && !self.is_importing && self.dictation.is_none()
    }

    pub(super) fn clear(&mut self) {
        *self = Self { revision: self.revision + 1, is_importing: self.is_importing, ..Self::default() };
    }
}

impl Bots {
    /// File dialogs, drops and pasted screenshots all go through here.
    pub(super) fn attach(self: &Rc<Self>, files: Vec<Attachment>) {
        let bot = {
            let state = &mut *self.change();
            // The draft in the window is the only one to add to, and another bot's chat has none during a call.
            if state.view.glance.is_some() {
                return;
            }
            let draft = &mut state.view.draft;
            if draft.is_sending || draft.is_importing || files.is_empty() {
                return;
            }
            if files.len() + draft.images.len() > MAX_COUNT {
                draft.problem = Some(format!("Attach up to {MAX_COUNT} images per message."));
                return;
            }
            (draft.is_importing, draft.problem) = (true, None);
            state.current().to_string()
        };
        let this = self.clone();
        self.spawn(async move {
            for file in files {
                let image = elsewhere(|| read(file)).await.map(|image| this.keep(image));
                let state = &mut *this.change();
                let Some(draft) = state.draft_of(&bot) else { return };
                match image {
                    Ok(image) => draft.images.push(image),
                    Err(error) => draft.problem = Some(error.to_string()),
                }
            }
            if let Some(draft) = this.change().draft_of(&bot) {
                draft.is_importing = false;
            }
        });
    }
}

fn read(file: Attachment) -> Result<ChatImage> {
    match file {
        Attachment::Pasted { name, data } => ChatImage::new(&data, &name),
        Attachment::File(file) => {
            if !file.is_file() {
                return Err(Error::new("Choose an image file."));
            }
            let data = fs::read(&file).map_err(|_| Error::new("I couldn’t read that image."))?;
            ChatImage::new(&data, &file.file_name().unwrap_or_default().to_string_lossy())
        }
    }
}
