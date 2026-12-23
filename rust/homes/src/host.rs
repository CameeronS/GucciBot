//! This computer as a home: which devices may join, and a seat of the engine for each that's here.

mod guest;
mod invites;
mod ledger;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};

use futures_util::future::BoxFuture;
use guccibot_link::{
    Doorbell, Error, Home, HomeRecord, HomeSetup, HomeTicket, Invite, Link, Listen, Membership, PublicKey, Relay, Seen,
};
use log::warn;
use serde_json::{Value, json};
use tokio::{
    sync::{Mutex as AsyncMutex, mpsc, watch},
    task::JoinSet,
};

use crate::{
    engine::{Engine, Outcome},
    here::{Here, Knock, Machine, ShownInvite},
    kept::{HostFile, HostSecrets, Kept, Save},
    moving::Step,
    say,
    words::AtHome,
};

pub struct HostSetup {
    pub engine: Arc<dyn Engine>,
    /// What the computer is called, for as long as the user gave it no other name.
    pub name: String,
    /// Usually [`Relay::standard`].
    pub relay: Option<Relay>,
    /// Usually [`Listen::Network`].
    pub listen: Listen,
    pub file: HostFile,
    pub secrets: HostSecrets,
    /// Neither may call the host.
    pub save_file: Save<HostFile>,
    pub save_secrets: Save<HostSecrets>,
}

/// This computer as a home. Cheap to clone. Dropping the last one ends every link, and so does [`share`](Self::share) with
/// `false`. What goes wrong is in words for the user.
#[derive(Clone)]
pub struct Host {
    inside: Arc<Inside>,
    _end: Arc<End>,
}

/// The tasks hold on to what's inside, so this ends them.
struct End(Arc<Inside>);

impl Drop for End {
    fn drop(&mut self) {
        self.0.close();
    }
}

pub(crate) struct Inside {
    engine: Arc<dyn Engine>,
    computer: String,
    relay: Option<Relay>,
    listen: Listen,
    file: Arc<Kept<HostFile>>,
    secrets: Arc<Kept<HostSecrets>>,
    /// Only while devices can join.
    open: Mutex<Option<Open>>,
    /// Whoever makes, uses or ends a code goes first, and then the next. Sharing is turned on and off that way too.
    turn: AsyncMutex<()>,
    here: watch::Sender<Here>,
    about: watch::Sender<AtHome>,
    /// The devices that the engine was told of last.
    devices: Mutex<Option<Vec<String>>>,
}

struct Open {
    home: Home,
    bell: watch::Sender<Option<Arc<Doorbell>>>,
    /// Whether the code that's good now is one the user asked for, rather than only for whoever asks to join.
    shows_invite: bool,
    knocks: Vec<Knock>,
    _tasks: JoinSet<()>,
}

impl Host {
    pub async fn start(setup: HostSetup) -> Self {
        let HostSetup { engine, name, relay, listen, file, secrets, save_file, save_secrets } = setup;
        let is_shared = file.is_shared;
        let here = Here {
            id: secrets.keys.home_id(),
            name: file.name.clone().unwrap_or_else(|| name.clone()),
            is_shared: false,
            problem: None,
            invite: None,
            devices: vec![],
            asks: vec![],
        };
        let inside = Arc::new(Inside {
            engine,
            computer: name,
            relay,
            listen,
            file: Arc::new(Kept::new(file, save_file)),
            secrets: Arc::new(Kept::new(secrets, save_secrets)),
            open: Mutex::new(None),
            turn: AsyncMutex::new(()),
            here: watch::Sender::new(here),
            about: watch::Sender::default(),
            devices: Mutex::default(),
        });
        if is_shared {
            inside.open().await;
        }
        inside.publish();
        Self { _end: Arc::new(End(inside.clone())), inside }
    }

    /// How things stand, now and whenever it changes. Copy what it lends before you call the host again, which waits for it.
    pub fn here(&self) -> watch::Receiver<Here> {
        self.inside.here.subscribe()
    }

    /// Lets devices join, or disconnects them all. They stay in the list, and come back when it's on again.
    pub async fn share(&self, on: bool) -> Outcome<()> {
        let _turn = self.inside.turn.lock().await;
        self.inside.file.change(|file| file.is_shared = on)?;
        let is_open = self.inside.lock().is_some();
        match on {
            true if !is_open => self.inside.open().await,
            false => self.inside.close(),
            true => {}
        }
        self.inside.publish();
        Ok(())
    }

    /// Shows a code for one more device, in place of the one before. It's good once, for 5 minutes and 5 tries.
    pub async fn invite(&self) -> Outcome<Invite> {
        self.inside.invite().await
    }

