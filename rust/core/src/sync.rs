//! Keeps the user's bots the same on all their computers.
//!
//! Each computer writes down every bot it knows of, and when each part of it last changed, in a project of its
//! own T3 Code that stays archived. The others read that over T3 Code's links between machines and keep the
//! newest of each part, so a computer that was off catches up when it's back. A deleted bot stays written down
//! as deleted, so it can't come back from a computer that missed it. Deleting wins over any change.
//!
//! What a bot is goes everywhere: its name, job, voice, color and icon. How it thinks stays on each computer:
//! there it has a thread, a folder and a model of its own, as the providers differ from computer to computer.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::{
    Result,
    connection::T3Connection,
    roster::{FIRST_ID, ORIGINAL_NAME, Profile, Roster, plain},
};

/// When something changed, and on which computer. The later one wins, and for the same time the computer's
/// name decides, so every computer picks the same one.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Stamp {
    /// Milliseconds since 1970, but never earlier than anything the computer has seen.
    pub at: i64,
    pub by: String,
}

/// One part of a bot, and when it last changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part<T> {
    pub value: T,
    pub stamp: Stamp,
}

impl<T: Clone> Part<T> {
    fn new(value: T, stamp: &Stamp) -> Self {
        Self { value, stamp: stamp.clone() }
    }

    fn take_newer(&mut self, other: &Self) -> bool {
        let is_newer = other.stamp > self.stamp;
        if is_newer {
            *self = other.clone();
        }
        is_newer
    }
}

/// A bot as every computer knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub name: Part<String>,
    pub job: Part<String>,
    pub voice: Part<String>,
    pub color: Part<usize>,
    /// The picture it wears, by a name that changes along with it, or none for its own face.
    pub icon: Part<Option<String>>,
    pub made: Stamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted: Option<Stamp>,
}

impl Card {
    fn is_alive(&self) -> bool {
        self.deleted.is_none()
    }

    /// Whether the roster has this bot as the card says, apart from its icon.
    fn fits(&self, bot: &Profile) -> bool {
        bot.name == self.name.value && bot.job == self.job.value && bot.voice == self.voice.value && bot.color == self.color.value
    }
}

/// The picture a bot wears on this computer: its file, and the name of the picture that file stands for. That's
/// only the same thing on the computer where the picture was chosen. The others get a smaller copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worn {
    pub file: u64,
    pub name: String,
}

/// What this computer knows of all the bots, saved along with its settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    /// This computer, as it signs its changes.
    pub machine: String,
    /// The latest time it has used or seen, so its next change comes after everything it knows.
    pub clock: i64,
    pub cards: Vec<Card>,
    /// By bot. Only this computer's.
    #[serde(default)]
    pub worn: HashMap<String, Worn>,
}

/// What a computer tells the others.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub version: u32,
    pub machine: String,
    pub cards: Vec<Card>,
    /// The pictures it can hand on, by name, as PNG.
    #[serde(skip)]
    pub pictures: BTreeMap<String, Vec<u8>>,
}

pub const VERSION: u32 = 1;

/// What the app has to do to its bots so they match the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A bot that came from another computer, without a thread yet.
    Add(Profile),
    /// New name, job, voice or color for one that's here already.
    Change(Profile),
    /// The picture with this name, or the bot's own face.
    Wear {
        bot: String,
        picture: Option<String>,
    },
    Delete(String),
}

impl Ledger {
    pub fn new() -> Self {
        Self { machine: Uuid::new_v4().to_string(), clock: 0, cards: vec![], worn: HashMap::new() }
    }

