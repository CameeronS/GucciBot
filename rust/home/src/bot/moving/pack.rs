//! What goes along to another home, as text.

use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    rc::Rc,
    sync::Arc,
};

use base64::{Engine, prelude::BASE64_STANDARD};
use guccibot_core::{
    Error,
    client::{Message, T3Client},
    direct::threads::{Carried, read_whole},
    handoff::Kept,
    notes::{Note, Notebook},
    orders::{Service, ThreadRef},
    permissions::Computer,
    replies::Replies,
    roster::{FIRST_ID, Group, Profile},
    speed::Speed,
};
use guccibot_homes::{Outcome, moving::Packed};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    super::{archive::Chat, skills::Library},
    Bots, FAILED, GOING, Hold, STARTING, STOPPED, State, elsewhere,
};
use crate::view::Runner;

/// A home only takes what it knows how to read.
pub const VERSION: u32 = 1;
/// Years of chats are much less, and all of it has to fit in memory.
pub const MOST: usize = 512 * 1024 * 1024;
/// How much goes at once. As JSON it can take twice as much, and what the user says goes in between.
const PIECE: usize = 512 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    pub version: u32,
    /// Since when nothing changed about the bots, in milliseconds.
    pub at: i64,
    /// What goes for every bot of the old home that has no choice of its own.
    pub computer: Computer,
    pub speed: Speed,
    pub groups: Vec<Group>,
    pub(in crate::bot) skills: Library,
    pub(in crate::bot) bots: Vec<Traveller>,
}

/// A bot with everything about it, apart from what only works on its own computer.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::bot) struct Traveller {
    pub is_first: bool,
    pub profile: Profile,
    pub models: BTreeMap<Runner, String>,
    pub replies: Replies,
    pub icon: Option<String>,
    pub notes: Vec<Note>,
    /// Of its rounds, as the file has them.
    pub reports: String,
    pub archives: Vec<Chat>,
    /// The mail it may not read.
    pub withheld: Vec<Service>,
    pub conversations: Vec<Carried>,
}

/// Everything, until the other home has it.
pub struct Held {
    text: Arc<str>,
    hash: String,
    pub fingerprint: String,
    pub bots: Vec<String>,
}

impl Held {
    fn packed(&self) -> Packed {
        Packed { size: self.text.len(), hash: self.hash.clone() }
    }
}

