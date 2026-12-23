//! The user's bots: making, changing and deleting them, and how they look in T3 Code.

use std::{path::PathBuf, rc::Rc, sync::Arc};

use guccibot_core::{
    Error, Result,
    brain::{Brain, Counter, Heard},
    bundle::BotBundle,
    client::ThreadState,
    connection::T3Connection,
    label::{self, Label},
    lean_workspace,
    notes::{Note, Notebook},
    orders::ThreadRef,
    replies::Reader,
    roster::{Appearance, FIRST_ID, OLD_NAME, ORIGINAL_NAME, Profile, Roster},
    shelf::Shelf,
    watcher::Watcher,
};
use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use tokio::sync::oneshot;
use unicode_segmentation::UnicodeSegmentation;
use uuid::Uuid;

use super::{Bots, Seat, Work, elsewhere, icon, seats::Here, settings::write_whole};

impl Seat {
    pub fn import_bundle(&self, json: String) -> impl Future<Output = std::result::Result<(), String>> + use<> {
        let (send, receive) = oneshot::channel();
        let bundle = BotBundle::parse(&json).map(|bundle| self.run(move |here| _ = send.send(here.install_bundle(bundle))));
        async {
            bundle?;
            receive.await.map_err(|_| "GucciBot isn’t ready yet.")?.map(drop)
        }
    }
}

pub(super) fn taken(name: &str) -> String {
    format!("You already have a bot called {name}.")
}

/// Archives what `leftovers` found.
pub(super) async fn put_away(connection: &T3Connection, (threads, project): (Vec<String>, Option<PathBuf>)) -> Result<()> {
    for thread in threads {
        connection.organize(&thread, "archive").await?;
    }
    match project {
        Some(folder) => Shelf::new(connection.clone(), "", GROUP_NAME).put_away(&folder).await,
        None => Ok(()),
    }
}
use crate::view::{Glance, Icon, Line};

const GROUP_NAME: &str = "Bots";
/// How many threads keep their label.
const MOST_LABELS: usize = 200;
/// How far another computer's clock may be off.
const CLOCKS: SignedDuration = SignedDuration::from_mins(1);

/// Brackets would end an order early, and a very long name wouldn't fit anywhere. Empty when nothing is left.
pub fn tidy(name: &str) -> String {
    let parts = name.split(|c: char| c.is_whitespace() || "()[]:\"“”".contains(c)).filter(|part| !part.is_empty());
    let words = parts.collect::<Vec<_>>().join(" ");
    words.graphemes(true).take(30).collect::<String>().trim().into()
}

impl Bots {
    pub(super) fn edit(&self, id: &str, change: impl FnOnce(&mut Profile)) {
        {
            let mut state = self.change();
            let Some(bot) = state.view.roster.get_mut(id) else { return };
            let before = bot.clone();
            change(bot);
            if *bot == before {
                return;
            }
        }
        self.save();
    }

    /// The first bot had the app's name until the user named it. The app is called GucciBot now, and so is that bot.
    pub(super) fn drop_old_name(&self) {
        let is_old = {
            let roster = &self.now().view.roster;
            roster.get(FIRST_ID).is_some_and(|bot| bot.name == OLD_NAME) && roster.named(ORIGINAL_NAME).is_none()
        };
        if is_old {
            self.edit(FIRST_ID, |bot| bot.name = ORIGINAL_NAME.into());
        }
    }

    /// Changes who is with whom.
    pub(super) fn regroup(&self, change: impl FnOnce(&mut Roster)) {
        {
            let roster = &mut self.change().view.roster;
            let before = roster.clone();
            change(roster);
            if *roster == before {
                return;
            }
        }
        self.save();
    }

