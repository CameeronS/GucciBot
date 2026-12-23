//! Running the bots' own conversations outside T3 Code. See `guccibot_core::direct`.
//!
//! Each bot has a conversation with each runner, and only the one in use is in the roster. The settings keep T3 Code's
//! where they always were, so an older GucciBot finds them. The threads bots work with are the same ones.

use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    mem,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use futures_util::future::join_all;
use guccibot_core::provider::Provider;
use guccibot_core::{
    Error, Result,
    brain_model::BrainModel,
    client::T3Client,
    direct::{
        Agent, Found, RUN_WITH_SECRETS, Request,
        antigravity::Antigravity,
        claude::Claude,
        codex::Codex,
        search_path,
        threads::{Direct, Limits, Waiting},
    },
    handoff::{self, Kept, Past},
    orders::ThreadRef,
    permissions::{allowance_for, describe},
    roster::{Profile, Roster},
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use tokio::{
    sync::{mpsc::UnboundedSender, oneshot},
    task::{AbortHandle, yield_now},
    time::timeout,
};

use super::{
    Bots, Change, Start, State, Status, Work, chat::Chat, fleet::FleetBridge, permissions::Screen, phase::seen, seats::Here,
    secrets::Lender, skills::Reader,
};
use crate::view::{Activity, Approval, Attention, Phase, Runner, Standing};

/// How long the user waits for what was said in T3 Code since, before they see what's known here.
const CATCHING_UP: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Saved {
    /// This was `isOn` when Claude Code was the only other one.
    #[serde(alias = "isOn", deserialize_with = "runner", skip_serializing_if = "Option::is_none")]
    runner: Option<Runner>,
    /// Takes the runner's place until there is one. Settings with neither are older, and T3 Code runs their bots.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    is_undecided: bool,
    #[serde(alias = "parked")]
    claude: Conversations,
    codex: Conversations,
    antigravity: Conversations,
}

impl Saved {
    /// For a new install.
    pub fn undecided() -> Self {
        Self { is_undecided: true, ..Self::default() }
    }

    fn chosen(&self) -> Option<Runner> {
        self.runner.or((!self.is_undecided).then_some(Runner::T3Code))
    }
}

fn runner<'de, D: Deserializer<'de>>(saved: D) -> std::result::Result<Option<Runner>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        IsOn(bool),
        Runner(Runner),
    }
    Ok(Some(match Either::deserialize(saved)? {
        Either::IsOn(true) => Runner::Claude,
        Either::IsOn(false) => Runner::T3Code,
        Either::Runner(runner) => runner,
    }))
}

/// The bots' conversations with one runner, by bot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Conversations {
    bots: BTreeMap<String, Conversation>,
}

/// The conversations with the runners that aren't in use.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parked {
    conversations: BTreeMap<Runner, Conversations>,
}

/// The user is in the browser, signing in to an agent. Stopping the task ends the agent's program.
pub(super) struct SigningIn {
    task: AbortHandle,
    codes: Option<UnboundedSender<String>>,
}

/// Everything in a `Profile` that is about its thread.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Conversation {
    thread: Option<String>,
    taught: Option<String>,
    told_rules: Option<String>,
    model: Option<String>,
    placed: Option<String>,
    shown: Option<String>,
    last_activity_at: Option<i64>,
}

impl Parked {
    /// The bot's thread in T3 Code while something else runs it.
    pub(super) fn in_t3_code(&self, bot: &str) -> Option<ThreadRef> {
        let id = self.conversations.get(&Runner::T3Code)?.bots.get(bot)?.thread.clone()?;
        Some(ThreadRef { id, environment: None })
    }

    /// The model the user chose for the bot with a runner that isn't in use.
    fn model(&self, runner: Runner, bot: &str) -> Option<&str> {
        self.conversations.get(&runner)?.bots.get(bot)?.model.as_deref()
    }

