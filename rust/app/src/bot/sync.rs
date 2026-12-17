//! The same bots on all the user's computers. See `t3bot_core::sync` for how.

use std::{collections::HashMap, rc::Rc, time::Duration};

use jiff::Timestamp;
use t3bot_core::{
    Result,
    roster::Profile,
    sync::{Page, Post, Step},
};
use tokio::time::sleep;

use super::{Bots, elsewhere, icon};

impl Bots {
    /// Writes down what the user changed here since the last time, and has the others hear of it soon.
    pub(super) fn observe(&self) {
        let state = &mut *self.state.borrow_mut();
        let pictures: HashMap<_, _> = state.view.icons.iter().cloned().collect();
        if state.ledger.observe(&state.view.roster, &pictures, Timestamp::now().as_millisecond()) {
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
        let Some(connection) = self.now().connection() else { return };
        let post = Post::new(connection, &self.setup.support.join("sync"));
        match post.gather().await {
            Ok(pages) => self.take_in(&pages),
            Err(error) => eprintln!("T3Bot couldn't look at the bots on the other computers: {error}"),
        }
        if let Err(error) = self.share(&post).await {
            eprintln!("T3Bot couldn't tell the other computers about its bots: {error}");
        }
    }

    /// Makes the bots here what the other computers say, where they changed later.
    fn take_in(self: &Rc<Self>, pages: &[Page]) {
        // What changed here goes first, or it would look like it's being undone.
        self.save();
        let steps = {
            let state = &mut *self.state.borrow_mut();
            let machine = state.ledger.machine.clone();
            for page in pages.iter().filter(|page| page.machine != machine) {
                state.ledger.merge(page);
            }
            state.ledger.plan(&state.view.roster)
        };
        if steps.is_empty() {
            return;
        }
        let mut deletions = vec![];
        for step in steps {
            match step {
                Step::Add(bot) => self.change().view.roster.adopt(bot),
                Step::Change(bot) => self.take_change(bot),
                Step::Wear { bot, picture } => self.wear(&bot, picture, pages),
                Step::Delete(id) => deletions.push(id),
            }
        }
        self.save();
        // Deleting saves as well, and by now nothing else is left to do that could look like a change made here.
        for id in deletions {
            self.delete(&id);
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
        if before.voice != bot.voice
            && bot.id == self.now().current()
            && let Ok(mouth) = &self.now().mouth
        {
            mouth.set_voice(&bot.voice);
        }
        if before.name != bot.name || before.color != bot.color {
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
            (state.ledger.page(), own)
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
                eprintln!("T3Bot couldn't hand on the bots' icons: {error}");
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