    pub(super) fn brain_of(&self, bot: &Profile) -> Result<Brain> {
        let state = &mut *self.state.borrow_mut();
        if let Some(known) = state.brains.get(&bot.id) {
            return Ok(known.clone());
        }
        let found = state.provider().zip(state.model_for(bot));
        let (client, model) = found.ok_or_else(|| Error::new(format!("I can't find a brain for {}.", bot.name)))?;
        let folder = self.setup.folder(&bot.id);
        lean_workspace::prepare(&folder, &self.setup.home).map_err(|error| Error::new(error.to_string()))?;
        // A bot that moved talks on its home computer. One whose home has no thread for it yet waits for that,
        // rather than start a conversation here that would only be put away. Any other talks here, in the thread it
        // has or a new one, as its home may never tell: it may be gone, or have an older GucciBot.
        let (thread, elsewhere) = match (&bot.home, state.ledger.home(&bot.id)) {
            (Some(environment), _) => (bot.thread.clone(), Some(Some(environment.clone()))),
            _ if state.is_direct() => (bot.thread.clone(), None),
            (None, Some(machine)) if bot.thread.is_none() && state.ledger.tells_homes(machine) => (None, Some(None)),
            _ => (bot.thread.clone(), None),
        };
        #[cfg(feature = "direct")]
        let past = state.past(&bot.id, folder.clone(), self.setup.chat(&bot.id));
        #[cfg(feature = "direct")]
        let thread = thread.filter(|id| !state.is_direct() || !state.direct.as_ref().is_some_and(|d| d.predates_tools(id)));
        let mut new = Brain::new(client, model, thread, bot.taught.clone(), &bot.name, &bot.job, folder)
            .with_told_rules(bot.told_rules.clone());
        if let Some(environment) = elsewhere {
            new = new.elsewhere(environment);
        }
        #[cfg(feature = "direct")]
        if let Some(past) = past {
            new = new.with_past(past);
        }
        new.use_rules(&bot.rules);
        let new = new.counting(self.counter(&bot.id));
        state.brains.insert(bot.id.clone(), new.clone());
        Ok(new)
    }

    pub(super) fn counter(&self, id: &str) -> Counter {
        let (jobs, id) = (self.later.clone(), id.to_owned());
        Arc::new(move |reader| {
            let (Some(jobs), id) = (jobs.upgrade(), id.clone()) else { return };
            _ = jobs.send(Box::new(move |bots| bots.count(id, reader)));
        })
    }

    fn count(&self, bot: String, reader: Reader) {
        if self.now().view.roster.get(&bot).is_none() {
            return;
        }
        self.change().view.replies.entry(bot).or_default().add(reader, ZonedDateTime::now().date());
        self.save();
    }

    /// Makes a bot that thinks with the same model as `like`. Returns its id, or nothing when there's already one with
    /// that name.
    pub(super) fn make(
        &self, like: &str, name: &str, job: &str, voice: Option<&str>, appearance: Option<Appearance>,
    ) -> Option<String> {
        let name = tidy(name);
        let id = {
            let view = &mut self.change().view;
            if name.is_empty() || view.roster.named(&name).is_some() {
                return None;
            }
            let model = view.roster.get(like).and_then(|bot| bot.model.clone());
            // Ogres and pirates are fun to pick, but not to get by surprise.
            let everyday = view.voices.iter().map(String::as_str).filter(|voice| !voice.contains(' ') && *voice != "Azgorath");
            let bot = view.roster.add(&name, job.trim(), voice, &everyday.collect::<Vec<_>>());
            bot.model = model;
            if let Some(appearance) = appearance {
                bot.choose_appearance(appearance);
            }
            bot.id.clone()
        };
        self.save();
        Some(id)
    }

    /// Returns false when another bot has that name.
    pub(super) fn rename(self: &Rc<Self>, id: &str, name: &str) -> bool {
        let name = tidy(name);
        if name.is_empty() {
            return true;
        }
        if self.now().view.roster.named(&name).is_some_and(|other| other.id != id) {
            return false;
        }
        self.edit(id, |bot| bot.name = name);
        self.shelve(id);
        true
    }

    /// Takes in a bot that someone else made. Returns its id.
    pub(super) fn add_bundle(&self, bundle: BotBundle) -> std::result::Result<String, String> {
        let name = tidy(&bundle.name);
        if name.is_empty() {
            return Err("Bot name cannot be empty.".into());
        }
        if self.now().view.roster.named(&name).is_some() {
            return Err(taken(&name));
        }
        self.check_bundle_skills(&bundle.skills)?;
        let now = Timestamp::now().as_millisecond();
        let voice = Some(bundle.voice.as_str()).filter(|voice| !voice.is_empty());
        let id = {
            let view = &mut self.change().view;
            let everyday = view.voices.iter().map(String::as_str).filter(|voice| !voice.contains(' ') && *voice != "Azgorath");
            let bot = view.roster.add(&name, bundle.job.trim(), voice, &everyday.collect::<Vec<_>>());
            bot.tag = bundle.tag.clone();
            if bundle.model.is_some() {
                bot.model = bundle.model.clone();
            }
            bot.reasoning = bundle.reasoning.clone();
            if let Some(appearance) = bundle.appearance {
                bot.choose_appearance(appearance);
            }
            bot.rules = bundle.into_rules(now);
            bot.rounds = bundle.into_rounds(now);
            bot.id.clone()
        };
        if let Err(error) = self.install_owned_skills(&id, &bundle.skills) {
            self.change().view.roster.remove(&id);
            return Err(error);
        }
        self.save();
        Ok(id)
    }

