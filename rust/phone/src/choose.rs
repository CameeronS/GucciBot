//! Has the user choose pictures or a file. Only a page can open the phone's photos and camera without more rights, so
//! `phone.js` does it and sends back what it got.

use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering::Relaxed},
};

use base64::{Engine, prelude::BASE64_STANDARD};
use guccibot_homes::File;
use serde::Deserialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};
use tokio::sync::oneshot;

use crate::Phone;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Pictures,
    Picture,
    Skill,
}

/// The choice that's open. The user can only have one, so a new one ends it.
#[derive(Default)]
pub struct Choosing {
    count: AtomicU64,
    open: Mutex<Option<(u64, oneshot::Sender<Vec<File>>)>>,
}

impl Choosing {
    fn begin(&self) -> (u64, oneshot::Receiver<Vec<File>>) {
        let id = self.count.fetch_add(1, Relaxed) + 1;
        let (chosen, wait) = oneshot::channel();
        *self.open.lock().unwrap() = Some((id, chosen));
        (id, wait)
    }

    /// What the page got for this choice, unless there's a newer one.
    pub fn end(&self, chosen: Chosen) -> Result<(), String> {
        let files =
            chosen.files.into_iter().map(Sent::file).collect::<Option<Vec<_>>>().ok_or("The file came through broken.")?;
        if let Some((_, tell)) = self.open.lock().unwrap().take_if(|(id, _)| *id == chosen.id) {
            _ = tell.send(files);
        }
        Ok(())
    }
}

/// From the page. No files when the user chose none.
#[derive(Deserialize)]
pub struct Chosen {
    id: u64,
    files: Vec<Sent>,
}

#[derive(Deserialize)]
struct Sent {
    name: String,
    /// In base64, as Android only passes on text.
    data: String,
}

impl Sent {
    fn file(self) -> Option<File> {
        Some(File::new(&self.name, BASE64_STANDARD.decode(self.data).ok()?))
    }
}

/// Waits until the user has chosen. Nothing when they didn't.
pub async fn files(app: &AppHandle, kind: Kind) -> Vec<File> {
    let (id, wait) = app.state::<Phone>().choosing.begin();
    let what = match kind {
        Kind::Pictures => "pictures",
        Kind::Picture => "picture",
        Kind::Skill => "skill",
    };
    call(app, "choose", &[json!(id), json!(what)]);
    wait.await.unwrap_or_default()
}

/// Shows the user a sentence, where the page wouldn't.
pub fn tell(app: &AppHandle, text: &str) {
    call(app, "tell", &[json!(text)]);
}

/// Calls something in `phone.js`.
fn call(app: &AppHandle, what: &str, with: &[Value]) {
    let with: Vec<_> = with.iter().map(Value::to_string).collect();
    if let Some(window) = app.get_webview_window("main") {
        _ = window.eval(format!("guccibotPhone.{what}({})", with.join(", ")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(id: u64, data: &str) -> Chosen {
        serde_json::from_value(json!({"id": id, "files": [{"name": "/a/b.png", "data": data}]})).unwrap()
    }

    #[test]
    fn gives_what_the_page_sends() {
        let choosing = Choosing::default();
        let (id, mut wait) = choosing.begin();
        choosing.end(chosen(id, "aGk=")).unwrap();
        assert_eq!(wait.try_recv().unwrap(), [File::new("b.png", *b"hi")]);
        // Again changes nothing.
        choosing.end(chosen(id, "aGk=")).unwrap();
    }

    #[test]
    fn a_new_choice_ends_the_last_one() {
        let choosing = Choosing::default();
        let (first, mut left) = choosing.begin();
        let (second, mut wait) = choosing.begin();
        assert!(matches!(left.try_recv(), Err(oneshot::error::TryRecvError::Closed)));
        choosing.end(chosen(first, "aGk=")).unwrap();
        assert!(matches!(wait.try_recv(), Err(oneshot::error::TryRecvError::Empty)));
        choosing.end(chosen(second, "aGk=")).unwrap();
        assert_eq!(wait.try_recv().unwrap().len(), 1);
    }

    #[test]
    fn a_broken_file_is_said() {
        let choosing = Choosing::default();
        let (id, _wait) = choosing.begin();
        assert!(choosing.end(chosen(id, "not base64!")).is_err());
    }
}