    /// Hides the code. It stays good for a device that asked to join and shows it.
    pub async fn cancel_invite(&self) {
        self.inside.cancel_invite().await
    }

    pub fn rename(&self, name: &str) -> Outcome<()> {
        self.inside.rename(name)
    }

    /// Ends the link of a device by its [`Machine::id`], and lets it in again only with a new code.
    pub fn remove(&self, device: &str) -> Outcome<()> {
        self.inside.remove(device)
    }

    /// Adds this home to the account that the ticket is from, so that a new device finds it there.
    pub async fn add_to_account(&self, ticket: &HomeTicket) -> Outcome<()> {
        self.inside.add_to_account(ticket).await
    }

    /// Someone who asked to join gets no code, by its [`Knock::id`].
    pub fn turn_down(&self, ask: &str) {
        self.inside
            .answer_knock(ask, |bell| {
                bell.turn_down(ask);
                Ok(())
            })
            .expect("turning down can't fail");
    }

    /// The same, and whatever else that device asks.
    pub fn block(&self, ask: &str) -> Outcome<()> {
        self.inside.answer_knock(ask, |bell| bell.block(ask).map_err(|error| say::why(&error)))
    }

    /// Any of the commands that are [`Way::Host`](crate::Way::Host), with the arguments as the page or a device sends them.
    pub async fn command(&self, name: &str, with: Value) -> Outcome {
        self.inside.command(name, with).await
    }

    pub(crate) fn step(&self, step: Step) -> BoxFuture<'static, Outcome> {
        self.inside.engine.step(step)
    }

    /// Call it when the computer woke up or the network changed.
    pub fn wake(&self) {
        if let Some(open) = &*self.inside.lock() {
            open.home.wake();
            if let Some(bell) = &*open.bell.borrow() {
                bell.wake();
            }
        }
    }
}