    pub(super) fn export_bundle(&self, id: &str) -> std::result::Result<String, String> {
        let bot = self.now().view.roster.get(id).cloned().ok_or_else(|| "That bot is gone.".to_owned())?;
        let skills = self.owned_skills(id);
        BotBundle::from_profile(&bot, skills).to_json()
    }

    /// Shows what's in the chats now that are only looked at during a call. Their bots aren't told, so they can't answer.
    pub(super) fn look_again(self: &Rc<Self>) {
        let glances: Vec<_> = self.seats().iter().filter_map(|here| here.own().glance.clone()).collect();
        glances.iter().filter(|glance| !self.is_open(&glance.bot)).for_each(|glance| self.glance_at(&glance.bot));
    }

    fn glance_at(self: &Rc<Self>, id: &str) {
        let Some(bot) = self.now().view.roster.get(id).cloned() else { return };
        let this = self.clone();
        self.spawn(async move {
            let lines = match this.brain_of(&bot) {
                Ok(brain) => {
                    #[cfg(feature = "direct")]
                    this.catch_up(&bot.id).await;
                    this.history(&bot.id, &brain).await
                }
                Err(_) => None,
            };
            let Some(mut lines) = lines else {
                if this.shows(&bot.id) {
                    this.change().chat(&bot.id).lines.get_or_insert_default();
                }
                return;
            };
            {
                let state = &mut *this.change();
                // The bot itself only hears of these once the user talks to it.
                for answer in state.answers.waiting().iter().filter(|answer| answer.to == bot.id) {
                    let text = match answer.heard {
                        Heard::Usage => continue,
                        Heard::Answer => format!("{} answered: “{}”", answer.from, answer.text),
                        Heard::Conversation => format!("{}’s conversation: “{}”", answer.from, answer.text),
                        Heard::Vault | Heard::Question => answer.text.clone(),
                    };
                    state.last_line += 1;
                    lines.push(Line {
                        id: state.last_line,
                        created_at: None,
                        kind: guccibot_core::brain::Kind::Note,
                        text,
                        images: vec![],
                        image_count: 0,
                    });
                }
            }
            this.show_lines(&bot.id, lines);
        });
    }

    /// Shows what was said before, unless the user has started over or opened a chat again meanwhile. Finishes even
    /// when the turn that asked for it is stopped.
    pub(super) async fn recall(self: &Rc<Self>, id: &str, brain: &Brain) {
        let (this, id, brain) = (self.clone(), id.to_string(), brain.clone());
        let (restarts, opened) = (self.restarts_of(&id), Rc::new(()));
        self.state.borrow_mut().chat(&id).opened = opened.clone();
        self.see_through(async move {
            let is_same = || this.now().chats.get(&id).is_some_and(|chat| Rc::ptr_eq(&chat.opened, &opened));
            #[cfg(feature = "direct")]
            this.catch_up(&id).await;
            if !is_same() || this.restarts_of(&id) != restarts {
                return;
            }
            // From the same moment, so a turn that ends while the chat opens can't leave it without the reply.
            let (before, turn) = tokio::join!(this.history(&id, &brain), brain.running());
            if this.restarts_of(&id) != restarts {
                return;
            }
            if let Some(before) = before.filter(|_| is_same()) {
                this.show_lines(&id, before);
            }
            if let Some(turn) = turn {
                this.follow(&id, &brain, turn);
            }
            // A new bot takes a few seconds to start thinking, so begin right away.
            let waking = this.clone();
            let id = id.clone();
            this.spawn(async move {
                if let Err(error @ (Error::Unreachable(_) | Error::Closed(_))) = waking.wake(&id, &brain).await {
                    waking.problem_at(&id, waking.explain(&id, error).to_string());
                }
            });
        })
        .await;
    }