    /// The models the user chose for the bot with the runners that aren't in use.
    pub(super) fn models(&self, bot: &str) -> impl Iterator<Item = (Runner, String)> {
        self.conversations.iter().filter_map(move |(runner, parked)| Some((*runner, parked.bots.get(bot)?.model.clone()?)))
    }

    pub(super) fn choose_model(&mut self, runner: Runner, bot: &str, model: String, last_activity_at: Option<i64>) {
        let own = self.conversations.entry(runner).or_default().bots.entry(bot.into()).or_default();
        (own.model, own.last_activity_at) = (Some(model), own.last_activity_at.max(last_activity_at));
    }

    /// The bot's conversations with the runners that aren't in use.
    pub(super) fn threads(&self, bot: &str) -> impl Iterator<Item = &str> {
        self.conversations.values().filter_map(move |parked| parked.bots.get(bot)?.thread.as_deref())
    }

    /// Lets go of the bot's other conversations.
    pub(super) fn forget(&mut self, bot: &str) {
        let others = self.conversations.values_mut().filter_map(|parked| parked.bots.get_mut(bot));
        for other in others {
            *other = Conversation { model: other.model.take(), ..Conversation::default() };
        }
    }

    /// Takes the conversations with `old` out of the roster, and puts the ones with `new` in.
    fn exchange(&mut self, old: Runner, new: Runner, roster: &mut Roster) {
        let mut arriving = self.conversations.remove(&new).unwrap_or_default().bots;
        let ids: Vec<_> = roster.bots().iter().map(|bot| bot.id.clone()).collect();
        self.conversations.values_mut().for_each(|parked| parked.bots.retain(|id, _| ids.contains(id)));
        let leaving = self.conversations.entry(old).or_default();
        for id in ids {
            let Some(Profile { thread, taught, told_rules, model, placed, shown, last_activity_at, .. }) = roster.get_mut(&id)
            else {
                continue;
            };
            let mut other = arriving.remove(&id).unwrap_or_default();
            mem::swap(&mut other.thread, thread);
            mem::swap(&mut other.taught, taught);
            mem::swap(&mut other.told_rules, told_rules);
            mem::swap(&mut other.model, model);
            mem::swap(&mut other.placed, placed);
            mem::swap(&mut other.shown, shown);
            mem::swap(&mut other.last_activity_at, last_activity_at);
            leaving.bots.insert(id, other);
        }
    }
}

impl State {
    pub(super) fn restore(&mut self, saved: Saved) {
        let chosen = saved.chosen();
        let Saved { claude, codex, antigravity, .. } = saved;
        self.parked = Parked {
            conversations: BTreeMap::from([(Runner::Claude, claude), (Runner::Codex, codex), (Runner::Antigravity, antigravity)]),
        };
        self.view.agents.is_undecided = true;
        if let Some(runner) = chosen {
            self.take_to(runner);
        }
    }

    /// Has this run the bots from now on, each in its conversation there.
    fn take_to(&mut self, runner: Runner) {
        self.view.agents.is_undecided = false;
        let old = mem::replace(&mut self.view.agents.runner, runner);
        if old != runner {
            self.parked.exchange(old, runner, &mut self.view.roster);
        }
    }

    /// What there is of the bot's conversations with whatever else runs it, or did.
    pub(super) fn past(&mut self, bot: &str, folder: PathBuf, chat: PathBuf) -> Option<Past> {
        let direct = self.direct.clone()?;
        let kept = self.kept.entry(bot.into()).or_insert_with(|| Arc::new(Kept::load(chat))).clone();
        direct.keep(&folder, kept.clone());
        let runner = self.view.agents.runner;
        Some(Past {
            runner: runner.name().into(),
            others: Arc::new(move |thread| direct.others(&folder, thread)),
            kept: (runner == Runner::T3Code).then_some(kept),
        })
    }

