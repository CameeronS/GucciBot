//! Keeps the user's bots the same on all their computers.
//!
//! Each computer writes down every bot it knows of, and when each part of it last changed, in a project of its
//! own T3 Code that stays archived. The others read that over T3 Code's links between machines and keep the
//! newest of each part, so a computer that was off catches up when it's back. A deleted bot stays written down
//! as deleted, so it can't come back from a computer that missed it. Deleting wins over any change.
//!
//! What a bot is goes everywhere: its name, tag, job, rules, voice, speed, shape, color, icon and group, and so do the groups and
//! teams themselves. Its conversation is in one place: a thread on the computer that made it, its home. That one
//! writes the thread on its page, and the others talk to the bot there, over the same links. Two conversations
//! with one bot would each miss half of what was said.
//! Every computer has a first bot, and they are one bot. Its home is the computer whose own first bot has the
//! oldest thread: the one the user has talked to longest.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::{
    Result,
    connection::T3Connection,
    orders::ThreadRef,
    remote::RemoteClient,
    roster::{FIRST_ID, Group, ORIGINAL_NAME, Profile, Roster, Tag, plain},
    rounds::Round,
    rules::Rule,
    speed::Speed,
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
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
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
    #[serde(default)]
    pub tag: Part<Tag>,
    pub job: Part<String>,
    pub voice: Part<String>,
    /// Missing from computers that had no speeds yet.
    #[serde(default)]
    pub speed: Part<Option<Speed>>,
    pub color: Part<usize>,
    #[serde(default)]
    pub shape: Part<Option<usize>>,
    /// The picture it wears, by a name that changes along with it, or none for its own face.
    pub icon: Part<Option<String>>,
    /// The id of its group. Missing from computers that had no groups yet.
    #[serde(default)]
    pub group: Part<Option<String>>,
    /// All of them together. Missing from computers that had no rules yet.
    #[serde(default)]
    pub rules: Part<Vec<Rule>>,
    /// Reasoning effort override. Missing from older computers.
    #[serde(default)]
    pub reasoning: Part<Option<String>>,
    /// Scheduled rounds for this bot. Missing from older computers.
    #[serde(default)]
    pub rounds: Part<Vec<Round>>,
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
        bot.name == self.name.value
            && bot.tag == self.tag.value
            && bot.job == self.job.value
            && bot.voice == self.voice.value
            && bot.speed == self.speed.value
            && bot.color == self.color.value
            && bot.shape == self.shape.value
            && bot.group == self.group.value
            && bot.rules == self.rules.value
            && bot.reasoning == self.reasoning.value
            && bot.rounds == self.rounds.value
    }
}

/// A group or team as every computer knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupCard {
    pub id: String,
    pub name: Part<String>,
    pub is_team: Part<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted: Option<Stamp>,
}

/// The picture a bot wears on this computer: its file, and the name of the picture that file stands for. That's
/// only the same thing on the computer where the picture was chosen. The others get a smaller copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worn {
    pub file: u64,
    pub name: String,
}

/// Whether `a` names the computer that made a bot rather than `b`. That's the earlier one, but a first bot as a
/// new computer makes it, stamped before any other, loses to a real one.
fn is_older(a: &Stamp, b: &Stamp) -> bool {
    (a.at < 0, a.at, &a.by) < (b.at < 0, b.at, &b.by)
}

/// A bot's thread on its home computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub thread: String,
    /// What the thread was last told about how to behave, so the others don't tell it again. See `brain::lesson`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taught: Option<String>,
    /// What the thread was last told about its rules. See `brain::ToldRules`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told_rules: Option<String>,
}

/// Another of the user's computers, as T3 Code here reaches it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    pub environment: String,
    /// What T3 Code calls it, for telling the user.
    #[serde(default)]
    pub label: String,
}