    pub fn card(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|card| card.id == id)
    }

    /// Writes down what changed on this computer since the last time. `pictures` has the file each bot wears,
    /// by its mark. Returns whether anything did.
    pub fn observe(&mut self, roster: &Roster, pictures: &HashMap<String, u64>, now: i64) -> bool {
        // The bots from before there was a ledger lose against any change, on any computer.
        let is_first = self.cards.is_empty() && self.clock == 0;
        let mut stamp = None;
        let mut next = |ledger: &mut Self| -> Stamp {
            stamp
                .get_or_insert_with(|| {
                    let at = if is_first { 0 } else { now.max(ledger.clock + 1) };
                    ledger.clock = ledger.clock.max(at);
                    Stamp { at, by: ledger.machine.clone() }
                })
                .clone()
        };
        let mut is_changed = false;
        for bot in roster.bots() {
            let file = pictures.get(&bot.id).copied();
            let index = self.cards.iter().position(|card| card.id == bot.id);
            let Some(index) = index else {
                // A new computer's first bot, as the app made it, loses even against a first bot from before
                // syncing, which the user may have named and talked to for a long time.
                let is_untouched = bot.id == FIRST_ID && bot.name == ORIGINAL_NAME && bot.job.is_empty() && file.is_none();
                let stamp = if is_first && is_untouched { Stamp { at: -1, by: self.machine.clone() } } else { next(self) };
                let picture = file.map(|file| self.wear(&bot.id, file, name_of(file)));
                self.cards.push(Card {
                    id: bot.id.clone(),
                    name: Part::new(bot.name.clone(), &stamp),
                    job: Part::new(bot.job.clone(), &stamp),
                    voice: Part::new(bot.voice.clone(), &stamp),
                    color: Part::new(bot.color, &stamp),
                    icon: Part::new(picture, &stamp),
                    made: stamp,
                    deleted: None,
                });
                is_changed = true;
                continue;
            };
            if !self.cards[index].is_alive() {
                continue;
            }
            let is_new_picture = self.worn.get(&bot.id).map(|worn| worn.file) != file;
            if self.cards[index].fits(bot) && !is_new_picture {
                continue;
            }
            let stamp = next(self);
            let picture = if is_new_picture {
                match file {
                    Some(file) => Some(self.wear(&bot.id, file, name_of(file))),
                    None => {
                        self.worn.remove(&bot.id);
                        None
                    }
                }
            } else {
                self.cards[index].icon.value.clone()
            };
            let card = &mut self.cards[index];
            let change = |part: &mut Part<_>, value| {
                if part.value != value {
                    *part = Part::new(value, &stamp);
                }
            };
            change(&mut card.name, bot.name.clone());
            change(&mut card.job, bot.job.clone());
            change(&mut card.voice, bot.voice.clone());
            if card.color.value != bot.color {
                card.color = Part::new(bot.color, &stamp);
            }
            if card.icon.value != picture {
                card.icon = Part::new(picture, &stamp);
            }
            is_changed = true;
        }
        let here: HashSet<_> = roster.bots().iter().map(|bot| bot.id.as_str()).collect();
        let gone: Vec<_> =
            (0..self.cards.len()).filter(|i| self.cards[*i].is_alive() && !here.contains(self.cards[*i].id.as_str())).collect();
        if !gone.is_empty() {
            let stamp = next(self);
            for index in gone {
                self.cards[index].deleted = Some(stamp.clone());
                let id = self.cards[index].id.clone();
                self.worn.remove(&id);
            }
            is_changed = true;
        }
        is_changed
    }

    /// Remembers that this bot wears the picture with this name, in the file with this mark.
    pub fn wear(&mut self, bot: &str, file: u64, name: String) -> String {
        self.worn.insert(bot.into(), Worn { file, name: name.clone() });
        name
    }

    /// Takes in what another computer wrote. Returns whether anything changed here.
    pub fn merge(&mut self, page: &Page) -> bool {
        if page.version > VERSION {
            return false;
        }
        let mut is_changed = false;
        for theirs in &page.cards {
            self.clock = self.clock.max(latest(theirs));
            let Some(ours) = self.cards.iter_mut().find(|card| card.id == theirs.id) else {
                self.cards.push(theirs.clone());
                is_changed = true;
                continue;
            };
            is_changed |= ours.name.take_newer(&theirs.name);
            is_changed |= ours.job.take_newer(&theirs.job);
            is_changed |= ours.voice.take_newer(&theirs.voice);
            is_changed |= ours.color.take_newer(&theirs.color);
            is_changed |= ours.icon.take_newer(&theirs.icon);
            if theirs.made < ours.made {
                ours.made = theirs.made.clone();
                is_changed = true;
            }
            if theirs.deleted.is_some() && theirs.deleted > ours.deleted {
                ours.deleted = theirs.deleted.clone();
                is_changed = true;
            }
        }
        if is_changed {
            self.part_namesakes();
        }
        is_changed
    }

    /// Two computers may each have made a bot with the same name. Then the younger one gets a number, the same
    /// on every computer, as the app finds bots by their name.
    fn part_namesakes(&mut self) {
        let mut order: Vec<usize> = (0..self.cards.len()).filter(|i| self.cards[*i].is_alive()).collect();
        order.sort_by(|a, b| {
            let (a, b) = (&self.cards[*a], &self.cards[*b]);
            (&a.made, &a.id).cmp(&(&b.made, &b.id))
        });
        let mut taken = HashSet::new();
        for index in order {
            let card = &self.cards[index];
            if taken.insert(plain(&card.name.value)) {
                continue;
            }
            let base = card.name.value.clone();
            let name = (2..).map(|number| format!("{base} {number}")).find(|name| !taken.contains(&plain(name))).unwrap();
            taken.insert(plain(&name));
            let card = &mut self.cards[index];
            // Later than the clash, so it wins over both names, and the same on every computer.
            let stamp = Stamp { at: card.name.stamp.at + 1, by: card.name.stamp.by.clone() };
            card.name = Part { value: name, stamp };
        }
    }

    /// What has to happen to the roster so it has the bots in the ledger.
    pub fn plan(&self, roster: &Roster) -> Vec<Step> {
        let mut steps = vec![];
        for card in &self.cards {
            let here = roster.get(&card.id);
            match (here, card.is_alive()) {
                (Some(_), false) => steps.push(Step::Delete(card.id.clone())),
                (None, false) => {}
                (None, true) => {
                    let mut bot = Profile::new(&card.name.value, &card.voice.value);
                    (bot.id, bot.job, bot.color) = (card.id.clone(), card.job.value.clone(), card.color.value);
                    steps.push(Step::Add(bot));
                }
                (Some(bot), true) if !card.fits(bot) => {
                    let mut bot = bot.clone();
                    (bot.name, bot.job, bot.voice) = (card.name.value.clone(), card.job.value.clone(), card.voice.value.clone());
                    bot.color = card.color.value;
                    steps.push(Step::Change(bot));
                }
                (Some(_), true) => {}
            }
            let worn = self.worn.get(&card.id).map(|worn| &worn.name);
            if card.is_alive() && worn != card.icon.value.as_ref() {
                steps.push(Step::Wear { bot: card.id.clone(), picture: card.icon.value.clone() });
            }
        }
        steps
    }

    /// What this computer tells the others. The app adds the pictures.
    pub fn page(&self) -> Page {
        Page { version: VERSION, machine: self.machine.clone(), cards: self.cards.clone(), pictures: BTreeMap::new() }
    }

    /// The pictures this computer has the file of, by bot.
    pub fn own_pictures(&self) -> Vec<(&str, &str)> {
        let alive = self.cards.iter().filter(|card| card.is_alive());
        let worn = alive.filter_map(|card| Some((card.id.as_str(), self.worn.get(&card.id)?, card.icon.value.as_ref()?)));
        worn.filter(|(_, worn, name)| worn.name == **name).map(|(bot, worn, _)| (bot, worn.name.as_str())).collect()
    }
}