    /// What to save: T3 Code's side of the bots, and everything about the others.
    pub(super) fn saved(&self) -> (Roster, Saved) {
        let (mut roster, mut parked, runner) = (self.view.roster.clone(), self.parked.clone(), self.view.agents.runner);
        if runner != Runner::T3Code {
            parked.exchange(runner, Runner::T3Code, &mut roster);
        }
        let mut of = |runner| parked.conversations.remove(&runner).unwrap_or_default();
        let is_undecided = self.view.agents.is_undecided;
        let saved = Saved {
            runner: (!is_undecided).then_some(runner),
            is_undecided,
            claude: of(Runner::Claude),
            codex: of(Runner::Codex),
            antigravity: of(Runner::Antigravity),
        };
        (roster, saved)
    }
}

impl Here {
    /// Takes every bot to its conversation with this runner and starts over there.
    pub(super) fn run_with(&self, runner: Runner) {
        let phase = self.phase();
        {
            let state = self.now();
            let agents = &state.view.agents;
            // At the first start there's `start_with`.
            let is_settled = agents.is_undecided || agents.runner == runner;
            let is_loading = |chat: &Chat| matches!(chat.work, Some(Work::Loading(_)));
            let is_loading = matches!(phase, Phase::Loading(_)) || state.chats.values().any(is_loading);
            if is_settled || is_loading || state.view.is_connecting {
                return;
            }
            let is_busy = |chat: &Chat| chat.work == Some(Work::Thinking) || chat.asked.is_some();
            if state.is_direct()
                && runner != Runner::T3Code
                && (matches!(phase, Phase::Thinking | Phase::Speaking)
                    || state.chats.values().any(is_busy)
                    || state.direct.as_ref().is_some_and(|direct| direct.busy()))
            {
                drop(state);
                self.change().view.agents.switch_blocked = true;
                return;
            }
        }
        let asking: Vec<_> = self.now().chats.keys().cloned().collect();
        asking.iter().for_each(|bot| _ = self.set_asked(bot, None));
        for here in self.seats() {
            here.interrupt();
            here.leave_call();
        }
        self.change_all(|own| {
            (own.is_hands_free, own.is_muted) = (false, false);
            (own.contact, own.glance, own.problem, own.put_through) = (None, None, None, None);
            own.drafts.values_mut().for_each(|(_, contact)| *contact = None);
        });
        {
            let open: HashSet<_> = self.seats().iter().map(Here::current).collect();
            let state = &mut *self.change();
            state.view.is_connected = false;
            state.view.contacts.clear();
            state.view.attention.clear();
            (state.client, state.overview, state.watcher) = (None, None, None);
            state.chats.values_mut().for_each(Chat::close);
            for bot in &open {
                state.chat(bot).lines = Some(vec![]);
            }
            state.brains.clear();
            state.progress.clear();
            state.view.steps.clear();
            state.looks.clear();
            state.undelivered.clear();
            state.view.question = None;
            state.answers.remove_all(|_| true);
            for bot in state.view.roster.bots() {
                // What still arrives from the old conversation isn't for the new one.
                *state.restarts.entry(bot.id.clone()).or_default() += 1;
            }
            state.view.agents.switch_blocked = false;
            state.take_to(runner);
        }
        self.save();
        self.load();
    }

    /// Has what the user chose at the first start run the bots, and starts the app.
    pub(super) fn start_with(&self, runner: Runner, model: String) {
        let current = self.current();
        {
            let state = &mut *self.change();
            let agents = &state.view.agents;
            let is_offered = matches!(agents.standing(runner), Some(Standing::Ready { models, .. })
                if models.iter().any(|it| it.id == model));
            if !agents.is_undecided || !is_offered {
                return;
            }
            state.take_to(runner);
            if let Some(bot) = state.view.roster.get_mut(&current) {
                bot.model = Some(model);
            }
        }
        self.save();
        self.load();
    }