impl Inside {
    fn lock(&self) -> MutexGuard<'_, Option<Open>> {
        self.open.lock().unwrap()
    }

    fn name(&self) -> String {
        self.file.get().name.unwrap_or_else(|| self.computer.clone())
    }

    async fn open(self: &Arc<Self>) {
        let (record, keys) = (self.file.get().record, self.secrets.get().keys);
        let file = self.file.clone();
        let save = Box::new(move |record: &HomeRecord| file.change(|file| file.record = record.clone()));
        let (relay, listen) = (self.relay.clone(), self.listen.clone());
        let home = Home::start(HomeSetup { keys, name: self.name(), record, relay, listen, save }).await;
        let bell = self.secrets.get().membership.map(|membership| self.ring(membership));
        let bell = watch::Sender::new(bell);
        let mut tasks = JoinSet::new();
        tasks.spawn(receive(self.clone(), home.clone()));
        tasks.spawn(invites::look_after(self.clone(), home.clone(), bell.subscribe()));
        *self.lock() = Some(Open { home, bell, shows_invite: false, knocks: vec![], _tasks: tasks });
    }

    fn close(&self) {
        let open = self.lock().take();
        if let Some(open) = open {
            open.home.stop();
        }
    }

    fn ring(&self, membership: Membership) -> Arc<Doorbell> {
        let secrets = self.secrets.clone();
        let save =
            Box::new(move |membership: &Membership| secrets.change(|secrets| secrets.membership = Some(membership.clone())));
        Arc::new(Doorbell::start(membership, &self.name(), self.relay.clone(), save))
    }

    /// Tells everyone how things are now.
    fn publish(&self) {
        let open = self.lock();
        let (name, id) = (self.name(), self.secrets.get().keys.home_id());
        let here = match &*open {
            None => {
                let devices = self.file.get().record.devices;
                let devices = devices.into_iter().map(|device| Machine::from(&Seen { device, is_on: false })).collect();
                Here { id, name, is_shared: false, problem: None, invite: None, devices, asks: vec![] }
            }
            Some(open) => {
                let now = open.home.here().borrow().clone();
                Here {
                    id,
                    name,
                    is_shared: true,
                    problem: now.problem.map(|problem| self.plain(problem)),
                    invite: now.invite.as_ref().filter(|_| open.shows_invite).map(ShownInvite::from),
                    devices: now.devices.iter().map(Machine::from).collect(),
                    asks: open.knocks.clone(),
                }
            }
        };
        let devices: Vec<String> = here.devices.iter().map(|device| device.id.clone()).collect();
        let mut known = self.devices.lock().unwrap();
        if known.as_ref() != Some(&devices) {
            self.engine.keep_only(&devices);
            *known = Some(devices);
        }
        drop(known);
        let about = AtHome { invite: here.invite.clone(), devices: here.devices.clone(), asks: here.asks.clone() };
        set(&self.about, about);
        set(&self.here, here);
    }

    /// The link's own words name a part of GucciBot that the user has never heard of.
    fn plain(&self, problem: String) -> String {
        if self.relay.is_none() && problem.contains("relay") {
            return "Devices only find this computer on its own network so far.".into();
        }
        if problem == Error::RelayUnreachable.to_string() {
            return "Devices only find this computer on its own network, as the internet can’t be reached.".into();
        }
        problem
    }

    fn rename(&self, name: &str) -> Outcome<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(say::NO_NAME.into());
        }
        self.file.change(|file| file.name = Some(name.into()))?;
        if let Some(open) = &*self.lock() {
            open.home.rename(name);
            if let Some(bell) = &*open.bell.borrow() {
                bell.rename(name);
            }
        }
        self.publish();
        Ok(())
    }

    fn remove(&self, device: &str) -> Outcome<()> {
        let Ok(device) = device.parse::<PublicKey>() else { return Ok(()) };
        let home = self.lock().as_ref().map(|open| open.home.clone());
        let removed = match home {
            Some(home) => home.remove(&device).map_err(|error| say::why(&error)),
            None => self.file.change(|file| {
                let devices = &mut file.record.devices;
                if devices.iter().any(|known| known.id == device) {
                    devices.retain(|known| known.id != device);
                    // So that it's told once devices can join again.
                    file.record.removed.push(device);
                }
            }),
        };
        self.publish();
        removed
    }

    async fn add_to_account(&self, ticket: &HomeTicket) -> Outcome<()> {
        let (before, keys) = (self.secrets.get().membership, self.secrets.get().keys);
        let began = Membership::begin(ticket, &keys, &self.name(), self.relay.as_ref()).await;
        let membership = began.map_err(|error| say::why(&error))?;
        if let Err(why) = self.secrets.change(|secrets| secrets.membership = Some(membership.clone())) {
            let _ = membership.leave().await;
            return Err(why);
        }
        if let Some(open) = &*self.lock() {
            open.bell.send_replace(Some(self.ring(membership)));
        }
        // In case it was in another account. In this one the token from before is over already.
        if let Some(before) = before {
            let _ = before.leave().await;
        }
        Ok(())
    }

    pub(crate) async fn command(self: &Arc<Self>, name: &str, with: Value) -> Outcome {
        let id = || with["id"].as_str().ok_or(say::NOT_WHOLE);
        match name {
            "invite_device" => _ = self.invite().await?,
            "cancel_invite" => self.cancel_invite().await,
            "remove_device" => self.remove(id()?)?,
            "turn_down" => self.answer_knock(id()?, |bell| {
                bell.turn_down(with["id"].as_str().unwrap_or_default());
                Ok(())
            })?,
            "block_ask" => {
                let id = id()?;
                self.answer_knock(id, |bell| bell.block(id).map_err(|error| say::why(&error)))?;
            }
            "add_home" => {
                let ticket = serde_json::from_value(with["ticket"].clone()).map_err(|_| say::NOT_WHOLE)?;
                self.add_to_account(&ticket).await?;
            }
            "move_step" => {
                let step = serde_json::from_value(with).map_err(|_| say::NOT_KNOWN)?;
                return self.engine.step(step).await;
            }
            _ => return Err(say::NOT_KNOWN.into()),
        }
        Ok(json!(null))
    }
}

fn set<T: PartialEq>(watched: &watch::Sender<T>, now: T) {
    watched.send_if_modified(|before| {
        let is_new = *before != now;
        *before = now;
        is_new
    });
}

/// Gives each device a task of its own, which gets all of its links.
async fn receive(inside: Arc<Inside>, home: Home) {
    let mut guests: HashMap<PublicKey, mpsc::UnboundedSender<Link>> = HashMap::new();
    let mut tasks = JoinSet::new();
    while let Some(link) = home.next().await {
        while let Some(ended) = tasks.try_join_next() {
            if let Err(error) = ended {
                warn!("What looks after a device ended: {error}");
            }
        }
        let who = link.who();
        let Some(link) = (match guests.get(&who) {
            Some(guest) => guest.send(link).err().map(|failed| failed.0),
            None => Some(link),
        }) else {
            continue;
        };
        let (links, to_take) = mpsc::unbounded_channel();
        tasks.spawn(guest::serve(inside.clone(), who, to_take));
        let _ = links.send(link);
        guests.insert(who, links);
    }
    // The links go with the tasks.
}
