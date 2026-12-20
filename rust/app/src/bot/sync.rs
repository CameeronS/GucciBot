//! The same bots on all the user's computers. See `guccibot_core::sync` for how.

use std::{collections::HashMap, rc::Rc, time::Duration};

use guccibot_core::{
    Result,
    connection::T3Connection,
    orders::ThreadRef,
    roster::Profile,
    sync::{Page, Post, Step},
};
use jiff::Timestamp;
use tokio::time::sleep;

use super::{Bots, bots::put_away, elsewhere, icon};

impl Bots {
    /// Writes down what the user changed here since the last time, and has the others hear of it soon.
    pub(super) fn observe(&self) {
        let state = &mut *self.state.borrow_mut();
        let pictures: HashMap<_, _> = state.view.icons.iter().cloned().collect();
        let is_changed = state.ledger.observe(&state.view.roster, &pictures, Timestamp::now().as_millisecond());
        // A new thread for a bot this computer is home to: the others talk to it there from now on.
        let conversations = state.ledger.conversations(&state.view.roster);
        if is_changed || conversations != state.conversations {
            state.conversations = conversations;
            self.sync_wanted.notify_one();
        }
    }

    /// Looks at the other computers now and then, and right after anything changed here. Without the direct
    /// connection there's no way to reach them, so it waits for that.
    pub(super) fn keep_in_sync(self: &Rc<Self>) {
        if std::mem::replace(&mut self.state.borrow_mut().keeps_in_sync, true) {
            return;
        }
        let this = self.clone();
        self.spawn(async move {
            loop {
                this.sync().await;
                tokio::select! {
                    () = this.sync_wanted.notified() => {
                        // Several changes in a row go out together.
                        sleep(this.setup.sync_every / 60).await;
                    }
                    () = sleep(this.setup.sync_every) => {}
                }
            }
        });
    }

    async fn sync(self: &Rc<Self>) {
        if self.now().is_direct() {
            return;
        }
        let Some(connection) = self.now().connection() else { return };
        self.claim_first(&connection).await;
        let post = Post::new(connection.clone(), &self.setup.support.join("sync"));
        match post.gather().await {
            Ok(pages) => {
                for step in self.take_in(&pages) {
                    self.move_bot(&connection, step).await;
                }
                if !pages.is_empty() {
                    self.start_conversations().await;
                }
            }
            Err(error) => log::warn!("GucciBot couldn't look at the bots on the other computers: {error}"),
        }
        if let Err(error) = self.share(&post).await {
            log::warn!("GucciBot couldn't tell the other computers about its bots: {error}");
        }
    }

    /// Claims the first bot's home with the age of its thread here, once. See `Ledger::claim`. When the thread
    /// can't be read now, it's tried again the next time, and the first bot stays here meanwhile.
    async fn claim_first(&self, connection: &T3Connection) {
        let thread = {
            let state = self.now();
            let first = state.view.roster.get(super::FIRST_ID).filter(|bot| state.ledger.may_claim(Some(bot)));
            first.and_then(|bot| bot.thread.clone())
        };
        let Some(thread) = thread else { return };
        let found = connection.show(&thread, 1, None).await;
        let Some(since) = found.ok().and_then(|found| found.thread.created_at) else { return };
        if self.state.borrow_mut().ledger.claim(&since) {
            self.save();
        }
    }

    /// Makes the bots here what the other computers say, where they changed later. Returns the bots that have to
    /// talk somewhere else from now on, which takes T3 Code.
    fn take_in(self: &Rc<Self>, pages: &[Page]) -> Vec<Step> {
        // What changed here goes first, or it would look like it's being undone.
        self.save();
        let steps = {
            let state = &mut *self.state.borrow_mut();
            let machine = state.ledger.machine.clone();
            let others = || pages.iter().filter(|page| page.machine != machine);
            state.ledger.forget_replaced(others());
            for page in others() {
                state.ledger.merge(page);
            }
            state.ledger.plan(&state.view.roster)
        };
        if steps.is_empty() {
            return vec![];
        }
        let (mut wears, mut deletions, mut moves) = (vec![], vec![], vec![]);
        for step in steps {
            match step {
                Step::Group(groups) => self.change().view.roster.adopt_groups(groups),
                Step::Add(bot) => self.change().view.roster.adopt(bot),
                Step::Change(bot) => self.take_change(bot),
                Step::Wear { bot, picture } => wears.push((bot, picture)),
                Step::Delete(id) => deletions.push(id),
                step @ (Step::Move { .. } | Step::Return(_)) => moves.push(step),
            }
        }
        self.save();
        // These save as well, and by now nothing else is left to do that could look like a change made here.
        for (bot, picture) in wears {
            self.wear(&bot, picture, pages);
        }
        for id in deletions {
            self.delete(&id);
        }
        moves
    }

