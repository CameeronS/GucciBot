//! Device-local speech preferences. Only the system credential store gets the API key.

use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

use crate::vault::{self, Item};

const STORE: &str = "Couldn't access the ElevenLabs key in secure storage. Check your permissions and try again.";
const SAVE: &str = "Couldn't save ElevenLabs settings on this computer.";
const KEY: &str = "Enter a valid ElevenLabs API key.";
const VOICE: &str = "Enter an ElevenLabs voice ID using letters, numbers, underscores or hyphens.";

trait Vault: Send + Sync {
    fn read(&self) -> Result<Vec<u8>, &'static str>;
    fn write(&self, key: &[u8]) -> Result<(), &'static str>;
    fn delete(&self) -> Result<(), &'static str>;
}

/// The system's store, where the key always was.
struct System;

impl Vault for System {
    fn read(&self) -> Result<Vec<u8>, &'static str> {
        vault::read(&Item::elevenlabs()).ok().flatten().ok_or(STORE)
    }

    fn write(&self, key: &[u8]) -> Result<(), &'static str> {
        vault::write(&Item::elevenlabs(), key).map_err(|_| STORE)
    }

    fn delete(&self) -> Result<(), &'static str> {
        vault::delete(&Item::elevenlabs()).map_err(|_| STORE)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Model {
    #[default]
    #[serde(rename = "eleven_flash_v2_5")]
    Flash,
    #[serde(rename = "eleven_multilingual_v2")]
    Multilingual,
    #[serde(rename = "eleven_v3")]
    V3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Mp3,
    Pcm,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playback {
    pub model: Model,
    pub format: Format,
}

pub struct Credentials {
    pub key: HeaderValue,
    pub voice_id: String,
    pub playback: Playback,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Preferences {
    enabled: bool,
    has_key: bool,
    voice_id: String,
    #[serde(default)]
    playback: Playback,
}

#[derive(Clone, Default, Serialize)]
pub struct Status {
    #[serde(flatten)]
    preferences: Preferences,
    problem: Option<String>,
}

#[derive(Default)]
struct Current {
    status: Status,
    active: Option<Arc<Credentials>>,
}

pub struct ElevenLabs {
    file: PathBuf,
    vault: Box<dyn Vault>,
    // A keychain prompt can take arbitrarily long. Never make playback wait on it.
    writes: Mutex<()>,
    current: Mutex<Current>,
    notify: Box<dyn Fn(&Status) + Send + Sync>,
}

pub fn start(app: &AppHandle) -> Arc<ElevenLabs> {
    let events = app.clone();
    let service = Arc::new(ElevenLabs {
        file: t3bot_core::place::support().join("elevenlabs.json"),
        vault: Box::new(System),
        writes: Mutex::new(()),
        current: Mutex::default(),
        notify: Box::new(move |status| _ = events.emit("elevenlabs", status)),
    });
    app.manage(service.clone());
    let load = service.clone();
    tauri::async_runtime::spawn_blocking(move || load.load());
    service
}

fn header(key: &[u8]) -> Result<HeaderValue, &'static str> {
    if key.is_empty() || key.len() > 1024 || !key.iter().all(u8::is_ascii_graphic) {
        return Err(KEY);
    }
    let mut value = HeaderValue::from_bytes(key).map_err(|_| KEY)?;
    value.set_sensitive(true);
    Ok(value)
}

impl Preferences {
    fn validate(&self) -> Result<(), &'static str> {
        if (self.enabled && self.voice_id.is_empty())
            || self.voice_id.len() > 128
            || self.voice_id.starts_with("sk_")
            || !self.voice_id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            return Err(VOICE);
        }
        if self.enabled && !self.has_key {
            return Err(KEY);
        }
        Ok(())
    }
}

impl ElevenLabs {
    pub fn active(&self) -> Option<Arc<Credentials>> {
        self.current.lock().unwrap().active.clone()
    }

    pub fn failed(&self, active: &Arc<Credentials>, message: &'static str) {
        let mut current = self.current.lock().unwrap();
        if current.active.as_ref().is_some_and(|it| Arc::ptr_eq(it, active)) {
            current.active = None;
            current.status.problem = Some(message.into());
            let status = current.status.clone();
            drop(current);
            (self.notify)(&status);
        }
    }

    fn publish(&self, preferences: Preferences, key: Option<HeaderValue>, problem: Option<String>) -> Status {
        let active =
            key.map(|key| Arc::new(Credentials { key, voice_id: preferences.voice_id.clone(), playback: preferences.playback }));
        let status = Status { preferences, problem };
        *self.current.lock().unwrap() = Current { status: status.clone(), active };
        (self.notify)(&status);
        status
    }

