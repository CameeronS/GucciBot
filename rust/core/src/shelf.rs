use std::{collections::HashMap, path::Path};

use jiff::Timestamp;
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use crate::{
    Result,
    connection::{self, T3Connection},
    orders::ThreadRef,
    place,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Projects {
    projects: Vec<Project>,
    next_cursor: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Project {
    id: String,
    workspace_root: String,
    title: Option<String>,
    favicon_path: Option<String>,
}

/// Resolve a project on this computer without opening a thread. Check all pages before choosing a folder.
pub async fn project_folder(connection: &T3Connection, name: &str) -> Result<String> {
    let mut folder = None;
    let mut cursor = Some(0);
    while let Some(from) = cursor {
        let page: Projects = connection.call("t3_project_list", json!({"limit": 100, "cursor": from})).await?;
        for project in page.projects {
            let path = Path::new(&project.workspace_root);
            let title = project.title.as_deref().or_else(|| path.file_name()?.to_str());
            if place::is_own(&project.workspace_root) || !title.is_some_and(|t| t.eq_ignore_ascii_case(name)) {
                continue;
            }
            if folder.as_ref().is_some_and(|other| other != &project.workspace_root) {
                return Err(crate::Error::new(format!(
                    "More than one local project is named @{name}. Give them distinct titles in T3 Code."
                )));
            }
            folder = Some(project.workspace_root);
        }
        cursor = page.next_cursor.filter(|next| *next > from);
    }
    folder.ok_or_else(|| {
        crate::Error::new(format!("I couldn’t find @{name} on this computer. Use the project title from T3 Code."))
    })
}

#[derive(Deserialize)]
struct Made {
    id: String,
}

#[derive(Deserialize)]
struct Found {
    thread: FoundThread,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FoundThread {
    title: Option<String>,
    project_id: Option<String>,
    archived: Option<bool>,
    snoozed: Option<bool>,
    group: Option<FoundGroup>,
}

#[derive(Deserialize)]
struct FoundGroup {
    id: String,
}

#[derive(Deserialize)]
struct Threads {
    threads: Vec<StartedThread>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Icon {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// A thread and who started it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartedThread {
    pub thread_id: String,
    pub project_id: String,
    pub created_by: Option<String>,
    pub created_at: String,
    pub group: Option<Group>,
}

/// What T3 Code shows next to a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub folder: String,
    pub name: Option<String>,
    pub icon: Option<String>,
    pub is_grouped: bool,
}

/// Puts the bots' chats where the user finds them in T3 Code: together in one group, each under the
/// bot's own name and face. T3 Code shows a project's icon next to a thread, so every bot has a project.
#[derive(Debug, Clone)]
pub struct Shelf {
    connection: T3Connection,
    /// The group's id, made once for this computer.
    group: String,
    name: String,
}

impl Shelf {
    /// The group is called Bots unless it's a test that needs its own.
    pub fn new(connection: T3Connection, group: &str, name: &str) -> Self {
        Self { connection, group: group.into(), name: name.into() }
    }

    /// Gives the bot's project its name and face. `icon` is a file name in `folder`.
    pub async fn label(&self, folder: &Path, name: &str, icon: &str) -> Result<()> {
        let project = match self.find(folder).await? {
            Some(project) => project,
            None => {
                let new = json!({"title": name, "workspaceRoot": folder.to_string_lossy()});
                self.connection.call::<Made>("t3_project_create", new).await?.id
            }
        };
        let face = folder.join(icon);
        self.tell("t3_project_update", json!({"projectId": project, "title": name, "faviconPath": face.to_string_lossy()})).await
    }

    /// Takes a deleted bot's project out of the list. Its conversation stays in the archive.
    pub async fn put_away(&self, folder: &Path) -> Result<()> {
        let Some(project) = self.find(folder).await? else { return Ok(()) };
        self.tell("t3_project_update", json!({"projectId": project, "archived": true})).await
    }

    /// What T3 Code shows next to a chat: its project's folder, name and icon, and whether it's in the group.
    pub async fn look(&self, thread: &str) -> Result<Option<Shown>> {
        let found = self.read(&here(thread)).await?;
        let project = self.first(|project| Some(&project.id) == found.project_id.as_ref()).await?;
        Ok(project.map(|project| Shown {
            folder: project.workspace_root,
            name: project.title,
            icon: project.favicon_path,
            is_grouped: found.group.is_some_and(|group| group.id == self.group),
        }))
    }

    pub async fn rename(&self, thread: &str, name: &str) -> Result<()> {
        self.retitle(&here(thread), |_| name.into()).await
    }

    /// Changes a thread's title, on any machine. It starts from the title the thread has right now, so a rename the
    /// app hasn't heard of yet isn't undone.
    pub async fn retitle(&self, thread: &ThreadRef, change: impl FnOnce(&str) -> String) -> Result<()> {
        let title = self.read(thread).await?.title.unwrap_or_default();
        let new = change(&title);
        if new == title {
            return Ok(());
        }
        let rename = json!({"action": "rename", "threadId": thread.id, "title": new});
        self.tell("t3_thread_update", connection::place(thread.environment.as_deref(), rename)).await
    }

    /// Puts a chat in the Bots group, in plain sight. Only do this once, so the user can move it later.
    pub async fn place(&self, thread: &str) -> Result<()> {
        let found = self.read(&here(thread)).await?;
        if found.archived == Some(true) {
            self.connection.organize(thread, "unarchive").await?;
        }
        if found.snoozed == Some(true) {
            self.connection.organize(thread, "unsnooze").await?;
        }
        if let Some(group) = found.group {
            if group.id == self.group {
                return Ok(());
            }
            self.ungroup(thread).await?;
        }
        let icon = Icon { kind: "lucide".into(), name: Some("bot".into()), color: Some("violet".into()), ..Icon::default() };
        self.join(&Group { id: self.group.clone(), name: self.name.clone(), icon: Some(icon) }, thread).await
    }

    /// T3 Code puts a thread in the group of the chat that started it, or makes a group named after that chat.
    /// For work a bot started, that's the wrong place: it belongs with the other threads of its project.
    pub async fn file_work(&self, started_after: Timestamp, bots: &[&str]) -> Result<()> {
        let recent = self.threads(json!({"allProjects": true, "limit": 30})).await?;
        for thread in strays(&recent, &self.group, bots, started_after) {
            let project = self.first(|project| project.id == thread.project_id).await?;
            if project.is_none_or(|project| place::is_own(&project.workspace_root)) {
                continue;
            }
            let others = self.threads(json!({"projectId": thread.project_id, "limit": 100})).await?;
            self.ungroup(&thread.thread_id).await?;
            if let Some(home) = home(&others, &self.group, bots) {
                self.join(home, &thread.thread_id).await?;
            }
        }
        Ok(())
    }

    async fn find(&self, folder: &Path) -> Result<Option<String>> {
        let folder = folder.to_string_lossy();
        // An accent in a path can be written in two ways.
        let project = self.first(|project| project.workspace_root.nfc().eq(folder.nfc())).await?;
        Ok(project.map(|project| project.id))
    }

    async fn first(&self, fits: impl Fn(&Project) -> bool) -> Result<Option<Project>> {
        let mut cursor = Some(0);
        while let Some(from) = cursor {
            let page: Projects = self.connection.call("t3_project_list", json!({"limit": 100, "cursor": from})).await?;
            if let Some(found) = page.projects.into_iter().find(&fits) {
                return Ok(Some(found));
            }
            cursor = page.next_cursor;
        }
        Ok(None)
    }

    async fn read(&self, thread: &ThreadRef) -> Result<FoundThread> {
        let which = connection::place(thread.environment.as_deref(), json!({"threadId": thread.id, "limit": 1}));
        Ok(self.connection.call::<Found>("t3_thread_read", which).await?.thread)
    }

    async fn threads(&self, which: Value) -> Result<Vec<StartedThread>> {
        Ok(self.connection.call::<Threads>("t3_thread_list", which).await?.threads)
    }

    async fn join(&self, group: &Group, thread: &str) -> Result<()> {
        self.tell("t3_thread_group", json!({"action": "group", "threadId": thread, "group": group})).await
    }

    async fn ungroup(&self, thread: &str) -> Result<()> {
        self.tell("t3_thread_group", json!({"action": "ungroup", "threadId": thread})).await
    }

    /// Calls a tool whose answer doesn't matter, as long as it worked.
    async fn tell(&self, tool: &str, arguments: Value) -> Result<()> {
        self.connection.call::<IgnoredAny>(tool, arguments).await.map(drop)
    }
}

fn here(thread: &str) -> ThreadRef {
    ThreadRef { id: thread.into(), environment: None }
}

/// New threads made by an agent that are in the bots' group, or in one named after a bot.
pub fn strays<'a>(threads: &'a [StartedThread], group: &str, bots: &[&str], after: Timestamp) -> Vec<&'a StartedThread> {
    let is_stray = |thread: &&StartedThread| {
        thread.created_by.as_deref() == Some("agent")
            && thread.group.as_ref().is_some_and(|its| its.id == group || bots.contains(&its.name.as_str()))
            && thread.created_at.parse::<Timestamp>().is_ok_and(|made| made > after)
    };
    threads.iter().filter(is_stray).collect()
}

/// The group most of the project's threads are in, if any.
pub fn home<'a>(threads: &'a [StartedThread], group: &str, bots: &[&str]) -> Option<&'a Group> {
    let groups = || {
        let all = threads.iter().filter_map(|thread| thread.group.as_ref());
        all.filter(|its| its.id != group && !bots.contains(&its.name.as_str()))
    };
    let mut sizes = HashMap::new();
    for its in groups() {
        *sizes.entry(&its.id).or_insert(0) += 1;
    }
    // Threads come newest first and the last one wins a tie, so that's the group used longest ago.
    groups().max_by_key(|its| sizes[&its.id])
}