    pub(super) fn delete(self: &Rc<Self>, id: &str) {
        let (bot, other) = {
            let state = self.now();
            let bots = state.view.roster.bots();
            let found = state.view.roster.get(id).zip(bots.iter().find(|bot| bot.id != id));
            let Some((bot, other)) = found else { return };
            (bot.clone(), other.id.clone())
        };
        for here in self.seats_at(id) {
            // No other bot takes over the call.
            here.hang_up();
            here.switch_to(&other);
        }
        // It's still there while the app is starting, and then it can't go.
        if self.is_open(id) {
            return;
        }
        // A bot whose home is another computer is that one's to put away, apart from what it had here before.
        let is_home = self.away(id).is_none();
        let vault = self.setup.vault.clone();
        let deleted = bot.id.clone();
        self.spawn(async move {
            _ = tokio::task::spawn_blocking(move || vault.forget_bot(&deleted)).await;
        });
        let leftovers = if is_home { (vec![], None) } else { self.leftovers(&bot) };
        // Without a thread there's nothing to put away.
        let known = self.now().brains.get(id).cloned().filter(|_| is_home);
        let old = known.or_else(|| bot.thread.as_ref().filter(|_| is_home).and_then(|_| self.brain_of(&bot).ok()));
        let connection = {
            let state = &mut *self.change();
            state.brains.remove(id);
            state.chats.remove(id);
            self.setup.forget_page(id);
            for chat in &bot.archived_chats {
                _ = std::fs::remove_file(self.setup.archive(id, &chat.thread));
            }
            self.setup.forget_reports(id);
            state.answers.remove_all(|answer| answer.to == id);
            state.undelivered.retain(|order| order.to != id);
            #[cfg(feature = "direct")]
            state.forget_mail_of(id);
            state.view.roster.remove(id);
            // When it was deleted on another computer, that one has seen to its team.
            if state.ledger.card(id).is_none_or(|card| card.deleted.is_none()) {
                state.view.roster.drop_empty_team(bot.group.as_deref());
            }
            state.view.question.take_if(|asking| asking.bot == id);
            state.view.replies.remove(id);
            state.skills.forget(id);
            state.view.read(id);
            state.view.icons.retain(|(bot, _)| bot != id);
            #[cfg(feature = "direct")]
            if let Some(kept) = state.kept.remove(id) {
                kept.clear();
            }
            state.connection()
        };
        self.change_all(|own| {
            own.put_through.take_if(|next| next == id);
            own.glance.take_if(|glance| glance.bot == id);
            own.drafts.remove(id);
        });
        self.pictures.icons.lock().unwrap().remove(id);
        _ = std::fs::remove_file(self.setup.icon(id));
        if let Err(error) = std::fs::remove_file(self.setup.folder(id).join("notes.json"))
            && error.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("GucciBot couldn't remove notes for {id}: {error}");
        }
        self.save();
        let (this, id) = (self.clone(), id.to_string());
        self.spawn(async move {
            #[cfg(not(test))]
            if let Err(error) = crate::notion::forget(&id).await {
                this.problem_everywhere(error);
            }
            if let Some(old) = old {
                old.forget_conversation().await;
            }
            #[cfg(feature = "direct")]
            {
                let direct = this.now().direct.clone();
                if let Some(direct) = direct {
                    direct.put_away(&this.setup.folder(&id));
                }
            }
            let _turn = this.shelf.lock().await;
            let folder = this.setup.folder(&id);
            let Some(connection) = connection else { return };
            if !is_home {
                _ = put_away(&connection, leftovers).await;
            } else if folder != this.setup.folder(super::FIRST_ID) {
                _ = Shelf::new(connection, "", GROUP_NAME).put_away(&folder).await;
            }
        });
    }

    pub(super) fn notes_of(&self, id: &str) -> Vec<Note> {
        match Notebook::in_folder(&self.setup.folder(id)).list() {
            Ok(notes) => notes,
            Err(error) => {
                log::warn!("GucciBot couldn't read notes for {id}: {error}");
                vec![]
            }
        }
    }

    /// Has the bot read its instructions again, now with another job.
    pub(super) fn change_job(self: &Rc<Self>, id: &str, job: &str) {
        let job = job.trim().to_string();
        let Some(bot) = self.now().view.roster.get(id).filter(|bot| bot.job != job).cloned() else { return };
        self.edit(id, |bot| bot.job = job.clone());
        let brain = self.now().brain(id).cloned();
        let Some((here, brain)) = self.host(id).filter(|here| here.phase().is_open()).zip(brain) else {
            // It hears about it the next time the user talks to it.
            if let Some(brain) = self.now().brains.get(id) {
                brain.change_job(&job, false);
            }
            return;
        };
        here.interrupt();
        here.works(id, Work::Loading(format!("Telling {}…", bot.name)));
        brain.change_job(&job, false);
        here.start_turn(id, async move |this| {
            this.wake(&bot.id, &brain).await?;
            this.finish(&bot.id);
            Ok(())
        });
    }

    /// The device to do something at in this bot's chat that nobody asked for: the one its turn is for, or else any.
    pub(super) fn host(self: &Rc<Self>, bot: &str) -> Option<Here> {
        let seats = self.seats_at(bot);
        let asker = self.now().chats.get(bot).and_then(|chat| chat.turn.as_ref()).map(|turn| turn.seat.clone());
        let found = seats.iter().find(|here| asker.as_ref().is_some_and(|asker| here.is(asker))).cloned();
        found.or_else(|| seats.into_iter().next())
    }

    // MARK: Icons

    pub(super) fn set_icon(self: &Rc<Self>, new: Option<Vec<u8>>, id: &str) {
        if self.now().view.roster.get(id).is_none() {
            return;
        }
        let file = self.setup.icon(id);
        if let Some(new) = &new {
            if let Err(error) = write_whole(&file, new) {
                return self.problem_everywhere(error.to_string());
            }
        } else {
            _ = std::fs::remove_file(file);
        }
        self.change().view.icons.retain(|(bot, _)| bot != id);
        self.pictures.icons.lock().unwrap().remove(id);
        if let Some(new) = new {
            self.change().view.icons.push((id.into(), icon::mark(&new).into()));
            self.pictures.icons.lock().unwrap().insert(id.into(), new.into());
        }
        self.save();
        self.shelve(id);
    }

    // MARK: T3 Code

    pub(super) fn shelve_all(self: &Rc<Self>) {
        let ids: Vec<_> = self.now().view.roster.bots().iter().map(|bot| bot.id.clone()).collect();
        ids.iter().for_each(|id| self.shelve(id));
    }

    /// Shows the bot in T3 Code under its own name and face, in the group with the others. It's only for looks,
    /// so when it fails it waits until the next time.
    pub(super) fn shelve(self: &Rc<Self>, id: &str) {
        if self.now().is_direct() {
            return;
        }
        // Where its conversation is, its home computer shows it.
        let thread = self.now().view.roster.get(id).filter(|bot| bot.home.is_none()).and_then(|bot| bot.thread.clone());
        let Some((connection, thread)) = self.now().connection().zip(thread) else { return };
        let (this, id) = (self.clone(), id.to_string());
        self.spawn(async move {
            let _turn = this.shelf.lock().await;
            if let Err(error) = this.tidy_up(&id, connection, &thread).await {
                this.state.borrow_mut().looks.remove(&id);
                log::warn!("GucciBot couldn't tidy up a bot in T3 Code: {error}");
            }
        });
    }

    async fn tidy_up(&self, id: &str, connection: T3Connection, thread: &str) -> Result<()> {
        // It may have moved to its home computer while this waited, and then its thread here was put away.
        let bot = self.now().view.roster.get(id).cloned();
        let Some(bot) = bot.filter(|bot| bot.home.is_none() && bot.thread.as_deref() == Some(thread)) else { return Ok(()) };
        let known = self.now().group.clone();
        let group = known.unwrap_or_else(|| {
            let new = Uuid::new_v4().to_string();
            self.state.borrow_mut().group = Some(new.clone());
            self.save();
            new
        });
        let shelf = Shelf::new(connection, &group, GROUP_NAME);
        if bot.placed.as_deref() != Some(thread) {
            shelf.place(thread).await?;
            self.edit(id, |bot| bot.placed = Some(thread.into()));
        }
        // Drawing the face is quick, but not worth doing after every reply.
        let icon = self.pictures.icons.lock().unwrap().get(id).cloned();
        let face = Icon::for_bot(&bot, icon.as_deref().map(icon::mark).map(u64::from));
        let look = format!("{thread} {} {face:?}", bot.name);
        if self.state.borrow_mut().looks.insert(id.into(), look.clone()) == Some(look) {
            return Ok(());
        }
        let folder = self.setup.folder(id);
        let (drawn, place) = (bot.clone(), folder.clone());
        let face = elsewhere(move || icon::save_face(&drawn, icon.as_deref(), &place)).await?;
        let shown = format!("{thread} {} {face}", bot.name);
        if bot.shown.as_ref() == Some(&shown) {
            return Ok(());
        }
        shelf.label(&folder, &bot.name, &face).await?;
        shelf.rename(thread, &bot.name).await?;
        self.edit(id, |bot| bot.shown = Some(shown));
        Ok(())
    }

    /// Puts threads the bots just started with the rest of their project. Only looks a little way back, so the
    /// user can put them somewhere else later.
    pub(super) fn file_work(self: &Rc<Self>) {
        let found = self.now().connection().zip(self.now().group.clone());
        let Some((connection, group)) = found else { return };
        let names: Vec<_> = self.now().view.roster.bots().iter().map(|bot| bot.name.clone()).collect();
        let this = self.clone();
        self.spawn(async move {
            let _turn = this.shelf.lock().await;
            let now = Timestamp::now();
            let since = this.now().filed_until.max(now - SignedDuration::from_mins(15));
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            match Shelf::new(connection, &group, GROUP_NAME).file_work(since, &names).await {
                Ok(()) => this.state.borrow_mut().filed_until = now,
                Err(error) => log::warn!("GucciBot couldn't file a new thread in T3 Code: {error}"),
            }
        });
    }

    /// Remembers that this bot started a thread, when it did so in the turn that began then, and says so in its title.
    /// Not a thread the user made, or one from before, which a bot may be asked to watch too.
    pub(super) fn sign(self: &Rc<Self>, thread: &ThreadRef, found: &ThreadState, owner: &str, bot: &str, began: Timestamp) {
        let made = found.created_at.as_ref().and_then(|at| at.parse::<Timestamp>().ok());
        let is_new = made.is_some_and(|made| began.duration_since(made) <= CLOCKS);
        let is_known = self.now().labels.iter().any(|label| label.thread == *thread);
        if found.created_by.as_deref() != Some("agent") || !is_new || is_known {
            return;
        }
        let new = Label { thread: thread.clone(), bot: bot.into(), owner: Some(owner.into()) };
        {
            let labels = &mut self.state.borrow_mut().labels;
            labels.push(new.clone());
            labels.drain(..labels.len().saturating_sub(MOST_LABELS));
        }
        self.save();
        self.label(vec![new]);
    }

    /// Puts the labels of these threads on their titles. Like `shelve`, it's only for looks.
    pub(super) fn label(self: &Rc<Self>, labels: Vec<Label>) {
        let Some(connection) = self.now().connection().filter(|_| !labels.is_empty()) else { return };
        let this = self.clone();
        self.spawn(async move {
            let _turn = this.shelf.lock().await;
            let shelf = Shelf::new(connection, "", GROUP_NAME);
            for Label { thread, bot, .. } in labels {
                let title = |title: &str| label::put_on(title, &bot, &this.now().labels_known());
                if let Err(error) = shelf.retitle(&thread, title).await {
                    log::warn!("GucciBot couldn't label a thread in T3 Code: {error}");
                }
            }
        });
    }

    // MARK: Other computers

    /// What the user calls the computer a bot's conversation is on, when that's another one: where it moved, or
    /// where it will as soon as that computer has a thread for it. A bot whose home doesn't tell of its
    /// conversations stays here.
    pub(super) fn away(&self, bot: &str) -> Option<String> {
        let state = self.now();
        if state.is_direct() {
            return None;
        }
        let here = state.view.roster.get(bot);
        let machine = state.ledger.home(bot).filter(|_| !state.ledger.may_claim(here));
        let has_moved = here.is_some_and(|bot| bot.home.is_some());
        let is_away = has_moved || machine.is_some_and(|machine| state.ledger.tells_homes(machine));
        is_away.then(|| machine.and_then(|machine| state.ledger.label(machine)).unwrap_or("another computer").into())
    }

    /// Puts trouble with a bot's home computer in plain words.
    pub(super) fn explain(&self, bot: &str, error: Error) -> Error {
        let (name, has_moved) = match self.now().view.roster.get(bot) {
            Some(bot) => (bot.name.clone(), bot.home.is_some()),
            None => ("This bot".into(), false),
        };
        let home = || self.away(bot).unwrap_or("another computer".into());
        match error {
            Error::Unreachable(_) => {
                Error::Unreachable(format!("{name} lives on {home}, which isn't reachable right now.", home = home()))
            }
            Error::Closed(_) => {
                // Its new conversation, if there is one, comes with the next look at the other computers.
                self.sync_wanted.notify_one();
                Error::Closed(if has_moved {
                    format!("{name}'s conversation on {home} was closed. I'll pick up the new one in a moment.", home = home())
                } else {
                    format!("{name}'s conversation is on {home}. I'll pick it up in a moment.", home = home())
                })
            }
            error => error,
        }
    }

    /// What GucciBot made here for a bot before it knew its conversation is on another computer: its threads, and
    /// the project of its folder. Nothing else, as the rest isn't GucciBot's.
    pub(super) fn leftovers(&self, bot: &Profile) -> (Vec<String>, Option<PathBuf>) {
        if bot.home.is_some() {
            return (vec![], None);
        }
        let mut threads: Vec<String> = [&bot.thread, &bot.placed].into_iter().flatten().cloned().collect();
        threads.dedup();
        // The first bot's folder is the brain that's every computer's own.
        let has_project = bot.id != super::FIRST_ID && (!threads.is_empty() || bot.shown.is_some());
        (threads, has_project.then(|| self.setup.folder(&bot.id)))
    }

    // MARK: Threads

    pub(super) fn watch_threads(&self, brain: Brain) {
        if self.now().watcher.is_some() {
            return;
        }
        let saved = self.now().watches.as_ref().map(|watches| watches.to_string());
        let (eyes, later) = (brain.clone(), self.later.clone());
        let heard = self.later.clone();
        let watcher = Watcher::new(
            saved.as_deref().map(str::as_bytes),
            Arc::new(move |thread: ThreadRef| {
                let eyes = eyes.clone();
                Box::pin(async move { eyes.look(&thread).await })
            }),
            Arc::new(move |watches| {
                let Some(jobs) = later.upgrade() else { return };
                _ = jobs.send(Box::new(move |bots| {
                    bots.state.borrow_mut().watches = serde_json::from_slice(&watches).ok();
                    bots.save();
                }));
            }),
            Arc::new(move |news| {
                if let Some(jobs) = heard.upgrade() {
                    _ = jobs.send(Box::new(move |bots| {
                        bots.state.borrow_mut().news.add(news);
                        bots.save();
                        bots.pass_on_news();
                        bots.speak_up_when_quiet();
                    }));
                }
                Box::pin(std::future::ready(()))
            }),
        );
        watcher.start();
        self.state.borrow_mut().watcher = Some((watcher, brain));
    }

    pub(super) fn keep_an_eye_on(&self, owner: &str, thread: ThreadRef) {
        if let Some((watcher, _)) = &self.now().watcher {
            watcher.add_for(thread, Some(owner.into()));
        }
    }
}