    /// Has the agent sign the user in, in their browser.
    pub(super) fn sign_in_to(&self, runner: Runner) {
        if !matches!(self.now().view.agents.standing(runner), Some(Standing::SignedOut { .. })) {
            return;
        }
        let this = self.clone();
        let task = self.spawn(async move {
            let done = this.sign_in_with(runner).await;
            let is_undecided = {
                let state = &mut *this.change();
                state.signing_in.remove(&runner);
                let problem = done.as_ref().err().map(Error::to_string);
                state
                    .view
                    .agents
                    .stand(runner, problem.map_or(Standing::Checking, |it| Standing::SignedOut { problem: Some(it) }));
                state.view.agents.is_undecided
            };
            if done.is_err() {
                return;
            }
            this.tell(Change::Front);
            if is_undecided { this.look_at(runner, search_path().await).await } else { this.load() }
        });
        let state = &mut *self.change();
        state.signing_in.insert(runner, SigningIn { task, codes: None });
        state.view.agents.stand(runner, Standing::SigningIn { page: None, takes_code: false });
    }

    async fn sign_in_with(&self, runner: Runner) -> Result<()> {
        let agent = self.agent(runner, search_path().await)?;
        let Some(sign_in) = agent.sign_in() else {
            return Err(Error::new(format!("{} has to be signed in to by itself.", runner.name())));
        };
        let mut sign_in = sign_in.await?;
        let page = sign_in.page.to_string();
        if !sign_in.opens_itself {
            self.tell(Change::Open(page.clone()));
        }
        {
            let state = &mut *self.change();
            let codes = sign_in.codes.take();
            state.view.agents.stand(runner, Standing::SigningIn { page: Some(page), takes_code: codes.is_some() });
            if let Some(signing_in) = state.signing_in.get_mut(&runner) {
                signing_in.codes = codes;
            }
        }
        sign_in.done().await
    }
}

impl Bots {
    /// Has the conversations outside T3 Code at hand, whatever runs the bots.
    pub(super) fn gather(self: &Rc<Self>, t3: T3Client) {
        let known = self.now().direct.clone();
        if let Some(direct) = known {
            return direct.use_t3(t3);
        }
        let direct = Direct::idle(t3, &self.setup.support.join("direct"), Limits::default());
        direct.use_gate(Arc::new(Screen(self.now().policy.clone())));
        direct.use_secrets(Arc::new(Lender {
            policy: self.now().policy.clone(),
            vault: self.setup.vault.clone(),
            ask: Some(self.secret_asker()),
        }));
        direct.use_skills(Arc::new(Reader { policy: self.now().policy.clone(), home: self.setup.home.clone() }));
        direct.use_fleet(Arc::new(FleetBridge::new(self.later.clone())));
        self.state.borrow_mut().direct = Some(direct.clone());
        self.refresh_policy();
        let this = self.clone();
        self.spawn(async move { this.show_approvals(direct).await });
    }

    /// Looks what was said to the bot in T3 Code, where the user or another computer may have gone on with it. Without
    /// T3 Code there's the copy from before.
    pub(super) async fn catch_up(&self, bot: &str) {
        let found = {
            let state = self.now();
            let thread = state.parked.in_t3_code(bot).filter(|_| state.is_direct());
            thread.zip(state.client.clone()).zip(state.kept.get(bot).cloned())
        };
        let Some(((thread, client), kept)) = found else { return };
        if let Ok(Ok(mut now)) = timeout(CATCHING_UP, client.show(&thread, handoff::SHOWN)).await {
            kept.add(&thread.id, &mut now.messages, handoff::working(&now.thread));
        }
    }