impl Default for Ledger {
    fn default() -> Self {
        Self::new()
    }
}

/// A picture's name, from the mark of the file it was chosen as.
pub fn name_of(file: u64) -> String {
    format!("{file:08x}")
}

fn latest(card: &Card) -> i64 {
    let parts = [&card.name.stamp, &card.job.stamp, &card.voice.stamp, &card.color.stamp, &card.icon.stamp, &card.made];
    parts.into_iter().chain(&card.deleted).map(|stamp| stamp.at).max().unwrap_or_default()
}

// MARK: Through T3 Code

const TITLE: &str = "T3Bot sync";
const PAGE: &str = "t3bot-sync";
const PICTURE: &str = "t3bot-picture-";
/// Saved scripts are the one thing a project keeps that another machine can read. Should anybody run one, it
/// only ends, and what follows can't be taken for a command.
const QUIET: &str = "exit 0 # ";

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
    workspace_root: Option<String>,
    #[serde(default)]
    scripts: Vec<Script>,
}

#[derive(Deserialize)]
struct Script {
    id: String,
    command: String,
}

#[derive(Deserialize)]
struct Made {
    id: String,
}

#[derive(Deserialize)]
struct Links {
    links: Vec<Link>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    environment_id: String,
    status: String,
}

/// Where this computer's page is kept, in its own T3 Code.
#[derive(Debug, Clone)]
pub struct Post {
    connection: T3Connection,
    /// The project's folder, one of the app's own.
    folder: PathBuf,
}