impl Here {
    pub(super) fn say_taken(&self, name: &str) {
        if !tidy(name).is_empty() {
            self.problem(taken(name));
        }
    }

    pub(super) fn install_bundle(&self, bundle: BotBundle) -> std::result::Result<String, String> {
        let id = self.add_bundle(bundle)?;
        self.open_chat(&id);
        Ok(id)
    }

    pub(super) fn copy_bundle(&self, id: &str) {
        if let Err(error) = self.export_bundle(id).and_then(|text| (self.device().senses.copy)(text)) {
            self.problem(error);
        }
    }

    /// Shows a bot's chat. During a call that's all it does, and the user goes on talking to the bot on the line.
    pub(super) fn open_chat(&self, id: &str) {
        if !self.own().is_hands_free {
            return self.switch_to(id);
        }
        let Some(bot) = self.now().view.roster.get(id).cloned() else { return };
        if self.own().shown() == id {
            return;
        }
        let is_open = self.shows(id);
        {
            let own = &mut *self.change_own();
            own.glance = (own.current != id).then(|| Glance { bot: id.into(), lines: None });
        }
        self.close_chats();
        {
            let state = &mut *self.change();
            if !is_open {
                state.chat(id).lines = state.saved_lines(&self.setup, &bot);
            }
            state.view.read(id);
        }
        self.try_news_again(id);
        self.pass_on_news();
        self.save();
        self.look_again();
    }

