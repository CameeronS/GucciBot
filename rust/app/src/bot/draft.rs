//! A bot's draft survives closing the window, switching bots and failed sends.

use std::{fs, rc::Rc};

use guccibot_core::{
    Error, Result,
    chat_image::{ChatImage, MAX_COUNT},
};

use super::{Attachment, Bots, elsewhere};
use crate::view::{Draft, Queued, Steering};

impl Draft {
    pub(super) fn is_empty(&self) -> bool {
        self.images.is_empty() && self.text.trim().is_empty()
    }

    pub(super) fn can_send(&self) -> bool {
        !self.is_empty() && !self.is_sending && !self.is_importing && self.dictation.is_none()
    }

    pub(super) fn clear(&mut self) {
        self.text.clear();
        self.images.clear();
        self.problem = None;
        self.is_sending = false;
        self.revision += 1;
    }

    pub(super) fn finish_steering(&mut self) {
        if let Some(Steering::Sending(id)) = self.steering.take() {
            self.remove_queued(&id);
            self.problem = Some("The message may have arrived. Check the conversation before sending it again.".into());
        }
    }

    pub(super) fn pause_queue(&mut self) {
        self.finish_steering();
        if let Some(message) = self.pending.take() {
            self.queued.insert(0, message);
        }
        self.is_paused = !self.queued.is_empty();
    }

    pub(super) fn remove_queued(&mut self, id: &str) -> Option<Queued> {
        if self.steering.as_ref().is_some_and(|steer| steer.id() == id) {
            return None;
        }
        let index = self.queued.iter().position(|message| message.id == id)?;
        let message = self.queued.remove(index);
        if self.queued.is_empty() {
            self.is_paused = false;
        }
        Some(message)
    }
}

impl Bots {
    pub(super) fn edit_queued(&self, id: &str) {
        let view = &mut self.change().view;
        let draft = &mut view.draft;
        if view.glance.is_some() || !draft.is_empty() || draft.is_importing || draft.is_sending || draft.dictation.is_some() {
            return;
        }
        if let Some(message) = draft.remove_queued(id) {
            draft.text = message.text;
            draft.images = message.images;
            draft.problem = None;
            draft.revision += 1;
            view.contact = message.contact;
        }
    }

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
                draft.problem = Some(format!("Attach up to {MAX_COUNT} images or videos per message."));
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
            let info = file
                .metadata()
                .ok()
                .filter(|info| info.is_file())
                .ok_or_else(|| Error::new("Choose an image, MOV or MP4 file."))?;
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            ChatImage::check_size(&name, info.len())?;
            let data = fs::read(&file).map_err(|_| Error::new("I couldn’t read that file."))?;
            ChatImage::new(&data, &name)
        }
    }
}
