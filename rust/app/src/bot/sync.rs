//! The same bots on all the user's computers. See `guccibot_core::sync` for how.

use std::{
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use futures_util::StreamExt;
use guccibot_core::{
    Error, Result,
    connection::T3Connection,
    environments::{Auth, ConnectClient, Environment, PairRequest, RemoteEvent, Trouble, sha256_hex},
    orders::ThreadRef,
    remote::RemoteClient,
    roster::Profile,
    sync::{Page, Post, RemoteSyncTransport, Step, SyncTransport},
};
use jiff::Timestamp;
use tokio::{sync::oneshot, time::sleep};
use uuid::Uuid;

use super::{Bot, Bots, bots::put_away, elsewhere, icon};

const FAST_DEBOUNCE: Duration = Duration::from_millis(150);
const SSE_RECONNECT_ONLINE: Duration = Duration::from_secs(3);
const SSE_RECONNECT_OFFLINE: Duration = Duration::from_secs(5);

impl Bot {
    /// Links another computer and returns its name, or says why it couldn't.
    pub(crate) async fn link_environment(
        &self, name: String, url: String, secret: String, code: String,
    ) -> std::result::Result<String, String> {
        let (done, linked) = oneshot::channel();
        self.run(move |bots| {
            let this = bots.clone();
            bots.spawn(async move {
                _ = done.send(this.link_environment(name.trim(), url.trim(), secret.trim(), code.trim()).await);
            });
        });
        let linked = linked.await.map_err(|_| "GucciBot isn’t ready yet.")?;
        linked.map_err(|error| error.to_string())
    }
}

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

    /// Looks at the other computers now and then, and right after anything changed here.
    pub(super) fn keep_in_sync(self: &Rc<Self>) {
        if std::mem::replace(&mut self.state.borrow_mut().keeps_in_sync, true) {
            return;
        }
        self.ensure_env_listeners();
        let this = self.clone();
        self.spawn(async move {
            loop {
                this.sync().await;
                tokio::select! {
                    () = this.sync_wanted.notified() => {
                        // Several changes in a row go out together, while still pushing almost immediately.
                        sleep(FAST_DEBOUNCE.min(this.setup.sync_every)).await;
                    }
                    () = sleep(this.setup.sync_every) => {}
                }
            }
        });
    }

    fn connect_server(&self) -> Option<String> {
        self.now().connect_url.clone().filter(|url| !url.trim().is_empty())
    }

    /// What a Connect server gets to know about this computer.
    fn pair_request(&self, secret: &str) -> PairRequest {
        PairRequest {
            environment_id: self.now().ledger.machine.clone(),
            name: local_machine_name(),
            tunnel_url: String::new(),
            secret_hash: sha256_hex(secret.as_bytes()),
            secret: None,
            runners: self.local_runners(),
        }
    }

    pub(super) fn create_pairing_code(self: &Rc<Self>) {
        let Some(connect_url) = self.connect_server() else {
            // Nobody could look up a code that's only known here.
            let view = &mut self.change().view;
            view.pairing = None;
            view.problem = Some("Codes need a Connect server. Enter its address first, then try again.".into());
            return;
        };
        let secret = Uuid::new_v4().to_string();
        let request = self.pair_request(&secret);
        let this = self.clone();
        self.spawn(async move {
            let client = ConnectClient::new(connect_url, Auth::new(request.environment_id.clone(), secret));
            let created = client.create_pair(&request).await;
            let view = &mut this.change().view;
            match created {
                Ok(pair) => (view.pairing, view.problem) = (Some(pair), None),
                Err(error) => view.problem = Some(error.to_string()),
            }
        });
    }

    /// Links a computer with a code, or else by its address. Returns its name.
    async fn link_environment(self: &Rc<Self>, name: &str, url: &str, secret: &str, code: &str) -> Result<String> {
        let mut env =
            if code.is_empty() { self.computer_at(url, secret).await? } else { self.computer_with(code, secret).await? };
        if !name.is_empty() {
            env.name = name.into();
        }
        let name = env.name.clone();
        self.keep_environment(env);
        Ok(name)
    }

    /// The computer that made this code. The code is used up by then, so it's linked even when it can't be reached now.
    async fn computer_with(&self, code: &str, secret: &str) -> Result<Environment> {
        let Some(connect_url) = self.connect_server() else {
            return Err(Error::new("Codes need a Connect server. Enter its address first, or link with an address and secret."));
        };
        let shared = if secret.is_empty() { Uuid::new_v4().to_string() } else { secret.into() };
        let request = self.pair_request(&shared);
        let client = ConnectClient::new(connect_url, Auth::new(request.environment_id.clone(), shared));
        let peer = client.claim_pair(code, &request).await?;
        let secret = peer.secret.filter(|given| !given.is_empty()).unwrap_or_else(|| secret.into());
        if secret.is_empty() || peer.tunnel_url.trim().is_empty() {
            // The app itself can't be reached from other computers, only guccibot-node can.
            return Err(Error::new(format!(
                "That code doesn't say how to reach {}. Run guccibot-node there and use the code it gives you.",
                peer.name
            )));
        }
        Ok(Environment {
            id: peer.environment_id,
            name: peer.name,
            url: peer.tunnel_url,
            secret,
            runners: peer.runners,
            online: peer.online,
            last_seen: peer.last_seen,
            latency_ms: None,
            trouble: None,
        })
    }

    /// The computer at this address, once it has accepted the secret.
    async fn computer_at(&self, url: &str, secret: &str) -> Result<Environment> {
        let url = url.trim_end_matches('/');
        if url.is_empty() || secret.is_empty() {
            return Err(Error::new("Enter both the address and the secret of the other computer."));
        }
        let found = RemoteClient::probe_health(url).await?;
        let host = || url::Url::parse(url).ok().and_then(|url| url.host_str().map(String::from));
        let name = Some(found.name.trim().to_string()).filter(|name| !name.is_empty()).or_else(host);
        let mut env = Environment {
            id: found.id,
            name: name.unwrap_or_else(|| "Linked computer".into()),
            url: url.into(),
            secret: secret.into(),
            runners: vec![],
            online: true,
            last_seen: 0,
            latency_ms: None,
            trouble: None,
        };
        let started = Instant::now();
        env.runners = RemoteClient::new(env.clone()).info().await?.runners;
        env.latency_ms = Some(millis(started));
        env.last_seen = Timestamp::now().as_second();
        Ok(env)
    }

    /// Links it, also in the place of an older link to the same computer. Its bots stay there, as they go by its id.
    fn keep_environment(self: &Rc<Self>, env: Environment) {
        {
            let state = &mut *self.change();
            match state.environments.iter_mut().find(|item| item.id == env.id) {
                Some(existing) => *existing = env.clone(),
                None => state.environments.push(env.clone()),
            }
            state.view.environments = state.environments.iter().map(Environment::summary).collect();
            state.told_remote = None;
        }
        self.save();
        self.start_env_listener(env);
        self.sync_wanted.notify_one();
    }

    /// Looks for it again now, without waiting for the next time.
    pub(super) fn retry_environment(self: &Rc<Self>, id: &str) {
        let found = {
            let state = &mut *self.change();
            let found = state.environments.iter_mut().find(|env| env.id == id).map(|env| {
                env.trouble = None;
                env.clone()
            });
            state.view.environments = state.environments.iter().map(Environment::summary).collect();
            found
        };
        if let Some(env) = found {
            self.start_env_listener(env);
        }
    }

    pub(super) fn unlink_environment(&self, id: &str) {
        self.stop_env_listener(id);
        let affected: Vec<String> = {
            let state = &mut *self.change();
            state.environments.retain(|env| env.id != id);
            state.view.environments = state.environments.iter().map(Environment::summary).collect();
            state.told_remote = None;
            state.view.roster.bots().iter().filter(|bot| bot.home.as_deref() == Some(id)).map(|bot| bot.id.clone()).collect()
        };
        for bot_id in affected {
            self.edit(&bot_id, |profile| profile.home = None);
            self.change().brains.remove(&bot_id);
        }
        self.save();
    }

    pub(super) fn set_bot_home(&self, bot: &str, environment: Option<String>) {
        let environment = environment.map(|value| value.trim().to_string()).filter(|value| !value.is_empty());
        self.edit(bot, |profile| profile.home = environment);
        self.change().brains.remove(bot);
        self.sync_wanted.notify_one();
    }

    pub(super) fn set_connect_url(&self, url: Option<String>) {
        let normalized = url.map(|value| value.trim().trim_end_matches('/').to_string()).filter(|value| !value.is_empty());
        {
            let state = &mut *self.change();
            state.connect_url = normalized.clone();
            state.view.connect_url = normalized;
            state.view.problem = None;
        }
        self.save();
    }

    fn ensure_env_listeners(self: &Rc<Self>) {
        let missing: Vec<Environment> = {
            let state = self.now();
            state.environments.iter().filter(|env| !state.env_listeners.contains_key(&env.id)).cloned().collect()
        };
        for env in missing {
            self.start_env_listener(env);
        }
    }

    fn start_env_listener(self: &Rc<Self>, env: Environment) {
        self.stop_env_listener(&env.id);
        let mut env_id = env.id.clone();
        let this = self.clone();
        let handle = self.spawn(async move {
            loop {
                let Some(mut current) = this.now().environments.iter().find(|item| item.id == env_id).cloned() else {
                    break;
                };
                let mut client = RemoteClient::new(current.clone());
                let started = Instant::now();
                let mut probed = client.info().await;
                if probed.is_err()
                    && let Ok(health) = RemoteClient::probe_health(&current.url).await
                    && !health.id.is_empty()
                    && health.id != current.id
                {
                    let new_id = health.id.clone();
                    this.replace_env_id(&env_id, &new_id);
                    env_id = new_id.clone();
                    current.id = new_id;
                    client = RemoteClient::new(current.clone());
                    probed = client.info().await;
                }
                match probed {
                    Ok(info) => this.mark_env_online(&env_id, Some((millis(started), info.runners))),
                    Err(error) => this.mark_env_offline(&env_id, Some(Trouble::from(&error))),
                }
                match client.subscribe().await {
                    Ok(mut stream) => {
                        this.mark_env_online(&env_id, None);
                        while let Some(event) = stream.next().await {
                            match event {
                                RemoteEvent::SyncChanged { .. } => this.sync_wanted.notify_one(),
                                RemoteEvent::Ping => this.touch_env(&env_id),
                                _ => {}
                            }
                        }
                        // Why shows the next time around.
                        this.mark_env_offline(&env_id, None);
                        sleep(SSE_RECONNECT_ONLINE).await;
                    }
                    Err(error) => {
                        this.mark_env_offline(&env_id, Some(Trouble::from(&error)));
                        sleep(SSE_RECONNECT_OFFLINE).await;
                    }
                }
            }
        });
        self.state.borrow_mut().env_listeners.insert(env.id, handle);
    }

    fn replace_env_id(&self, old_id: &str, new_id: &str) {
        {
            let state = &mut *self.change();
            if let Some(env) = state.environments.iter_mut().find(|item| item.id == old_id) {
                env.id = new_id.to_string();
            }
            if let Some(handle) = state.env_listeners.remove(old_id) {
                state.env_listeners.insert(new_id.to_string(), handle);
            }
            state.view.environments = state.environments.iter().map(Environment::summary).collect();
        }
        self.save();
    }

    fn stop_env_listener(&self, id: &str) {
        if let Some(handle) = self.state.borrow_mut().env_listeners.remove(id) {
            handle.abort();
        }
    }

    /// `found` is how many milliseconds it took to answer, and what runs bots there.
    fn mark_env_online(&self, id: &str, found: Option<(u32, Vec<String>)>) {
        let state = &mut *self.change();
        let Some(env) = state.environments.iter_mut().find(|item| item.id == id) else { return };
        (env.online, env.trouble, env.last_seen) = (true, None, Timestamp::now().as_second());
        if let Some((latency, runners)) = found {
            (env.latency_ms, env.runners) = (Some(latency), runners);
        }
        state.view.environments = state.environments.iter().map(Environment::summary).collect();
    }

    fn mark_env_offline(&self, id: &str, trouble: Option<Trouble>) {
        let state = &mut *self.change();
        let Some(env) = state.environments.iter_mut().find(|item| item.id == id) else { return };
        (env.online, env.trouble, env.latency_ms) = (false, trouble, None);
        state.view.environments = state.environments.iter().map(Environment::summary).collect();
    }

    fn touch_env(&self, id: &str) {
        let now = Timestamp::now().as_second();
        let state = &mut *self.state.borrow_mut();
        if let Some(env) = state.environments.iter_mut().find(|item| item.id == id) {
            env.last_seen = now;
        }
    }

    fn local_runners(&self) -> Vec<String> {
        #[cfg(feature = "direct")]
        {
            vec![self.now().view.agents.runner.name().to_string()]
        }
        #[cfg(not(feature = "direct"))]
        {
            vec!["T3 Code".into()]
        }
    }

    async fn sync(self: &Rc<Self>) {
        let is_direct = self.now().is_direct();
        let connection = self.now().connection();
        let envs = self.now().environments.clone();
        if (is_direct || connection.is_none()) && envs.is_empty() {
            return;
        }

        let mut pages = Vec::new();
        let post = (!is_direct)
            .then(|| connection.as_ref().map(|conn| Post::new(conn.clone(), &self.setup.support.join("sync"))))
            .flatten();

        if let (Some(conn), Some(post)) = (&connection, &post) {
            self.claim_first(conn).await;
            match post.gather().await {
                Ok(found) => pages.extend(found),
                Err(error) => log::warn!("GucciBot couldn't look at the bots on the other computers: {error}"),
            }
        }

        let remote_transport =
            (!envs.is_empty()).then(|| RemoteSyncTransport::new(envs.into_iter().map(RemoteClient::new).collect()));
        if let Some(transport) = &remote_transport {
            match transport.gather().await {
                Ok(found) => pages.extend(found.into_iter().map(|(_, page)| page)),
                Err(error) => log::warn!("GucciBot couldn't sync with linked environments: {error}"),
            }
        }

        for step in self.take_in(&pages) {
            self.move_bot(connection.as_ref(), step).await;
        }
        if !pages.is_empty() && !is_direct {
            self.start_conversations().await;
        }

        if let Some(post) = &post
            && let Err(error) = self.share(post).await
        {
            log::warn!("GucciBot couldn't tell the other computers about its bots: {error}");
        }
        if let Some(transport) = &remote_transport
            && let Err(error) = self.share_remote(transport).await
        {
            log::warn!("GucciBot couldn't push bots to linked environments: {error}");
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
    /// talk somewhere else from now on.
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
    async fn move_bot(self: &Rc<Self>, connection: Option<&T3Connection>, step: Step) {
        let (id, thread, taught, told_rules) = match step {
            Step::Move { bot, thread, taught, told_rules } => (bot, Some(thread), taught, told_rules),
            Step::Return(bot) => {
                let assigned_to_linked_env = {
                    let state = self.now();
                    state
                        .view
                        .roster
                        .get(&bot)
                        .and_then(|profile| profile.home.as_deref())
                        .is_some_and(|home| state.environments.iter().any(|env| env.id == home))
                };
                if assigned_to_linked_env {
                    return;
                }
                (bot, None, None, None)
            }
            _ => return,
        };
        let Some(before) = self.now().view.roster.get(&id).cloned() else { return };
        // What it had here would be a second conversation. When that can't be put away now, it's tried again
        // the next time, and the bot talks where it did until then.
        if let Some(connection) = connection {
            let leftovers = self.leftovers(&before);
            if !leftovers.0.is_empty() || leftovers.1.is_some() {
                let _turn = self.shelf.lock().await;
                if let Err(error) = put_away(connection, leftovers).await {
                    return log::warn!("GucciBot couldn't put away a bot's old conversation: {error}");
                }
            }
        }
        let ThreadRef { id: thread, environment } = thread.unwrap_or(ThreadRef { id: String::new(), environment: None });
        if id == super::FIRST_ID && environment.is_some() {
            self.state.borrow_mut().ledger.give_up_first();
        }
        self.edit(&id, |bot| {
            (bot.thread, bot.home, bot.taught, bot.told_rules) =
                (Some(thread).filter(|it| !it.is_empty()), environment, taught, told_rules);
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

    async fn build_sync_page(self: &Rc<Self>) -> (Page, String) {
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
        (page, told)
    }

    /// Tells the others what this computer knows via T3 Code, unless it already did.
    async fn share(self: &Rc<Self>, post: &Post) -> Result<()> {
        let (mut page, told) = self.build_sync_page().await;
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

    /// Pushes this computer's sync page to linked environments, unless it already did.
    async fn share_remote(self: &Rc<Self>, transport: &RemoteSyncTransport) -> Result<()> {
        let (page, told) = self.build_sync_page().await;
        if self.now().told_remote.as_ref() == Some(&told) {
            return Ok(());
        }
        let result = transport.publish(&page).await;
        if result.is_ok() {
            self.state.borrow_mut().told_remote = Some(told);
        }
        result
    }
}

fn millis(since: Instant) -> u32 {
    since.elapsed().as_millis().try_into().unwrap_or(u32::MAX)
}

fn local_machine_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "This machine".into())
}

/// How long the app waits between looks at the other computers when nothing changes here.
pub const EVERY: Duration = Duration::from_secs(120);