    /// Puts the user through to another bot, along with the call if there is one. It stays quiet: the window shows
    /// who they've got.
    pub(super) fn switch_to(&self, id: &str) {
        let current = self.current();
        {
            let state = self.now();
            let is_ready = state.is_up() || state.brain(&current).is_some();
            if !is_ready || id == current || state.view.roster.get(id).is_none() {
                return;
            }
        }
        self.let_go();
        // Another device may have this chat open, and then there's nothing to read.
        let is_open = self.now().brain(id).is_some();
        let brain = self.choose(id);
        if is_open { self.settle() } else { self.read_chat(brain) }
    }

    /// Opens the chat that this device had the last time.
    pub(super) fn open(&self) {
        let bot = self.bot();
        if self.now().brain(&bot.id).is_none() {
            self.show_saved(&bot);
            let brain = self.brain_of(&bot);
            if let Ok(brain) = &brain {
                self.change().chat(&bot.id).brain = Some(brain.clone());
            }
            self.read_chat(brain);
        }
    }

    fn read_chat(&self, brain: Result<Brain>) {
        let bot = self.current();
        self.works(&bot, Work::Opening);
        self.start_turn(&bot.clone(), async move |this| {
            this.recall(&bot, &brain?).await;
            this.finish(&bot);
            Ok(())
        });
    }

