//! Durable per-bot Notebook stored as `notes.json` inside each bot's folder.

use std::{
    cmp::Reverse,
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Error, Result, handoff::write_whole};

pub const MAX_NOTES: usize = 200;
pub const MAX_NOTE_BYTES: usize = 4096;
pub const MAX_LABELS: usize = 10;
pub const MAX_LABEL_CHARS: usize = 80;

const NOTES_FILE: &str = "notes.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    pub updated_at: i64,
}

pub struct Notebook {
    path: PathBuf,
}

impl Notebook {
    pub fn in_folder(folder: &Path) -> Self {
        Self { path: folder.join(NOTES_FILE) }
    }

    pub fn list(&self) -> Result<Vec<Note>> {
        let mut notes = self.read()?;
        notes.sort_by_key(|note| Reverse(note.updated_at));
        Ok(notes)
    }

    pub fn save(&self, topic: Option<&str>, text: &str, labels: &[String], now: i64) -> Result<Note> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::new("Note text cannot be empty."));
        }
        if text.len() > MAX_NOTE_BYTES {
            return Err(Error::new(format!("Note text cannot exceed {MAX_NOTE_BYTES} bytes.")));
        }

        let topic = match topic.map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) if t.chars().count() > MAX_LABEL_CHARS => {
                return Err(Error::new(format!("Note topic cannot exceed {MAX_LABEL_CHARS} characters.")));
            }
            Some(t) => Some(t),
            None => None,
        };

        let cleaned_labels = clean_labels(labels)?;

        let mut notes = self.read()?;
        if let Some(t) = topic {
            let t_lower = t.to_lowercase();
            if let Some(existing) = notes.iter_mut().find(|n| n.topic.as_deref().is_some_and(|cur| cur.to_lowercase() == t_lower))
            {
                existing.topic = Some(t.to_owned());
                existing.text = text.to_owned();
                existing.labels = cleaned_labels;
                existing.updated_at = now;
                let updated = existing.clone();
                self.write(&notes)?;
                return Ok(updated);
            }
        }

        let note = Note {
            id: Uuid::new_v4().to_string(),
            topic: topic.map(str::to_owned),
            text: text.to_owned(),
            labels: cleaned_labels,
            updated_at: now,
        };
        notes.push(note.clone());
        if notes.len() > MAX_NOTES {
            notes.sort_by_key(|note| Reverse(note.updated_at));
            notes.truncate(MAX_NOTES);
        }
        self.write(&notes)?;
        Ok(note)
    }

    pub fn find(&self, query: Option<&str>, label: Option<&str>, limit: usize) -> Result<Vec<Note>> {
        let query = query.map(str::trim).filter(|q| !q.is_empty()).map(str::to_lowercase);
        let label = label.map(str::trim).filter(|l| !l.is_empty()).map(str::to_lowercase);
        let limit = limit.clamp(1, 50);

        let matches = self
            .list()?
            .into_iter()
            .filter(|note| {
                label.as_deref().is_none_or(|wanted| note.labels.iter().any(|l| l.to_lowercase() == wanted))
                    && query.as_deref().is_none_or(|q| {
                        note.topic.as_deref().is_some_and(|t| t.to_lowercase().contains(q))
                            || note.text.to_lowercase().contains(q)
                            || note.labels.iter().any(|l| l.to_lowercase().contains(q))
                    })
            })
            .take(limit)
            .collect();
        Ok(matches)
    }

    pub fn remove(&self, id_or_topic: &str) -> Result<bool> {
        let needle = id_or_topic.trim();
        if needle.is_empty() {
            return Ok(false);
        }
        let needle_lower = needle.to_lowercase();
        let mut notes = self.read()?;
        let before = notes.len();
        notes.retain(|note| note.id != needle && !note.topic.as_deref().is_some_and(|t| t.to_lowercase() == needle_lower));
        if notes.len() == before {
            return Ok(false);
        }
        self.write(&notes)?;
        Ok(true)
    }

    fn read(&self) -> Result<Vec<Note>> {
        match fs::read(&self.path) {
            Ok(data) => serde_json::from_slice(&data).map_err(|error| Error::new(format!("Couldn't read {NOTES_FILE}: {error}"))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(vec![]),
            Err(error) => Err(Error::new(format!("Couldn't read {NOTES_FILE}: {error}"))),
        }
    }

    /// Takes the place of all of them.
    pub fn write(&self, notes: &[Note]) -> Result<()> {
        let data = serde_json::to_vec_pretty(notes).map_err(|error| Error::new(error.to_string()))?;
        write_whole(&self.path, &data).map_err(|error| Error::new(format!("Couldn't save {NOTES_FILE}: {error}")))
    }
}

fn clean_labels(labels: &[String]) -> Result<Vec<String>> {
    let mut seen = HashSet::new();
    let mut cleaned = Vec::new();
    for raw in labels {
        let label = raw.trim();
        if label.is_empty() {
            continue;
        }
        if label.chars().count() > MAX_LABEL_CHARS {
            return Err(Error::new(format!("Each label cannot exceed {MAX_LABEL_CHARS} characters.")));
        }
        if seen.insert(label.to_lowercase()) {
            cleaned.push(label.to_owned());
        }
    }
    if cleaned.len() > MAX_LABELS {
        return Err(Error::new(format!("A note cannot have more than {MAX_LABELS} labels.")));
    }
    Ok(cleaned)
}
