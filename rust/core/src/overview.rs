use std::{collections::HashMap, time::Duration};

use jiff::Timestamp;
use serde::Deserialize;

use crate::{connection::T3Connection, orders::ThreadRef};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub text: String,
    /// The same facts without the passing of time, to tell whether anything changed.
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    /// Nothing for this computer.
    pub id: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub thread_id: String,
    pub project_id: String,
    pub title: String,
    pub status: String,
    pub waiting_for_input: Option<bool>,
    pub pending_background_tasks: Option<Vec<serde::de::IgnoredAny>>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub title: String,
    pub workspace_root: Option<String>,
}

/// What one machine was doing when it was last checked.
#[derive(Debug, Clone)]
pub struct State {
    pub threads: Vec<Thread>,
    pub projects: Vec<Project>,
    pub checked: Timestamp,
}

/// A thread the user could talk to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub thread: ThreadRef,
    pub name: String,
    pub machine: String,
}

/// What is going on across all the user's machines, gathered while they are still talking so the
/// brain can answer without looking anything up. Copies share what they know.
#[derive(Debug, Clone)]
pub struct Overview {}

impl Overview {
    pub fn new(_connection: T3Connection) -> Self {
        todo!()
    }

    /// Starts checking every machine at once. Machines still being checked are left to finish.
    pub fn refresh(&self) {
        todo!()
    }

    /// The latest overview. Gives machines it knows nothing recent about a moment, then goes with what
    /// it has, so one slow machine doesn't hold up every answer.
    pub async fn report(&self, _patience: Duration) -> Option<Report> {
        todo!()
    }

    pub fn contacts(&self) -> Vec<Contact> {
        todo!()
    }
}

/// Puts what is known into words. `states` goes by machine name.
pub fn write(_machines: &[Machine], _states: &HashMap<String, State>, _now: Timestamp) -> Report {
    todo!()
}