    fn load(&self) {
        let _guard = self.writes.lock().unwrap();
        let data = match fs::read(&self.file) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            data => data.unwrap_or_default(),
        };
        let Ok(saved) = serde_json::from_slice::<Preferences>(&data) else {
            self.publish(Preferences::default(), None, Some("Couldn't read ElevenLabs settings.".into()));
            return;
        };
        let key = saved.validate().and_then(|()| saved.enabled.then(|| header(&self.vault.read()?)).transpose());
        match key {
            Ok(key) => self.publish(saved, key, None),
            Err(error) => self.publish(saved, None, Some(error.into())),
        };
    }

    fn persist(&self, prefs: &Preferences) -> Result<(), &'static str> {
        crate::bot::write_whole(&self.file, &serde_json::to_vec(prefs).map_err(|_| SAVE)?).map_err(|_| SAVE)
    }

    fn set(
        &self, enabled: bool, api_key: Option<String>, voice_id: String, playback: Option<Playback>,
    ) -> Result<Status, &'static str> {
        let _guard = self.writes.lock().unwrap();
        let old = self.current.lock().unwrap().status.preferences.clone();
        let prefs = Preferences {
            enabled,
            has_key: api_key.is_some() || old.has_key,
            voice_id: voice_id.trim().into(),
            playback: playback.unwrap_or(old.playback),
        };
        prefs.validate()?;
        let key = match &api_key {
            Some(value) => Some(header(value.trim().as_bytes())?),
            // Turning the switch off must work even when the keychain is locked.
            None if enabled || prefs.has_key && prefs.voice_id != old.voice_id => Some(match self.active() {
                Some(active) => active.key.clone(),
                None => header(&self.vault.read()?)?,
            }),
            None => None,
        };
        // A paste into both fields must not put the key on disk or into the request URL.
        if key.as_ref().is_some_and(|key| key.as_bytes() == prefs.voice_id.as_bytes()) {
            return Err(VOICE);
        }
        if let Some(new) = key.as_ref().filter(|_| api_key.is_some()) {
            // A crash between stores must never enable a new key with the previous voice.
            let paused = Preferences { enabled: false, ..prefs.clone() };
            self.persist(&paused)?;
            if let Err(error) = self.vault.write(new.as_bytes()) {
                self.persist(&old)?;
                return Err(error);
            }
            if enabled && self.persist(&prefs).is_err() {
                self.publish(paused, None, Some(SAVE.into()));
                return Err(SAVE);
            }
        } else {
            self.persist(&prefs)?;
        }
        Ok(self.publish(prefs, key.filter(|_| enabled), None))
    }

    fn forget(&self) -> Result<Status, &'static str> {
        let _guard = self.writes.lock().unwrap();
        self.vault.delete()?;
        let status = self.publish(Preferences::default(), None, None);
        self.persist(&status.preferences)?;
        Ok(status)
    }
}

#[tauri::command]
pub fn elevenlabs_settings(app: AppHandle) -> Status {
    app.try_state::<Arc<ElevenLabs>>().map(|it| it.current.lock().unwrap().status.clone()).unwrap_or_default()
}

async fn change(
    window: WebviewWindow, update: impl FnOnce(&ElevenLabs) -> Result<Status, &'static str> + Send + 'static,
) -> Result<Status, String> {
    if window.label() != "main" {
        return Err("Open Settings to change ElevenLabs.".into());
    }
    let service = window.try_state::<Arc<ElevenLabs>>().ok_or("ElevenLabs is unavailable in demos.")?.inner().clone();
    Ok(tauri::async_runtime::spawn_blocking(move || update(&service)).await.map_err(|_| SAVE)??)
}

#[tauri::command]
pub async fn set_elevenlabs(
    window: WebviewWindow, enabled: bool, api_key: Option<String>, voice_id: String, playback: Option<Playback>,
) -> Result<Status, String> {
    change(window, move |it| it.set(enabled, api_key, voice_id, playback)).await
}