pub fn hash(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Package {
    /// Tells whether anything changed since.
    pub fn fingerprint(&self) -> String {
        hash(&serde_json::to_vec(self).expect("a package is JSON"))
    }
}

impl State {
    pub(super) fn thread_in_t3_code(&self, bot: &str) -> Option<ThreadRef> {
        if self.is_direct() {
            return self.parked.in_t3_code(bot);
        }
        Some(ThreadRef { id: self.view.roster.get(bot)?.thread.clone()?, environment: None })
    }

    /// What goes for the bot elsewhere, without its conversations here.
    fn as_text(&self, bot: &Profile) -> Profile {
        let mut profile = bot.clone();
        if profile.id == FIRST_ID {
            profile.id = self.moves.first_as[0].clone();
        }
        (profile.thread, profile.taught, profile.told_rules, profile.placed, profile.shown) = (None, None, None, None, None);
        profile.rounds.iter_mut().for_each(|round| round.thread = None);
        profile
    }
}

impl Bots {
    pub(super) async fn pack(self: &Rc<Self>, id: String, partly: bool) -> Outcome<Packed> {
        // It has to be one that the other home can use.
        self.setup.moving(&id, "json")?;
        if let Some(hold) = &self.now().hold {
            return match &hold.held {
                Some(held) if hold.id == id => Ok(held.packed()),
                _ => Err(GOING.into()),
            };
        }
        if self.now().moves.has_left(&id) {
            return Err(FAILED.into());
        }
        if let Some(why) = self.why_not() {
            return Err(why);
        }
        if self.now().own_bots().is_empty() {
            return Err("None of your bots live there any more.".into());
        }
        if self.now().moves.first_as.is_empty() {
            self.change().moves.first_as.push(format!("{:X}", Uuid::new_v4().hyphenated()));
            self.try_save().map_err(|error| format!("Couldn’t save that: {error}"))?;
        }
        self.hold(id);
        let held = self.pack_all(partly).await;
        let held = held.inspect_err(|_| self.release(true))?;
        let packed = held.packed();
        if let Some(hold) = &mut self.state.borrow_mut().hold {
            hold.held = Some(held);
        }
        Ok(packed)
    }

    async fn pack_all(&self, partly: bool) -> Outcome<Held> {
        let bots = self.now().own_bots();
        let mut chats = HashMap::new();
        for bot in &bots {
            if let Some(chat) = self.chat_in_t3_code(bot, partly).await? {
                chats.insert(bot, chat);
            }
        }
        let at = self.now().hold.as_ref().map(|hold| hold.at).ok_or(STOPPED)?;
        let mut package = self.snapshot(at)?;
        let fingerprint = package.fingerprint();
        for (bot, traveller) in bots.iter().zip(&mut package.bots) {
            traveller.conversations.extend(chats.remove(bot));
        }
        let (text, hash) = elsewhere(move || {
            let text = serde_json::to_string(&package).expect("a package is JSON");
            let hash = hash(text.as_bytes());
            (text, hash)
        })
        .await;
        if text.len() > MOST {
            return Err("Your bots’ chats are too big to move. Delete some old ones, then try again.".into());
        }
        Ok(Held { text: text.into(), hash, fingerprint, bots })
    }

    /// Everything about the bots here, apart from what T3 Code has.
    pub(super) fn snapshot(&self, at: i64) -> Outcome<Package> {
        let state = self.now();
        let direct = state.direct.as_ref().ok_or(STARTING)?;
        let ids = state.own_bots();
        let roster = &state.view.roster;
        let pack = |bot: &Profile| -> Outcome<Traveller> {
            let folder = self.setup.folder(&bot.id);
            let chosen = bot.model.clone().map(|model| (state.view.agents.runner, model));
            let archive = |thread: &String| {
                let chat = self.setup.read_chat(&bot.id, thread);
                if chat.is_none() {
                    log::warn!("An old chat of a bot can't be read, so it stays here");
                }
                chat
            };
            let unread = |error: io::Error| format!("Couldn’t read everything about {}: {error}", bot.name);
            Ok(Traveller {
                is_first: bot.id == FIRST_ID,
                profile: state.as_text(bot),
                models: state.parked.models(&bot.id).chain(chosen).collect(),
                replies: state.view.replies.get(&bot.id).cloned().unwrap_or_default(),
                icon: if_there(fs::read(self.setup.icon(&bot.id))).map_err(unread)?.map(|icon| BASE64_STANDARD.encode(icon)),
                notes: Notebook::in_folder(&folder).list().map_err(|error| error.to_string())?,
                reports: if_there(fs::read_to_string(self.setup.reports(&bot.id))).map_err(unread)?.unwrap_or_default(),
                archives: bot.archived_chats.iter().filter_map(|chat| archive(&chat.thread)).collect(),
                withheld: Service::ALL.into_iter().filter(|service| !state.may_use_mail(*service, &bot.id)).collect(),
                conversations: direct.carried(&folder),
            })
        };
        let bots = ids.iter().filter_map(|id| roster.get(id)).map(pack).collect::<Outcome<Vec<_>>>()?;
        let is_used = |group: &&Group| bots.iter().any(|bot| bot.profile.group.as_ref() == Some(&group.id));
        let own: Vec<_> = ids.iter().map(String::as_str).collect();
        Ok(Package {
            version: VERSION,
            at,
            computer: state.view.agents.computer,
            speed: state.view.speed,
            groups: roster.groups().iter().filter(is_used).cloned().collect(),
            skills: state.skills.of(&own, state.moves.first_as.first().map(String::as_str)),
            bots,
        })
    }

    /// What was said to the bot in T3 Code. When not all of it can be read, the copy that's kept here has to do.
    async fn chat_in_t3_code(&self, bot: &str, partly: bool) -> Outcome<Option<Carried>> {
        let (thread, client, kept, name) = {
            let state = &mut *self.state.borrow_mut();
            let kept = state.kept.entry(bot.into()).or_insert_with(|| Arc::new(Kept::load(self.setup.chat(bot)))).clone();
            (state.thread_in_t3_code(bot), state.client.clone(), kept, state.name_of(bot))
        };
        let copy = || kept.part().filter(|part| !part.messages.is_empty());
        let Some(thread) = thread else {
            return Ok(copy().map(|part| Carried::from_t3_code(&part.thread, part.messages)));
        };
        let copy = || copy().filter(|part| part.thread == thread.id).map(|part| part.messages).unwrap_or_default();
        let (messages, is_whole) = match read_chat(client.as_ref(), &thread).await {
            Ok(None) => return Err(super::is_busy(&name)),
            Ok(Some((mut messages, true))) => {
                put_in_dates(&mut messages, &copy());
                (messages, true)
            }
            Ok(Some((mut latest, false))) => {
                kept.add(&thread.id, &mut latest, None);
                (copy(), false)
            }
            // The user deleted it there, and the bot still knows this much.
            Err(Error::MissingThread(_)) => (copy(), true),
            Err(error) => {
                log::warn!("Couldn't read a bot's chat in T3 Code: {error}");
                (copy(), false)
            }
        };
        if !is_whole && !partly {
            return Err(format!("Not all of {name}’s chat in T3 Code can be read now. Open T3 Code, then try again."));
        }
        Ok(Some(Carried::from_t3_code(&thread.id, messages)))
    }

    pub(super) fn read_held(&self, id: &str, at: usize) -> Outcome<String> {
        let state = self.now();
        let held = state.hold.as_ref().filter(|hold: &&Hold| hold.id == id).and_then(|hold| hold.held.as_ref()).ok_or(STOPPED)?;
        let rest = held.text.get(at..).ok_or(FAILED)?;
        Ok(rest[..rest.floor_char_boundary(PIECE)].into())
    }
}

async fn read_chat(client: Option<&T3Client>, thread: &ThreadRef) -> Result<Option<(Vec<Message>, bool)>, Error> {
    let client = client.ok_or_else(|| Error::new("There's no T3 Code here."))?;
    read_whole(client, thread).await
}

/// T3 Code doesn't always tell when something was said, but the copy here may know.
fn put_in_dates(messages: &mut [Message], known: &[Message]) {
    let of = |message: &Message| (message.run_id.clone(), message.role.clone(), message.text.clone());
    let known: HashMap<_, _> = known.iter().map(|message| (of(message), &message.created_at)).collect();
    for message in messages.iter_mut().filter(|message| message.created_at.is_none()) {
        message.created_at = known.get(&of(message)).copied().cloned().flatten();
    }
}

pub fn if_there<T>(read: io::Result<T>) -> io::Result<Option<T>> {
    match read {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        read => read.map(Some),
    }
}