    /// The bot starts over, so nothing of its other conversations belongs in the next.
    pub(super) fn start_over(self: &Rc<Self>, bot: &str) {
        let (old, client) = {
            let state = &mut *self.state.borrow_mut();
            let old = state.parked.in_t3_code(bot).filter(|_| state.is_direct());
            if let Some(kept) = state.kept.get(bot) {
                kept.clear();
            }
            state.parked.forget(bot);
            (old, state.client.clone())
        };
        self.save();
        if let Some((old, client)) = old.zip(client).filter(|(_, client)| client.can().archives) {
            self.spawn(async move { _ = client.archive(&old, true).await });
        }
    }

    /// Shows what could run the bots, each as soon as that's known, for the user to choose from.
    pub(super) fn offer_providers(self: &Rc<Self>) {
        self.starts(Start::Choosing);
        {
            let view = &mut self.change().view;
            for runner in [Runner::Claude, Runner::Codex] {
                if !matches!(view.agents.standing(runner), Some(Standing::Ready { .. } | Standing::SigningIn { .. })) {
                    view.agents.stand(runner, Standing::Checking);
                }
            }
        }
        let this = self.clone();
        let task = self.spawn(async move {
            let path = search_path().await;
            let all = [Runner::Claude, Runner::Codex, Runner::Antigravity, Runner::T3Code];
            join_all(all.map(|runner| this.look_at(runner, path.clone()))).await;
        });
        if let Some(older) = self.state.borrow_mut().checking.replace(task) {
            older.abort();
        }
    }

    async fn look_at(&self, runner: Runner, path: OsString) {
        let standing = self.standing_of(runner, path).await;
        let agents = &mut self.change().view.agents;
        // The user has gone on meanwhile.
        if !agents.is_undecided || matches!(agents.standing(runner), Some(Standing::SigningIn { .. })) {
            return;
        }
        // GucciBot can't help with setting these up, so they're only there once they work.
        if matches!(runner, Runner::Antigravity | Runner::T3Code) && !matches!(standing, Standing::Ready { .. }) {
            agents.providers.retain(|it| it.runner != runner);
        } else {
            agents.stand(runner, standing);
        }
    }

    pub(super) async fn standing_of(&self, runner: Runner, path: OsString) -> Standing {
        let found = if runner != Runner::T3Code {
            let Ok(agent) = self.agent(runner, path) else { return Standing::Missing };
            agent.check().await
        } else if self.now().view.agents.has_t3_code {
            Ok(Found { name: runner.name().into(), models: BrainModel::available(&self.setup.t3_home.join("caches")) })
        } else {
            return Standing::Missing;
        };
        match found {
            Ok(Found { name, models }) => match BrainModel::preferred(&models, None).map(BrainModel::id) {
                Some(model) => Standing::Ready { name, models: State::offered(&models, &model), model },
                None => Standing::Trouble { problem: format!("{name} has no models.") },
            },
            Err(Error::NotSignedIn(_)) => Standing::SignedOut { problem: None },
            Err(error) => Standing::Trouble { problem: error.to_string() },
        }
    }

    pub(super) fn give_code(&self, runner: Runner, code: &str) {
        let (state, code) = (self.now(), code.trim());
        if let Some(codes) = state.signing_in.get(&runner).and_then(|it| it.codes.as_ref())
            && !code.contains(char::is_control)
        {
            _ = codes.send(code.into());
        }
    }

    pub(super) fn cancel_sign_in(&self, runner: Runner) {
        let state = &mut *self.change();
        if let Some(signing_in) = state.signing_in.remove(&runner) {
            signing_in.task.abort();
            state.view.agents.stand(runner, Standing::SignedOut { problem: None });
        }
    }

    pub(super) fn stop_signing_in(&self) {
        let state = &mut *self.change();
        mem::take(&mut state.signing_in).into_values().for_each(|it| it.task.abort());
        state.view.agents.providers.clear();
    }