    /// Has a bot talk in its home computer's thread, or in one of its own here again.
    async fn move_bot(self: &Rc<Self>, connection: &T3Connection, step: Step) {
        let (id, thread, taught) = match step {
            Step::Move { bot, thread, taught } => (bot, Some(thread), taught),
            Step::Return(bot) => (bot, None, None),
            _ => return,
        };
        let Some(before) = self.now().view.roster.get(&id).cloned() else { return };
        // What it had here would be a second conversation. When that can't be put away now, it's tried again
        // the next time, and the bot talks where it did until then.
        let leftovers = self.leftovers(&before);
        if !leftovers.0.is_empty() || leftovers.1.is_some() {
            let _turn = self.shelf.lock().await;
            if let Err(error) = put_away(connection, leftovers).await {
                return log::warn!("GucciBot couldn't put away a bot's old conversation: {error}");
            }
        }
        let ThreadRef { id: thread, environment } = thread.unwrap_or(ThreadRef { id: String::new(), environment: None });
        if id == super::FIRST_ID && environment.is_some() {
            self.state.borrow_mut().ledger.give_up_first();
        }
        self.edit(&id, |bot| {
            (bot.thread, bot.home, bot.taught) = (Some(thread).filter(|it| !it.is_empty()), environment, taught);
            (bot.placed, bot.shown) = (None, None);
        });
        // Its brain thinks somewhere else now.
        let bot = {
            let state = &mut *self.change();
            state.brains.remove(&id);
            state.pages.remove(&id);
            self.setup.forget_page(&id);
            state.looks.remove(&id);
            let is_current = state.current() == id && state.brain.is_some();
            state.view.roster.get(&id).cloned().filter(|_| is_current)
        };
        let Some(bot) = bot else { return };
        let Ok(brain) = self.brain_of(&bot) else { return };
        self.change().brain = Some(brain.clone());
        // A reply under way finishes with the old one. Otherwise the user sees the conversation it moved to.
        if self.is_quiet() {
            let this = self.clone();
            self.spawn(async move { this.recall(&id, &brain).await });
        }
    }

    /// Starts a thread for each bot this computer is home to that has none yet, so the others have somewhere to
    /// talk to it.
    async fn start_conversations(self: &Rc<Self>) {
        let waiting: Vec<Profile> = {
            let state = self.now();
            let bots = state.view.roster.bots().iter().filter(|bot| bot.thread.is_none() && bot.home.is_none());
            bots.filter(|bot| state.ledger.home(&bot.id).is_none()).cloned().collect()
        };
        for bot in waiting {
            let Ok(brain) = self.brain_of(&bot) else { continue };
            if let Err(error) = self.wake(&bot.id, &brain).await {
                log::warn!("GucciBot couldn't start a conversation for a bot: {error}");
            }
        }
    }

    fn take_change(self: &Rc<Self>, bot: Profile) {
        let Some(before) = self.now().view.roster.get(&bot.id).cloned() else { return };
        if let Some(here) = self.change().view.roster.get_mut(&bot.id) {
            *here = bot.clone();
        }
        // It hears about it the next time the user talks to it, without cutting anybody off.
        if before.job != bot.job
            && let Some(brain) = self.now().brains.get(&bot.id)
        {
            brain.change_job(&bot.job, false);
        }
        if before.rules != bot.rules {
            self.follow_rules(&bot.id);
        }
        if bot.id == self.now().current() {
            self.now().tune();
        }
        if before.name != bot.name || before.appearance() != bot.appearance() {
            self.shelve(&bot.id);
        }
    }

    /// Puts on the picture another computer handed on, once one has it. None is the bot's own face.
    fn wear(self: &Rc<Self>, bot: &str, picture: Option<String>, pages: &[Page]) {
        // Written down first, as putting it on saves, and it mustn't look like the user chose it here.
        let Some(name) = picture else {
            self.state.borrow_mut().ledger.worn.remove(bot);
            return self.set_icon(None, bot);
        };
        let found = pages.iter().find_map(|page| page.pictures.get(&name));
        let Some(png) = found.filter(|png| image::load_from_memory(png).is_ok()).cloned() else { return };
        let file = u64::from(icon::mark(&png));
        let before = self.state.borrow_mut().ledger.worn.get(bot).cloned();
        self.state.borrow_mut().ledger.wear(bot, file, name);
        self.set_icon(Some(png), bot);
        let state = &mut *self.state.borrow_mut();
        if !state.view.icons.contains(&(bot.into(), file)) {
            // It couldn't be saved. Next time, then.
            match before {
                Some(before) => state.ledger.worn.insert(bot.into(), before),
                None => state.ledger.worn.remove(bot),
            };
        }
    }

    /// Tells the others what this computer knows, unless it already did.
    async fn share(self: &Rc<Self>, post: &Post) -> Result<()> {
        let (mut page, own) = {
            let state = self.now();
            let own: Vec<_> =
                state.ledger.own_pictures().into_iter().map(|(bot, name)| (bot.to_string(), name.to_string())).collect();
            let mut page = state.ledger.page();
            page.conversations = Some(state.ledger.conversations(&state.view.roster));
            (page, own)
        };
        for (bot, name) in own {
            let known = self.now().small_pictures.get(&name).cloned();
            let png = match known {
                Some(png) => png,
                None => {
                    let Some(icon) = self.shown.icons.lock().unwrap().get(&bot).cloned() else { continue };
                    let Some(png) = elsewhere(move || icon::small(&icon)).await else { continue };
                    self.state.borrow_mut().small_pictures.insert(name.clone(), png.clone());
                    png
                }
            };
            page.pictures.insert(name, png);
        }
        let told = format!("{}{:?}", serde_json::to_string(&page).unwrap_or_default(), page.pictures.keys().collect::<Vec<_>>());
        if self.now().told.as_ref() == Some(&told) {
            return Ok(());
        }
        let result = match post.publish(&page).await {
            // T3 Code may not take that much. The bots matter more than their looks.
            Err(error) if !page.pictures.is_empty() => {
                log::warn!("GucciBot couldn't hand on the bots' icons: {error}");
                page.pictures.clear();
                post.publish(&page).await
            }
            result => result,
        };
        if result.is_ok() {
            self.state.borrow_mut().told = Some(told);
        }
        result
    }
}

/// How long the app waits between looks at the other computers when nothing changes here.
pub const EVERY: Duration = Duration::from_secs(120);