#[tauri::command]
pub async fn forget_elevenlabs(window: WebviewWindow) -> Result<Status, String> {
    change(window, ElevenLabs::forget).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        key: Mutex<Option<Vec<u8>>>,
        reads: Mutex<usize>,
    }

    impl Vault for Arc<Fake> {
        fn read(&self) -> Result<Vec<u8>, &'static str> {
            *self.reads.lock().unwrap() += 1;
            self.key.lock().unwrap().clone().ok_or(STORE)
        }

        fn write(&self, key: &[u8]) -> Result<(), &'static str> {
            *self.key.lock().unwrap() = Some(key.to_vec());
            Ok(())
        }

        fn delete(&self) -> Result<(), &'static str> {
            *self.key.lock().unwrap() = None;
            Ok(())
        }
    }

    impl ElevenLabs {
        fn fake(file: PathBuf, vault: Arc<Fake>) -> Self {
            Self { file, vault: Box::new(vault), writes: Mutex::new(()), current: Mutex::default(), notify: Box::new(|_| {}) }
        }

        pub fn testing(key: &str, voice_id: &str, playback: Playback) -> Arc<Self> {
            let dir = tempfile::tempdir().unwrap();
            let service = Self::fake(dir.path().join("prefs"), Arc::default());
            service.set(true, Some(key.into()), voice_id.into(), Some(playback)).unwrap();
            Arc::new(service)
        }
    }

    #[test]
    fn existing_keys_get_web_audio_and_model_changes_survive_restarts_and_toggles() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("prefs");
        fs::write(&file, br#"{"enabled":true,"voiceId":"voice_1","hasKey":true}"#).unwrap();
        let vault = Arc::new(Fake::default());
        vault.write(b"private-key").unwrap();
        let service = ElevenLabs::fake(file.clone(), vault.clone());
        service.load();
        let first = service.active().unwrap();
        assert_eq!(first.playback, Playback { model: Model::Flash, format: Format::Mp3 });
        let change = Playback { model: Model::Multilingual, format: Format::Pcm };
        let status = service.set(true, None, "voice_1".into(), Some(change)).unwrap();
        assert_eq!(*vault.reads.lock().unwrap(), 1);
        let json = serde_json::to_value(status).unwrap();
        assert_eq!(json["playback"], serde_json::json!({"model":"eleven_multilingual_v2","format":"pcm"}));
        assert!(!json.to_string().contains("private-key"));
        service.failed(&first, "old stream");
        assert_eq!(service.active().unwrap().playback, change);
        service.set(false, None, "voice_1".into(), None).unwrap();
        let restart = ElevenLabs::fake(file, vault.clone());
        restart.load();
        restart.set(true, None, "voice_1".into(), None).unwrap();
        let active = restart.active().unwrap();
        assert_eq!(active.playback, change);
        assert_eq!(active.key, "private-key");
        assert_eq!(active.voice_id, "voice_1");
    }

    #[test]
    fn only_the_vault_receives_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("prefs");
        let vault = Arc::new(Fake::default());
        let service = ElevenLabs::fake(file.clone(), vault.clone());
        let shown = service.set(true, Some("secret-test".into()), "voice_1".into(), None).unwrap();
        assert!(!serde_json::to_string(&shown).unwrap().contains("secret-test"));
        assert!(!fs::read_to_string(&file).unwrap().contains("secret-test"));
        let restart = ElevenLabs::fake(file.clone(), vault.clone());
        restart.load();
        let active = restart.active().unwrap();
        assert!(active.key.is_sensitive());
        assert_eq!(active.key, "secret-test");
        assert_eq!(active.voice_id, "voice_1");
        assert!(Arc::ptr_eq(&active, &restart.active().unwrap()));
        restart.set(false, None, "voice_1".into(), None).unwrap();
        assert!(restart.active().is_none());
        let disabled = ElevenLabs::fake(file, vault.clone());
        disabled.load();
        assert_eq!(*vault.reads.lock().unwrap(), 1);
        assert!(disabled.active().is_none());
        disabled.set(true, None, "new".into(), None).unwrap();
        assert!(disabled.active().is_some());
        assert!(!disabled.forget().unwrap().preferences.has_key);
        assert!(disabled.active().is_none());
        assert!(vault.key.lock().unwrap().is_none());
    }

    #[test]
    fn a_key_pasted_as_a_voice_id_is_never_saved() {
        let dir = tempfile::tempdir().unwrap();
        let service = ElevenLabs::fake(dir.path().join("prefs"), Arc::default());
        assert!(service.set(true, Some("secret".into()), "secret".into(), None).is_err());
        assert!(!service.file.exists());
        service.set(true, Some("secret".into()), "valid".into(), None).unwrap();
        assert!(service.set(true, None, "secret".into(), None).is_err());
        assert!(service.set(false, None, "sk_wrong_field".into(), None).is_err());
        assert!(service.set(false, None, "secret".into(), None).is_err());
        assert!(!fs::read_to_string(&service.file).unwrap().contains("secret"));
        assert_eq!(service.active().unwrap().voice_id, "valid");
    }

    #[test]
    fn a_failed_file_save_does_not_replace_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(Fake::default());
        let service = ElevenLabs::fake(dir.path().into(), vault.clone());
        assert!(service.set(true, Some("test".into()), "one".into(), None).is_err());
        assert!(vault.key.lock().unwrap().is_none());
        assert!(service.active().is_none());
    }

    #[test]
    fn rejected_edits_and_stale_failures_leave_the_current_voice_alone() {
        let dir = tempfile::tempdir().unwrap();
        let service = ElevenLabs::fake(dir.path().join("prefs"), Arc::default());
        assert!(service.set(true, None, "one".into(), None).is_err());
        service.set(true, Some("test".into()), "one".into(), None).unwrap();
        let old = service.active().unwrap();
        assert!(service.set(true, Some("bad\nvalue".into()), "two".into(), None).is_err());
        assert!(service.set(true, None, "../two".into(), None).is_err());
        assert!(Arc::ptr_eq(&old, &service.active().unwrap()));
        service.set(true, None, "two".into(), None).unwrap();
        service.failed(&old, "ignored");
        let new = service.active().unwrap();
        service.failed(&new, "try again");
        assert!(service.active().is_none());
        assert_eq!(service.current.lock().unwrap().status.problem.as_deref(), Some("try again"));
        assert!(service.set(true, None, "two".into(), None).unwrap().problem.is_none());
        assert!(service.active().is_some());
    }
}
