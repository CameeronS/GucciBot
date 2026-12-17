//! The bots and their conversations, as one thing the screens can watch and talk to.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use crate::view::{Act, View};

/// Something for the windows to react to.
#[derive(Debug, Clone)]
pub enum Change {
    /// What the screens should show from now on.
    View(Box<View>),
    /// How loud the microphone is, from 0 to 1, about ten times a second while it's open.
    Level(f32),
    /// A page to open in the user's browser.
    Open(String),
    /// Something the user was doing elsewhere is done, so the chat comes to the front.
    Front,
}

pub enum Attachment {
    File(PathBuf),
    Pasted { name: String, data: Vec<u8> },
}

/// The same bots however often it's cloned. Nothing here waits, so it's safe to call from any window.
#[derive(Clone)]
pub struct Bot {
    view: Arc<Mutex<View>>,
}

impl Bot {
    /// Wakes the bots up. `tell` hears of every change, from any thread.
    pub fn start(tell: impl Fn(Change) + Send + Sync + 'static) -> Self {
        _ = tell;
        todo!()
    }

    /// Only shows this, for trying out the screens.
    #[cfg(debug_assertions)]
    pub fn showing(view: View) -> Self {
        Self { view: Arc::new(Mutex::new(view)) }
    }

    pub fn view(&self) -> View {
        self.view.lock().unwrap().clone()
    }

    pub fn act(&self, act: Act) {
        _ = act;
    }

    pub fn attach(&self, files: Vec<Attachment>) {
        _ = files;
    }

    pub fn choose_icon(&self, bot: String, file: PathBuf) {
        _ = (bot, file);
    }

    /// A picture in a message or a draft, and its type.
    pub fn image(&self, id: &str) -> Option<(&'static str, Arc<[u8]>)> {
        _ = id;
        None
    }

    /// A bot's own icon, as a PNG.
    pub fn icon(&self, id: &str) -> Option<Arc<[u8]>> {
        _ = id;
        None
    }
}