    /// Finds the agent the user chose, and returns its models.
    pub(super) async fn reach_agent(&self) -> Result<Vec<BrainModel>> {
        {
            let agents = &mut self.change().view.agents;
            (agents.found, agents.problem) = (None, None);
        }
        let runner = self.now().view.agents.runner;
        let found = self.reach(runner).await.inspect_err(|error| {
            let agents = &mut self.change().view.agents;
            agents.problem = Some(error.to_string());
            if matches!(error, Error::NotSignedIn(_)) {
                agents.stand(runner, Standing::SignedOut { problem: None });
            }
        })?;
        self.change().view.agents.found = Some(found.name);
        Ok(found.models)
    }

    /// Finds this agent and has it run the conversations that began with it.
    async fn reach(&self, runner: Runner) -> Result<Found> {
        let agent = self.agent(runner, search_path().await)?;
        let found = agent.check().await?;
        let known = self.now().direct.clone();
        if let Some(direct) = known {
            direct.use_agent(agent);
        }
        Ok(found)
    }

    /// The agent as it's installed here.
    fn agent(&self, runner: Runner, path: OsString) -> Result<Arc<dyn Agent>> {
        Ok(match runner {
            Runner::Antigravity => Arc::new(Antigravity::new(self.setup.antigravity.clone(), path)?),
            Runner::Codex => Arc::new(Codex::new(self.setup.codex.clone(), path)?),
            Runner::Claude => Arc::new(Claude::new(self.setup.claude.clone(), path)?),
            Runner::T3Code => unreachable!("T3 Code connects separately"),
        })
    }

    /// The bot's model with this runner, which the chats needn't use now.
    pub(super) async fn model_with(&self, runner: Runner, bot: &str) -> Result<BrainModel> {
        let is_in_use = |state: &State| state.view.agents.runner == runner && state.is_up();
        let known = Some(self.now()).filter(|state| is_in_use(state)).map(|state| state.models.clone());
        let models = match known {
            Some(models) => models,
            None => self.reach(runner).await?.models,
        };
        let state = self.now();
        let profile = state.view.roster.get(bot).ok_or_else(|| Error::new("Bot unavailable."))?;
        let chosen = if state.view.agents.runner == runner { profile.model.as_deref() } else { state.parked.model(runner, bot) };
        State::model_among(&models, chosen, profile.reasoning.as_deref())
            .ok_or_else(|| Error::new(format!("{} has no models to run this with.", runner.name())))
    }