    /// Makes this the bot that the user talks to here. All at once, so the name, draft and conversation always belong
    /// together. The conversation itself comes with `recall`, unless another device has the chat open.
    pub(super) fn choose(&self, id: &str) -> Result<Brain> {
        let next = self.now().view.roster.get(id).cloned().ok_or_else(|| Error::new("That bot is gone."))?;
        let brain = self.brain_of(&next)?;
        let old = self.current();
        if self.others_at(&old).is_empty() {
            self.call_off(&old, "The user moved on to another bot.");
            #[cfg(feature = "direct")]
            self.change().view.notion.take_if(|proposal| proposal.bot == old);
        }
        self.change_own().turn_to(id);
        self.close_chats();
        self.try_news_again(id);
        self.change().view.read(id);
        self.tune();
        self.show_saved(&next);
        self.change().chat(id).brain = Some(brain.clone());
        self.save();
        Ok(brain)
    }

    /// Shows the last page of a chat as this computer kept it, until the rest is there.
    pub(super) fn show_saved(&self, bot: &Profile) {
        let state = &mut *self.change();
        if state.chat(&bot.id).lines.is_none() {
            state.chat(&bot.id).lines = Some(state.saved_lines(&self.setup, bot).unwrap_or_default());
        }
    }

    pub(super) fn remove_note(&self, id: &str, note: &str) {
        if let Err(error) = Notebook::in_folder(&self.setup.folder(id)).remove(note) {
            self.problem(error.to_string());
        }
    }