/// What this computer knows of all the bots, saved along with its settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    /// This computer, as it signs its changes.
    pub machine: String,
    /// The latest time it has used or seen, so its next change comes after everything it knows.
    pub clock: i64,
    pub cards: Vec<Card>,
    #[serde(default)]
    pub groups: Vec<GroupCard>,
    /// By bot. Only this computer's.
    #[serde(default)]
    pub worn: HashMap<String, Worn>,
    /// How this computer's own first bot was first written down. At -1 it was untouched, so it never claims to
    /// be the first bot's home.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<Stamp>,
    /// When the thread of this computer's own first bot was started, as T3 Code here says: its claim to be that
    /// bot's home. The oldest claim wins. It's kept when the bot starts a new conversation, so the home stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    /// The other computers' claims, by computer.
    #[serde(default)]
    pub claims: HashMap<String, String>,
    /// The other computers, by the name they sign with. Each T3 Code has its own ids for them, so it's this
    /// computer's own.
    #[serde(default)]
    pub machines: HashMap<String, Machine>,
    /// The threads each other computer last said it has for the bots it is home to, by computer and then bot.
    /// A computer that's here has a GucciBot that tells of them, even when it has none.
    #[serde(default)]
    pub homes: HashMap<String, HashMap<String, Conversation>>,
}

/// What a computer tells the others.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub version: u32,
    pub machine: String,
    pub cards: Vec<Card>,
    #[serde(default)]
    pub groups: Vec<GroupCard>,
    /// The threads of the bots whose home this computer is, by bot. None from a GucciBot from before there were
    /// homes, which has a conversation of its own with every bot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversations: Option<BTreeMap<String, Conversation>>,
    /// See `Ledger::since`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    /// The pictures it can hand on, by name, as PNG.
    #[serde(skip)]
    pub pictures: BTreeMap<String, Vec<u8>>,
    /// Where the reader found it.
    #[serde(skip)]
    pub found: Option<Machine>,
}

pub const VERSION: u32 = 1;

/// What the app has to do to its bots so they match the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The groups and teams there are from now on.
    Group(Vec<Group>),
    /// A bot that came from another computer, without a thread yet.
    Add(Profile),
    /// New name, tag, job, rules, voice, shape, color or group for one that's here already.
    Change(Profile),
    /// The picture with this name, or the bot's own face.
    Wear {
        bot: String,
        picture: Option<String>,
    },
    Delete(String),
    /// Its conversation is on another computer, so from now on it talks in that thread, and the one it may
    /// have here is done with.
    Move {
        bot: String,
        thread: ThreadRef,
        taught: Option<String>,
        told_rules: Option<String>,
    },
    /// Its home is this computer after all, so it starts a conversation of its own here.
    Return(String),
}

