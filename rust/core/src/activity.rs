use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub run: String,
    pub id: String,
    pub tool: Tool,
    pub status: Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tool {
    Command,
    Read,
    Edit,
    Search,
    Web,
    Tool,
}

impl Tool {
    pub fn label(self) -> &'static str {
        match self {
            Self::Command => "Running a command",
            Self::Read => "Reading a file",
            Self::Edit => "Editing files",
            Self::Search => "Searching",
            Self::Web => "Checking the web",
            Self::Tool => "Using a tool",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Running,
    Succeeded,
    Failed,
    Stopped,
    Unknown,
}

pub(crate) fn merge(steps: &mut Vec<Step>, incoming: impl IntoIterator<Item = Step>) -> bool {
    let mut changed = false;
    for step in incoming {
        if let Some(old) = steps.iter_mut().find(|old| old.run == step.run && old.id == step.id) {
            if old.status != step.status && matches!(old.status, Status::Running | Status::Unknown) {
                old.status = step.status;
                changed = true;
            }
        } else {
            steps.push(step);
            changed = true;
        }
    }
    changed
}

pub(crate) fn finish(steps: &mut [Step], stopped: bool) -> bool {
    let mut changed = false;
    for step in steps.iter_mut().filter(|s| s.status == Status::Running) {
        step.status = if stopped { Status::Stopped } else { Status::Unknown };
        changed = true;
    }
    changed
}