    pub(super) fn new_conversation(&self) {
        // They'd lose the one they're talking in while they look at another.
        let id = self.current();
        let Some(brain) = self.now().brain(&id).cloned().filter(|_| self.own().glance.is_none()) else { return };
        if let Some(home) = self.away(&id) {
            let name = self.bot().name;
            return self.problem(format!("{name}'s conversation lives on {home}, so start a new one there."));
        }
        self.set_asked(&id, None);
        // Another device may have asked for what the bot does now.
        self.host(&id).iter().chain([self]).for_each(Here::interrupt);
        {
            let own = &mut *self.change_own();
            (own.contact, own.problem, own.put_through) = (None, None, None);
        }
        self.works(&id, Work::Loading("Starting a new conversation…".into()));
        {
            let state = &mut *self.change();
            // Nothing of the old conversation belongs in the new one.
            let chat = state.chat(&id);
            let work = chat.work.take();
            chat.close();
            (chat.brain, chat.lines, chat.work) = (Some(brain.clone()), Some(vec![]), work);
            self.setup.forget_page(&id);
            *state.restarts.entry(id.clone()).or_default() += 1;
            state.forget_progress(&id);
            state.view.question.take_if(|asking| asking.bot == id);
            state.answers.remove_all(|answer| answer.to == id);
            state.undelivered.retain(|order| order.to != id);
            #[cfg(feature = "direct")]
            {
                state.forget_mail_talk(&id);
                state.view.notion.take_if(|proposal| proposal.bot == id);
            }
        }
        #[cfg(feature = "direct")]
        {
            if let Some(direct) = self.now().direct.clone() {
                direct.put_away(&self.setup.folder(&id));
            }
            self.start_over(&id);
        }
        #[cfg(not(feature = "direct"))]
        self.save();
        self.start_turn(&id.clone(), async move |this| {
            let (bots, bot) = (this.clone(), id.clone());
            let start = async move {
                brain.forget_conversation().await;
                bots.wake(&bot, &brain).await
            };
            this.see_through(start).await?;
            this.finish(&id);
            Ok(())
        });
    }

    pub(super) fn choose_icon(&self, bot: String, picture: Vec<u8>, done: oneshot::Sender<std::result::Result<(), String>>) {
        let this = self.clone();
        self.spawn(async move {
            let icon = elsewhere(move || icon::make(&picture)).await;
            let set = icon.map(|icon| this.set_icon(Some(icon), &bot));
            _ = done.send(set.map_err(|error| error.to_string()));
        });
    }
}