    async fn show_approvals(self: &Rc<Self>, direct: Arc<Direct>) {
        let mut changes = direct.changes();
        let mut known = HashSet::new();
        loop {
            let waiting = direct.waiting();
            let rounds = waiting.iter().filter(|open| open.is_round);
            let asked: HashSet<_> =
                rounds.map(|open| (open.folder.clone(), open.thread.clone(), open.request.id.clone())).collect();
            let bots = self.now().view.roster.bots().to_vec();
            for (folder, ..) in asked.difference(&known) {
                if let Some(bot) = bots.iter().find(|bot| self.setup.folder(&bot.id) == *folder) {
                    self.notice(&bot.id, Attention::Question);
                }
            }
            known = asked;
            let working = direct.working_folders();
            let activity = self
                .now()
                .view
                .roster
                .bots()
                .iter()
                .filter_map(|bot| {
                    let folder = self.setup.folder(&bot.id);
                    if waiting.iter().any(|open| open.folder == folder) {
                        Some((bot.id.clone(), Activity::Waiting))
                    } else {
                        working.contains(&folder).then(|| (bot.id.clone(), Activity::Working))
                    }
                })
                .collect();
            let approvals = waiting.into_iter().map(|waiting| {
                let can_always = waiting.can_always_allow();
                let Waiting { thread, title, request, note, .. } = waiting;
                let always = can_always.then(|| describe(&allowance_for(&request.tool, &request.input)));
                let Request { id, tool, input, about } = request;
                let tool = if tool == RUN_WITH_SECRETS { "secrets from the Vault".into() } else { tool };
                Approval { thread, title, request: id, tool, input: written(&input), about, note, always }
            });
            let approvals = approvals.collect();
            let round_activity = direct.round_activity();
            if self.now().view.agents.approvals != approvals
                || self.now().view.activity != activity
                || self.now().view.round_activity != round_activity
            {
                let view = &mut self.change().view;
                (view.agents.approvals, view.activity, view.round_activity) = (approvals, activity, round_activity);
            }
            // Bots go on by themselves once work they left running is done.
            let at_work: Vec<_> = {
                let state = self.now();
                let is_at_work = |id: &str| self.shows(id) && working.contains(&self.setup.folder(id));
                state.brains.iter().filter(|(id, _)| is_at_work(id)).map(|(id, brain)| (id.clone(), brain.clone())).collect()
            };
            at_work.iter().for_each(|(id, brain)| self.pick_up(id, brain));
            if !direct.busy() && self.now().view.agents.switch_blocked {
                self.change().view.agents.switch_blocked = false;
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    }

    pub(super) fn status(&self) -> Status {
        let state = self.now();
        Status {
            bots: state.view.roster.bots().iter().map(|bot| bot.name.clone()).collect(),
            phase: seen(&state.start, None, None, false),
            agent: state.view.agents.found.clone(),
            problem: state.view.agents.problem.clone(),
        }
    }

    pub(super) fn quit(self: &Rc<Self>, done: oneshot::Sender<()>) {
        let (this, direct) = (self.clone(), self.now().direct.clone());
        self.stop_signing_in();
        self.spawn(async move {
            // The programs of what was stopped just now end meanwhile.
            yield_now().await;
            if let Some(direct) = direct {
                direct.close().await;
            }
            this.tell(Change::Quit);
            _ = done.send(());
        });
    }
}

/// What a tool is asked to do, with nothing left out. Every line of a longer part is set in, so it can't pass for
/// another part of the input.
pub(super) fn written(input: &Value) -> String {
    let set_in = |name: String, value: &Value| {
        let text = written(value);
        match text.contains('\n') {
            true => format!("{name}:\n    {}", text.replace('\n', "\n    ")),
            false => format!("{name}: {text}"),
        }
    };
    let parts: Vec<_> = match input {
        Value::String(text) => return text.clone(),
        Value::Object(parts) if !parts.is_empty() => {
            parts.iter().map(|(name, value)| set_in(name.escape_debug().to_string(), value)).collect()
        }
        Value::Array(all) if all.iter().any(|part| part.is_object()) => {
            all.iter().enumerate().map(|(at, value)| set_in(format!("{}", at + 1), value)).collect()
        }
        value => return value.to_string(),
    };
    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{super::settings::Settings, *};

    #[test]
    fn each_runner_keeps_its_own_conversations() {
        let max = Profile { thread: Some("t3 max".into()), ..Profile::new("Max", "Alfie") };
        let mut state = (Roster::new(max.clone()), Parked::default());
        let go = |(roster, parked): &mut (Roster, Parked), old, new| {
            parked.exchange(old, new, roster);
            roster.current().thread.clone()
        };
        assert_eq!(go(&mut state, Runner::T3Code, Runner::Claude), None);
        state.0.current_mut().thread = Some("claude max".into());
        state.0.current_mut().name = "Maxine".into();
        assert_eq!(go(&mut state, Runner::Claude, Runner::Codex), None);
        state.0.current_mut().thread = Some("codex max".into());

        assert_eq!(go(&mut state, Runner::Codex, Runner::Antigravity), None);
        state.0.current_mut().thread = Some("gemini max".into());
        assert_eq!(go(&mut state, Runner::Antigravity, Runner::Claude).as_deref(), Some("claude max"));
        assert_eq!(go(&mut state, Runner::Claude, Runner::T3Code).as_deref(), Some("t3 max"));
        assert_eq!(state.0.current(), &Profile { name: "Maxine".into(), ..max });
        assert_eq!(go(&mut state, Runner::T3Code, Runner::Codex).as_deref(), Some("codex max"));
        assert_eq!(go(&mut state, Runner::Codex, Runner::Antigravity).as_deref(), Some("gemini max"));
    }

    #[test]
    fn antigravity_settings_keep_t3_and_gemini_threads_separate() {
        let mut max = Profile::new("Max", "Alfie");
        max.thread = Some("t3".into());
        let id = max.id.clone();
        let mut state = State::new(crate::view::Shared::new(Roster::new(max)));
        let settings = json!({"runner":"antigravity","antigravity":{"bots":{(id.clone()):{"thread":"gemini","model":"neon"}}}});
        state.restore(serde_json::from_value(settings).unwrap());
        assert_eq!(state.view.agents.runner.name(), "Antigravity");
        assert_eq!(state.view.roster.current().thread.as_deref(), Some("gemini"));
        let (roster, saved) = state.saved();
        assert_eq!(roster.current().thread.as_deref(), Some("t3"));
        assert_eq!(saved.antigravity.bots[&id].model.as_deref(), Some("neon"));
        assert_eq!(json!(saved)["runner"], "antigravity");
    }

    #[test]
    fn the_choice_from_before_codex_still_counts() {
        let before = json!({"isOn": true, "parked": {"bots": {"first": {"thread": "claude max"}}}});
        let saved: Saved = serde_json::from_value(before).unwrap();
        assert_eq!((saved.runner, saved.claude.bots["first"].thread.as_deref()), (Some(Runner::Claude), Some("claude max")));
        assert_eq!(serde_json::from_value::<Saved>(json!({"isOn": false})).unwrap().runner, Some(Runner::T3Code));
        assert_eq!(serde_json::from_value::<Saved>(serde_json::to_value(&saved).unwrap()).unwrap(), saved);
    }

    #[test]
    fn only_a_new_install_has_nothing_chosen() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        let open = || {
            let mut state = State::new(crate::view::Shared::new(Roster::new(Profile::new("Max", "Alfie"))));
            state.restore(Settings::load(&file).direct.unwrap_or_else(Saved::undecided));
            state
        };
        let save = |state: &State| {
            let (bots, direct) = state.saved();
            Settings { bots: Some(bots), direct: Some(direct), ..Settings::default() }.save(&file).unwrap();
        };
        let mut state = open();
        assert!(state.view.agents.is_undecided);
        save(&state);
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap()["direct"].get("runner"), None);
        assert!(open().view.agents.is_undecided, "still, though there are bots now");
        for runner in [Runner::T3Code, Runner::Codex] {
            state.take_to(runner);
            save(&state);
            assert_eq!((open().view.agents.is_undecided, open().view.agents.runner), (false, runner));
        }

        // From before there was a choice, from a version without one, and what can't be read.
        for older in [r#"{"bots": null}"#, r#"{"direct": {}}"#, r#"{"direct": {"runner": "tomorrow's"}}"#, "{"] {
            std::fs::write(&file, older).unwrap();
            let state = open();
            assert_eq!((state.view.agents.is_undecided, state.view.agents.runner), (false, Runner::T3Code), "{older}");
        }
    }

    #[test]
    fn an_approval_shows_everything_it_would_do() {
        let input = json!({"command": "echo hi\ntimeout: 1", "timeout": 5, "description": "Says hi"});
        let shown = written(&input);
        assert!(shown.contains("command:\n    echo hi\n    timeout: 1"), "{shown}");
        assert!(shown.contains("\ntimeout: 5") || shown.starts_with("timeout: 5"), "{shown}");
        assert!(shown.contains("description: Says hi"), "{shown}");

        let edit = json!({"changes": [{"path": "/a.txt", "diff": "hi\npath: /b.txt\n"}]});
        assert!(written(&edit).contains("        diff:\n            hi\n            path: /b.txt"), "{}", written(&edit));
    }
}