impl Post {
    pub fn new(connection: T3Connection, folder: &Path) -> Self {
        Self { connection, folder: folder.into() }
    }

    /// Puts this computer's page where the others can read it.
    pub async fn publish(&self, page: &Page) -> Result<()> {
        let script = |id: String, data: &[u8]| {
            json!({"id": id, "name": TITLE, "command": format!("{QUIET}{}", STANDARD.encode(data)), "icon": "configure",
                "runOnWorktreeCreate": false})
        };
        let mut scripts = vec![script(PAGE.into(), &serde_json::to_vec(page).unwrap_or_default())];
        scripts.extend(page.pictures.iter().map(|(name, png)| script(format!("{PICTURE}{name}"), png)));
        let folder = self.folder.to_string_lossy();
        // An accent in a path can be written in two ways.
        let is_ours = |project: &Project| project.workspace_root.as_ref().is_some_and(|root| root.nfc().eq(folder.nfc()));
        let found = self.projects(None).await?.into_iter().find(is_ours);
        let project = match found {
            Some(project) => project.id,
            None => {
                let new = json!({"title": TITLE, "workspaceRoot": folder, "createWorkspaceRootIfMissing": true});
                self.connection.call::<Made>("t3_project_create", new).await?.id
            }
        };
        // Archived, it stays out of the user's way.
        let update = json!({"projectId": project, "title": TITLE, "archived": true, "scripts": scripts});
        self.connection.call::<IgnoredAny>("t3_project_update", update).await.map(drop)
    }

    /// The pages of the user's other computers that answer now.
    pub async fn gather(&self) -> Result<Vec<Page>> {
        let links: Links = self.connection.call("t3_environment_links", json!({})).await?;
        let mut pages = vec![];
        for link in links.links.iter().filter(|link| link.status == "reachable") {
            // One that can't be read now is read next time.
            let Ok(projects) = self.projects(Some(&link.environment_id)).await else { continue };
            pages.extend(projects.iter().filter_map(read));
        }
        Ok(pages)
    }

    async fn projects(&self, machine: Option<&str>) -> Result<Vec<Project>> {
        let (mut all, mut cursor) = (vec![], Some(0));
        while let Some(from) = cursor {
            let mut arguments = json!({"limit": 100, "cursor": from});
            if let Some(machine) = machine {
                arguments["environmentId"] = Value::from(machine);
            }
            let page: Projects = self.connection.call("t3_project_list", arguments).await?;
            all.extend(page.projects);
            cursor = page.next_cursor;
        }
        Ok(all)
    }
}

/// The page in a project, if it has one.
fn read(project: &Project) -> Option<Page> {
    let decode = |script: &Script| STANDARD.decode(script.command.strip_prefix(QUIET)?).ok();
    let page = project.scripts.iter().find(|script| script.id == PAGE)?;
    let mut page: Page = serde_json::from_slice(&decode(page)?).ok()?;
    for script in &project.scripts {
        if let Some((name, png)) = script.id.strip_prefix(PICTURE).zip(decode(script)) {
            page.pictures.insert(name.into(), png);
        }
    }
    Some(page)
}