impl Ledger {
    pub fn new() -> Self {
        Self {
            machine: Uuid::new_v4().to_string(),
            clock: 0,
            cards: vec![],
            groups: vec![],
            worn: HashMap::new(),
            first: None,
            since: None,
            claims: HashMap::new(),
            machines: HashMap::new(),
            homes: HashMap::new(),
        }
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
        // A ledger from before this was kept. Only one with its own first bot at -1 knows that bot was untouched.
        if self.first.is_none()
            && let Some(card) = self.card(FIRST_ID)
        {
            let at = if card.made.by == self.machine { card.made.at } else { card.made.at.max(0) };
            self.first = Some(Stamp { at, by: self.machine.clone() });
        }
        let mut is_changed = false;
        for bot in roster.bots() {
            let file = pictures.get(&bot.id).copied();
            let index = self.cards.iter().position(|card| card.id == bot.id);
            let Some(index) = index else {
                // A new computer's first bot, as the app made it, loses even against a first bot from before
                // syncing, which the user may have named and talked to for a long time.
                let is_untouched = bot.id == FIRST_ID
                    && bot.name == ORIGINAL_NAME
                    && bot.tag.is_empty()
                    && bot.job.is_empty()
                    && bot.rules.is_empty()
                    && bot.reasoning.is_none()
                    && bot.rounds.is_empty()
                    && bot.shape.is_none()
                    && file.is_none();
                let stamp = if is_first && is_untouched { Stamp { at: -1, by: self.machine.clone() } } else { next(self) };
                let picture = file.map(|file| self.wear(&bot.id, file, name_of(file)));
                if bot.id == FIRST_ID && self.first.is_none() {
                    self.first = Some(stamp.clone());
                }
                self.cards.push(Card {
                    id: bot.id.clone(),
                    name: Part::new(bot.name.clone(), &stamp),
                    tag: Part::new(bot.tag.clone(), &stamp),
                    job: Part::new(bot.job.clone(), &stamp),
                    voice: Part::new(bot.voice.clone(), &stamp),
                    speed: Part::new(bot.speed, &stamp),
                    color: Part::new(bot.color, &stamp),
                    shape: Part::new(bot.shape, &stamp),
                    icon: Part::new(picture, &stamp),
                    group: Part::new(bot.group.clone(), &stamp),
                    rules: Part::new(bot.rules.clone(), &stamp),
                    reasoning: Part::new(bot.reasoning.clone(), &stamp),
                    rounds: Part::new(bot.rounds.clone(), &stamp),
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
            if card.tag.value != bot.tag {
                card.tag = Part::new(bot.tag.clone(), &stamp);
            }
            if card.speed.value != bot.speed {
                card.speed = Part::new(bot.speed, &stamp);
            }
            if card.color.value != bot.color {
                card.color = Part::new(bot.color, &stamp);
            }
            if card.shape.value != bot.shape {
                card.shape = Part::new(bot.shape, &stamp);
            }
            if card.icon.value != picture {
                card.icon = Part::new(picture, &stamp);
            }
            if card.group.value != bot.group {
                card.group = Part::new(bot.group.clone(), &stamp);
            }
            if card.rules.value != bot.rules {
                card.rules = Part::new(bot.rules.clone(), &stamp);
            }
            if card.reasoning.value != bot.reasoning {
                card.reasoning = Part::new(bot.reasoning.clone(), &stamp);
            }
            if card.rounds.value != bot.rounds {
                card.rounds = Part::new(bot.rounds.clone(), &stamp);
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
        for group in roster.groups() {
            let Some(index) = self.groups.iter().position(|card| card.id == group.id) else {
                let stamp = next(self);
                let (name, is_team) = (Part::new(group.name.clone(), &stamp), Part::new(group.is_team, &stamp));
                self.groups.push(GroupCard { id: group.id.clone(), name, is_team, deleted: None });
                is_changed = true;
                continue;
            };
            let card = &self.groups[index];
            let (has_name, has_kind) = (card.name.value == group.name, card.is_team.value == group.is_team);
            if card.deleted.is_some() || has_name && has_kind {
                continue;
            }
            let stamp = next(self);
            let card = &mut self.groups[index];
            if !has_name {
                card.name = Part::new(group.name.clone(), &stamp);
            }
            if !has_kind {
                card.is_team = Part::new(group.is_team, &stamp);
            }
            is_changed = true;
        }
        for index in 0..self.groups.len() {
            let card = &self.groups[index];
            if card.deleted.is_none() && roster.groups().iter().all(|group| group.id != card.id) {
                self.groups[index].deleted = Some(next(self));
                is_changed = true;
            }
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
            is_changed |= ours.tag.take_newer(&theirs.tag);
            is_changed |= ours.job.take_newer(&theirs.job);
            is_changed |= ours.voice.take_newer(&theirs.voice);
            is_changed |= ours.speed.take_newer(&theirs.speed);
            is_changed |= ours.color.take_newer(&theirs.color);
            is_changed |= ours.shape.take_newer(&theirs.shape);
            is_changed |= ours.icon.take_newer(&theirs.icon);
            is_changed |= ours.group.take_newer(&theirs.group);
            is_changed |= ours.rules.take_newer(&theirs.rules);
            is_changed |= ours.reasoning.take_newer(&theirs.reasoning);
            is_changed |= ours.rounds.take_newer(&theirs.rounds);
            if is_older(&theirs.made, &ours.made) {
                ours.made = theirs.made.clone();
                is_changed = true;
            }
            if theirs.deleted.is_some() && theirs.deleted > ours.deleted {
                ours.deleted = theirs.deleted.clone();
                is_changed = true;
            }
        }
        for theirs in &page.groups {
            let stamps = [&theirs.name.stamp, &theirs.is_team.stamp].into_iter().chain(&theirs.deleted);
            self.clock = stamps.map(|stamp| stamp.at).fold(self.clock, i64::max);
            let Some(ours) = self.groups.iter_mut().find(|card| card.id == theirs.id) else {
                self.groups.push(theirs.clone());
                is_changed = true;
                continue;
            };
            is_changed |= ours.name.take_newer(&theirs.name);
            is_changed |= ours.is_team.take_newer(&theirs.is_team);
            if theirs.deleted > ours.deleted {
                ours.deleted = theirs.deleted.clone();
                is_changed = true;
            }
        }
        if is_changed {
            self.part_namesakes();
        }
        // Only this computer needs these, so they're no change for the others.
        if let Some(found) = &page.found {
            self.machines.insert(page.machine.clone(), found.clone());
        }
        match &page.since {
            Some(since) => self.claims.insert(page.machine.clone(), since.clone()),
            None => self.claims.remove(&page.machine),
        };
        match &page.conversations {
            Some(threads) => self.homes.insert(page.machine.clone(), threads.clone().into_iter().collect()),
            None => self.homes.remove(&page.machine),
        };
        is_changed
    }

    /// A computer whose GucciBot was set up again signs with a new name, over the same T3 Code. What the old name said
    /// is of no use then: its claim to the first bot and its threads. That's only sure once its page is gone from
    /// there, as two pages in one T3 Code don't say which is newer. `pages` are all that were read this time.
    pub fn forget_replaced<'a>(&mut self, pages: impl IntoIterator<Item = &'a Page>) {
        let mut read: HashMap<&str, HashSet<&str>> = HashMap::new();
        for page in pages {
            if let Some(found) = &page.found {
                read.entry(found.environment.as_str()).or_default().insert(page.machine.as_str());
            }
        }
        let is_replaced = |(machine, known): (&String, &Machine)| {
            read.get(known.environment.as_str()).is_some_and(|there| !there.contains(machine.as_str()))
        };
        let replaced: Vec<String> =
            self.machines.iter().filter(|it| is_replaced(*it)).map(|(machine, _)| machine.clone()).collect();
        for machine in replaced {
            self.machines.remove(&machine);
            self.claims.remove(&machine);
            self.homes.remove(&machine);
        }
    }

    /// The computer a bot's conversation lives on, unless that's this one. That's the computer that made it, and
    /// for the first bot the one with the oldest claim. Without any claim, every computer keeps its own.
    pub fn home(&self, bot: &str) -> Option<&str> {
        if bot == FIRST_ID {
            let own = self.since.as_ref().map(|since| (since, &self.machine));
            let claims = own.into_iter().chain(self.claims.iter().map(|(machine, since)| (since, machine)));
            let dated = claims.filter_map(|(since, machine)| Some((since.parse::<jiff::Timestamp>().ok()?, machine)));
            let oldest = dated.min().map(|(_, machine)| machine.as_str());
            return oldest.filter(|machine| *machine != self.machine);
        }
        let card = self.card(bot)?;
        (card.made.by != self.machine).then_some(card.made.by.as_str())
    }

    /// Claims the first bot's home with when its thread here was started, unless that bot was untouched when this
    /// computer started syncing. The oldest one counts. Returns whether that changed anything.
    pub fn claim(&mut self, since: &str) -> bool {
        let Ok(new) = since.parse::<jiff::Timestamp>() else { return false };
        let is_untouched = self.first.as_ref().is_none_or(|first| first.at < 0);
        let known = self.since.as_ref().and_then(|known| known.parse::<jiff::Timestamp>().ok());
        if is_untouched || known.is_some_and(|known| known <= new) {
            return false;
        }
        self.since = Some(since.into());
        true
    }

    /// Whether this computer's own first bot, `here`, can claim to be the first bot's home and hasn't yet, as the
    /// age of its thread isn't known. Until it is, nobody can tell whose thread is the oldest.
    pub fn may_claim(&self, here: Option<&Profile>) -> bool {
        let is_used = self.first.as_ref().is_some_and(|first| first.at >= 0);
        let has_thread = here.is_some_and(|bot| bot.id == FIRST_ID && bot.home.is_none() && bot.thread.is_some());
        is_used && has_thread && self.since.is_none()
    }

    /// This computer talks to the first bot on another computer now, so it isn't home to it any more.
    pub fn give_up_first(&mut self) {
        self.since = None;
    }

    /// Whether that computer has a GucciBot that tells where its bots' conversations are.
    pub fn tells_homes(&self, machine: &str) -> bool {
        self.homes.contains_key(machine)
    }

    /// What T3 Code calls that computer, if this one has reached it.
    pub fn label(&self, machine: &str) -> Option<&str> {
        self.machines.get(machine).map(|machine| machine.label.as_str()).filter(|label| !label.is_empty())
    }

    /// The threads this computer has for the bots it is home to, for the others to talk to them there.
    pub fn conversations(&self, roster: &Roster) -> BTreeMap<String, Conversation> {
        let is_ours = |bot: &&Profile| bot.home.is_none() && self.card(&bot.id).is_none_or(|card| card.is_alive());
        let ours = roster.bots().iter().filter(is_ours).filter(|bot| self.home(&bot.id).is_none());
        let threads =
            ours.filter_map(|bot| Some((bot.id.clone(), bot.thread.clone()?, bot.taught.clone(), bot.told_rules.clone())));
        threads.map(|(bot, thread, taught, told_rules)| (bot, Conversation { thread, taught, told_rules })).collect()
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
        let mut steps: Vec<_> = self.regroup(roster).map(Step::Group).into_iter().collect();
        for card in &self.cards {
            let here = roster.get(&card.id);
            match (here, card.is_alive()) {
                (Some(_), false) => steps.push(Step::Delete(card.id.clone())),
                (None, false) => {}
                (None, true) => {
                    let mut bot = Profile::new(&card.name.value, &card.voice.value);
                    bot.tag = card.tag.value.clone();
                    (bot.id, bot.job, bot.color) = (card.id.clone(), card.job.value.clone(), card.color.value);
                    (bot.speed, bot.shape, bot.group) = (card.speed.value, card.shape.value, card.group.value.clone());
                    bot.rules = card.rules.value.clone();
                    bot.reasoning = card.reasoning.value.clone();
                    bot.rounds = card.rounds.value.clone();
                    steps.push(Step::Add(bot));
                }
                (Some(bot), true) if !card.fits(bot) => {
                    let mut bot = bot.clone();
                    bot.tag = card.tag.value.clone();
                    (bot.name, bot.job, bot.voice) = (card.name.value.clone(), card.job.value.clone(), card.voice.value.clone());
                    (bot.speed, bot.color, bot.shape) = (card.speed.value, card.color.value, card.shape.value);
                    (bot.group, bot.rules) = (card.group.value.clone(), card.rules.value.clone());
                    (bot.reasoning, bot.rounds) = (card.reasoning.value.clone(), card.rounds.value.clone());
                    steps.push(Step::Change(bot));
                }
                (Some(_), true) => {}
            }
            if card.is_alive() {
                steps.extend(self.place(&card.id, here));
            }
            let worn = self.worn.get(&card.id).map(|worn| &worn.name);
            if card.is_alive() && worn != card.icon.value.as_ref() {
                steps.push(Step::Wear { bot: card.id.clone(), picture: card.icon.value.clone() });
            }
        }
        steps
    }

    /// The groups the roster should have, if it has others. They keep the order they have here.
    fn regroup(&self, roster: &Roster) -> Option<Vec<Group>> {
        let alive = self.groups.iter().filter(|card| card.deleted.is_none());
        let place = |group: &Group| roster.groups().iter().position(|here| here.id == group.id).unwrap_or(usize::MAX);
        let group = |card: &GroupCard| Group { id: card.id.clone(), name: card.name.value.clone(), is_team: card.is_team.value };
        let mut groups: Vec<_> = alive.map(group).collect();
        groups.sort_by_key(place);
        (groups != roster.groups()).then_some(groups)
    }

    /// Where a bot that's here, or about to be, has to talk, if that isn't where it does.
    fn place(&self, id: &str, here: Option<&Profile>) -> Option<Step> {
        // Its thread here may be the oldest, and moving would put it away for good.
        if id == FIRST_ID && self.may_claim(here) {
            return None;
        }
        let now = here.map(|bot| (bot.thread.clone(), bot.home.clone())).unwrap_or_default();
        let Some(machine) = self.home(id) else {
            return now.1.is_some().then(|| Step::Return(id.into()));
        };
        // Until that computer has been reached, and has a thread for it, the bot talks where it does now.
        let conversation = self.homes.get(machine)?.get(id)?;
        let environment = self.machines.get(machine)?.environment.clone();
        let thread = ThreadRef { id: conversation.thread.clone(), environment: Some(environment) };
        let is_there = now == (Some(thread.id.clone()), thread.environment.clone());
        (!is_there).then(|| Step::Move {
            bot: id.into(),
            thread,
            taught: conversation.taught.clone(),
            told_rules: conversation.told_rules.clone(),
        })
    }

    /// What this computer tells the others. The app adds the pictures and the threads.
    pub fn page(&self) -> Page {
        let (machine, cards, groups) = (self.machine.clone(), self.cards.clone(), self.groups.clone());
        Page { version: VERSION, machine, cards, groups, since: self.since.clone(), ..Page::default() }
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
    let parts = [
        &card.name.stamp,
        &card.tag.stamp,
        &card.job.stamp,
        &card.voice.stamp,
        &card.speed.stamp,
        &card.color.stamp,
        &card.shape.stamp,
        &card.icon.stamp,
        &card.group.stamp,
        &card.rules.stamp,
        &card.reasoning.stamp,
        &card.rounds.stamp,
        &card.made,
    ];
    parts.into_iter().chain(&card.deleted).map(|stamp| stamp.at).max().unwrap_or_default()
}

// MARK: Through T3 Code

const TITLE: &str = "GucciBot sync";
/// The user's other computers find the page and its pictures by these, also those still on T3Bot, as the app was
/// called before. So they keep that name.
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
    #[serde(default)]
    label: String,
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
            let found = Machine { environment: link.environment_id.clone(), label: link.label.clone() };
            pages.extend(projects.iter().filter_map(read).map(|page| Page { found: Some(found.clone()), ..page }));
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

/// How a computer exchanges sync pages with the user's other computers.
pub trait SyncTransport: Send + Sync {
    /// Collects sync pages from reachable peers, paired with the [`Machine`] descriptor where each was found.
    fn gather<'a>(&'a self) -> BoxFuture<'a, Result<Vec<(Machine, Page)>>>;

    /// Publishes this computer's sync [`Page`] to reachable peers.
    fn publish<'a>(&'a self, page: &'a Page) -> BoxFuture<'a, Result<()>>;
}

impl SyncTransport for Post {
    fn gather<'a>(&'a self) -> BoxFuture<'a, Result<Vec<(Machine, Page)>>> {
        Box::pin(async move {
            let pages = Post::gather(self).await?;
            Ok(pages
                .into_iter()
                .map(|page| {
                    let machine =
                        page.found.clone().unwrap_or_else(|| Machine { environment: page.machine.clone(), label: String::new() });
                    (machine, page)
                })
                .collect())
        })
    }

    fn publish<'a>(&'a self, page: &'a Page) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { Post::publish(self, page).await })
    }
}

/// Sync transport that exchanges pages directly with remote GucciBot environments over JSON-RPC.
#[derive(Debug, Clone)]
pub struct RemoteSyncTransport {
    clients: Vec<RemoteClient>,
}

impl RemoteSyncTransport {
    pub fn new(clients: Vec<RemoteClient>) -> Self {
        Self { clients }
    }

    pub fn clients(&self) -> &[RemoteClient] {
        &self.clients
    }
}

impl SyncTransport for RemoteSyncTransport {
    fn gather<'a>(&'a self) -> BoxFuture<'a, Result<Vec<(Machine, Page)>>> {
        Box::pin(async move {
            let mut gathered = Vec::new();
            for client in self.clients.iter().filter(|client| client.environment().online) {
                let Ok(mut page) = client.sync_get().await else { continue };
                let env = client.environment();
                let machine = Machine { environment: env.id.clone(), label: env.name.clone() };
                page.found = Some(machine.clone());
                gathered.push((machine, page));
            }
            Ok(gathered)
        })
    }

    fn publish<'a>(&'a self, page: &'a Page) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let mut succeeded = 0usize;
            let mut last_error = None;
            for client in self.clients.iter().filter(|client| client.environment().online) {
                match client.sync_push(page).await {
                    Ok(_) => succeeded += 1,
                    Err(err) => last_error = Some(err),
                }
            }
            if succeeded == 0
                && let Some(err) = last_error
            {
                return Err(err);
            }
            Ok(())
        })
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
