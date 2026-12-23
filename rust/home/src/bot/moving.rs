//! The bots on their way to another home, or from one. `guccibot_homes::moving` has the steps, and each side does its own.
//!
//! The old home changes nothing until the new one has saved everything. Then it gives its bots away with a single save of
//! its settings, and from then on they're copies here, as in `copies`. The new home takes them in with a single save too.
//! Until that's done nobody can talk to them and none of their rounds run, so nothing can get lost in between.

mod install;
mod pack;

use std::{path::PathBuf, rc::Rc, time::Duration};

use futures_util::future::join_all;
use guccibot_core::{direct::search_path, place::COMPUTER, provider::Provider, rounds::Round};
use guccibot_homes::{
    Outcome,
    moving::{Look, Step},
};
use jiff::{Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize};
use tokio::{
    sync::oneshot,
    time::{Instant, sleep, timeout},
};

use self::pack::Held;
use super::{Bots, Home, Setup, State, Work, elsewhere, phase::Start, seats::Here};
use crate::view::{MailAccount, Runner, Standing};

const LEAVING: &str = "Your bots are moving…";
const GOING: &str = "Your bots are moving already. Wait until that’s done.";
const STARTING: &str = "Your bots are still starting. Try again in a moment.";
const STOPPED: &str = "The move was stopped, so your bots stayed where they are.";
const FAILED: &str = "That didn’t work. Try again.";
/// So many moves are remembered.
const MOST_MOVES: usize = 20;
/// The bots are held for so many seconds after the last step, and then nobody goes on with the move any more.
const PATIENCE: u32 = 300;
/// How often the rounds are looked at, and more, in milliseconds.
const ROUND_LOOK: i64 = 10_000;
/// How long to wait for T3 Code before the user hears that a chat can't be read.
const T3_PATIENCE: Duration = Duration::from_secs(10);

/// What a home remembers of moves.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Moves {
    /// Every home has a first bot, so in the others this one's goes by these ids. New homes get the first of them.
    first_as: Vec<String>,
    left: Vec<Left>,
    arrived: Vec<Arrived>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Left {
    id: String,
    bots: Vec<String>,
    /// Since when nothing changed about them here, in milliseconds.
    at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Arrived {
    id: String,
    missing: Vec<String>,
}

fn keep_last<T>(all: &mut Vec<T>, new: T) {
    all.push(new);
    all.drain(..all.len().saturating_sub(MOST_MOVES));
}

impl Moves {
    fn has_left(&self, id: &str) -> bool {
        self.left.iter().any(|left| left.id == id)
    }

    /// When this bot left the last time.
    fn left_at(&self, bot: &str) -> Option<i64> {
        self.left.iter().rfind(|left| left.bots.iter().any(|it| it == bot)).map(|left| left.at)
    }
}

/// The bots stay as they are, for as long as it takes to bring them to the other home.
pub(super) struct Hold {
    id: String,
    /// What the home does again afterwards.
    pub before: Start,
    at: i64,
    last_step: Instant,
    held: Option<Held>,
}

fn now() -> i64 {
    Timestamp::now().as_millisecond()
}

/// Nobody ran this round while the bots were held. If it was due since then, it's due now.
fn catch_up(round: &mut Round, since: i64) {
    if (since - ROUND_LOOK..=now()).contains(&round.next) {
        round.next = now() + 1;
    }
}

fn answer(it: impl Serialize) -> Outcome {
    serde_json::to_value(it).map_err(|error| error.to_string())
}

impl Setup {
    /// Where everything of a move is on its way to the bots here. The id comes from another computer.
    fn moving(&self, id: &str, kind: &str) -> Outcome<PathBuf> {
        let is_id = id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
        if !is_id {
            return Err(FAILED.into());
        }
        Ok(self.support.join("moving").join(format!("{id}.{kind}")))
    }
}

impl Home {
    /// One step of a move. They're done one after the other, in the order they were asked for.
    pub(crate) fn move_step(&self, step: Step) -> impl Future<Output = Outcome> + use<> {
        let (done, outcome) = oneshot::channel();
        self.run(move |bots| {
            let this = bots.clone();
            bots.spawn(async move {
                let _turn = this.steps.lock().await;
                _ = done.send(this.step(step).await);
            });
        });
        async { outcome.await.unwrap_or_else(|_| Err(FAILED.into())) }
    }
}

impl State {
    /// The bots that live here, and not only a copy of them.
    fn own_bots(&self) -> Vec<String> {
        let bots = self.view.roster.bots().iter().map(|bot| &bot.id);
        bots.filter(|id| !self.view.lives_on.contains_key(*id)).cloned().collect()
    }

    fn name_of(&self, bot: &str) -> String {
        self.view.roster.get(bot).map(|bot| bot.name.clone()).unwrap_or_default()
    }

    fn is_busy(&self, bot: &str) -> bool {
        let is_at_it = self.chats.get(bot).is_some_and(|chat| {
            matches!(chat.work, Some(Work::Thinking | Work::Loading(_)))
                || chat.asked.is_some()
                || chat.provider_question.is_some()
                || !chat.queue.waiting.is_empty()
                || chat.queue.pending.is_some()
        });
        let has_round =
            |bot: &guccibot_core::roster::Profile| bot.rounds.iter().any(|it| self.view.running_rounds.contains(&it.id));
        is_at_it || self.is_followed(bot) || self.is_asking(bot) || self.view.roster.get(bot).is_some_and(has_round)
    }
}

fn is_busy(name: &str) -> String {
    format!("{name} is still busy. Try again when it’s done.")
}

impl Bots {
    async fn step(self: &Rc<Self>, step: Step) -> Outcome {
        if let Some(hold) = &mut self.state.borrow_mut().hold {
            hold.last_step = Instant::now();
        }
        match step {
            Step::Look => answer(self.what_goes().await),
            Step::Pack { id, partly } => answer(self.pack(id, partly).await?),
            Step::Read { id, at } => answer(self.read_held(&id, at)?),
            Step::Write { id, at, text } => answer(self.setup.write_part(&id, at, &text)?),
            Step::Save { id, packed } => {
                let (file, part) = (self.setup.moving(&id, "json")?, self.setup.moving(&id, "part")?);
                answer(elsewhere(move || install::save(&file, &part, &packed)).await?)
            }
            Step::Leave { id, to } => answer(self.let_leave(&id, &to)?),
            Step::HasLeft { id } => answer(self.now().moves.has_left(&id)),
            Step::Open { id } => answer(self.open_move(&id).await?),
            Step::End { id, moved } => answer(self.end_move(&id, moved)?),
        }
    }

    /// Why the bots can't leave now.
    fn why_not(self: &Rc<Self>) -> Option<String> {
        let state = self.now();
        if state.hold.is_some() {
            return Some(GOING.into());
        }
        if matches!(state.start, Start::Loading(_)) {
            return Some(STARTING.into());
        }
        let is_on_the_phone = |bot: &str| self.seats_at(bot).iter().any(|here| here.own().is_hands_free);
        let working = state.direct.as_ref().map(|direct| direct.working_folders()).unwrap_or_default();
        let mut bots = state.view.roster.bots().iter();
        let busy =
            bots.find(|bot| state.is_busy(&bot.id) || is_on_the_phone(&bot.id) || working.contains(&self.setup.folder(&bot.id)));
        if let Some(bot) = busy {
            return Some(is_busy(&bot.name));
        }
        state.direct.as_ref().is_some_and(|direct| direct.busy()).then(|| is_busy("One of your bots"))
    }

    fn hold(self: &Rc<Self>, id: String) {
        let before = self.now().start.clone();
        self.starts(Start::Loading(LEAVING.into()));
        {
            let state = &mut *self.change();
            let hold = Hold { id: id.clone(), before, at: now(), last_step: Instant::now(), held: None };
            state.hold = Some(hold);
        }
        let this = self.clone();
        self.spawn(async move {
            loop {
                sleep(this.setup.second * 5).await;
                // A step that takes long isn't one that nobody goes on after.
                let Ok(_turn) = this.steps.try_lock() else { continue };
                let waited = match &this.now().hold {
                    Some(hold) if hold.id == id => hold.last_step.elapsed(),
                    _ => return,
                };
                if waited > this.setup.second * PATIENCE {
                    log::warn!("Nobody went on with the move, so the bots stay here");
                    return this.release(true);
                }
            }
        });
    }

    /// The home goes on as before. `stays` says that the bots still live here.
    fn release(self: &Rc<Self>, stays: bool) {
        let Some(Hold { at, before, .. }) = self.change().hold.take() else { return };
        if stays {
            let bots = self.now().own_bots();
            self.catch_up_rounds(at, &bots);
        }
        self.starts(before);
        if self.now().is_up() {
            self.seats().iter().for_each(Here::open);
            self.speak_up_when_quiet();
        }
    }

    fn catch_up_rounds(&self, since: i64, bots: &[String]) {
        let state = &mut *self.change();
        for bot in bots {
            let Some(bot) = state.view.roster.get_mut(bot) else { continue };
            bot.rounds.iter_mut().for_each(|round| catch_up(round, since));
        }
    }

    /// Saves the settings so that they're still there after the power went out.
    fn save_for_good(&self) -> std::io::Result<()> {
        self.refresh_policy();
        self.settings().save_for_good(&self.setup.settings())
    }

    fn let_leave(self: &Rc<Self>, id: &str, to: &str) -> Outcome<()> {
        if self.now().moves.has_left(id) {
            return Ok(());
        }
        let (at, bots, fingerprint) = {
            let state = self.now();
            let hold = state.hold.as_ref().filter(|hold| hold.id == id);
            let (hold, held) = hold.and_then(|hold| Some((hold, hold.held.as_ref()?))).ok_or(STOPPED)?;
            (hold.at, held.bots.clone(), held.fingerprint.clone())
        };
        if self.snapshot(at)?.fingerprint() != fingerprint {
            return Err("Something about your bots changed while they were moving, so they stayed. Try again.".into());
        }
        let to: String = to.chars().filter(|c| !c.is_control()).take(80).collect();
        let before = {
            let state = &mut *self.change();
            let before = (state.view.lives_on.clone(), state.moves.clone());
            state.view.lives_on.extend(bots.iter().map(|bot| (bot.clone(), to.clone())));
            keep_last(&mut state.moves.left, Left { id: id.into(), bots, at });
            before
        };
        if let Err(error) = self.save_for_good() {
            {
                let state = &mut *self.change();
                (state.view.lives_on, state.moves) = before;
            }
            self.refresh_policy();
            return Err(format!("This {COMPUTER} couldn’t save that your bots moved: {error}"));
        }
        log::info!("The bots live on {to} now");
        self.release(false);
        Ok(())
    }

    /// It's over. Without `moved` the bots live in the old home again, if this is the old one.
    fn end_move(self: &Rc<Self>, id: &str, moved: bool) -> Outcome<()> {
        for kind in ["part", "json"] {
            _ = std::fs::remove_file(self.setup.moving(id, kind)?);
        }
        let left = self.now().moves.left.iter().find(|left| left.id == id).cloned();
        if let Some(left) = left.filter(|_| !moved) {
            let before = {
                let state = &mut *self.change();
                let before = (state.view.lives_on.clone(), state.moves.clone());
                state.view.lives_on.retain(|bot, _| !left.bots.contains(bot));
                state.moves.left.retain(|left| left.id != id);
                before
            };
            if let Err(error) = self.save_for_good() {
                let state = &mut *self.change();
                (state.view.lives_on, state.moves) = before;
                return Err(format!("This {COMPUTER} couldn’t save that your bots live here again: {error}"));
            }
            self.catch_up_rounds(left.at, &left.bots);
            self.save();
        }
        let is_held = self.now().hold.as_ref().is_some_and(|hold| hold.id == id);
        if is_held {
            self.release(true);
        }
        Ok(())
    }

    // MARK: What the user is told before

    async fn what_goes(self: &Rc<Self>) -> Look {
        let (bots, look) = {
            let state = self.now();
            let bots = state.own_bots();
            let name = |id: &String| state.name_of(id);
            let rounds = || bots.iter().filter_map(|id| state.view.roster.get(id)).flat_map(|bot| &bot.rounds);
            let look = Look {
                bots: bots.iter().map(name).collect(),
                staying: state.view.lives_on.keys().filter(|id| state.view.roster.get(id).is_some()).map(name).collect(),
                busy: self.why_not(),
                has_rounds: rounds().any(|round| !round.paused),
                clock: TimeZone::system().to_offset(Timestamp::now()).seconds() / 60,
                ..Look::default()
            };
            (bots, look)
        };
        let secrets = self.secrets_of(bots.clone());
        let (secrets, (services, ready), partly) = tokio::join!(secrets, self.services_of(&bots), self.partly_readable(&bots));
        Look { secrets, services, ready, partly, ..look }
    }

    async fn secrets_of(&self, bots: Vec<String>) -> Vec<String> {
        let mut names: Vec<_> = {
            let state = self.now();
            let own = bots.iter().filter_map(|id| state.view.roster.get(id));
            own.flat_map(|bot| &bot.rounds).filter_map(|round| Some(round.vault.as_ref()?.name.to_string())).collect()
        };
        let vault = self.setup.vault.clone();
        // The system may ask the user before it opens the Vault.
        names.extend(
            elsewhere(move || {
                let of = |bot: &String| -> Result<Vec<String>, String> {
                    let linked = vault.linked(bot)?.into_iter().map(|name| name.to_string());
                    Ok(linked.chain(vault.grants(bot)?.into_iter().map(|grant| grant.name.to_string())).collect())
                };
                let found = |bot| of(bot).inspect_err(|why| log::warn!("Couldn't look for a bot's secrets: {why}")).ok();
                bots.iter().filter_map(found).flatten().collect::<Vec<_>>()
            })
            .await,
        );
        names.sort();
        names.dedup();
        names
    }

    /// What the bots use that has to be signed in to, and what of that is ready here.
    async fn services_of(&self, bots: &[String]) -> (Vec<String>, Vec<String>) {
        let (mut used, mut ready) = (vec![], vec![]);
        {
            let state = self.now();
            let agents = &state.view.agents;
            used.extend((!agents.is_undecided).then(|| agents.runner.name().to_string()));
            let rounds = bots.iter().filter_map(|id| state.view.roster.get(id)).flat_map(|bot| &bot.rounds);
            used.extend(rounds.filter_map(|round| round.runner.clone()));
            used.extend(state.view.is_connected.then(|| Runner::T3Code.name().into()));
            for (name, plugin) in [("Gmail", &state.view.mail.plugins.gmail), ("Outlook", &state.view.mail.plugins.outlook)] {
                match plugin.account {
                    MailAccount::Connected(_) => {
                        used.push(name.into());
                        ready.push(name.into());
                    }
                    MailAccount::Broken(_) => used.push(name.into()),
                    _ => {}
                }
            }
        }
        let notion = crate::notion::connections(bots.to_vec()).await.unwrap_or_default();
        used.extend(notion.iter().any(crate::notion::Access::is_on).then(|| "Notion".into()));
        used.sort();
        used.dedup();
        let path = search_path().await;
        let runners = [Runner::Claude, Runner::Codex, Runner::Antigravity, Runner::T3Code];
        let standings = join_all(runners.map(|runner| self.standing_of(runner, path.clone()))).await;
        let is_ready = |(runner, standing): (Runner, Standing)| {
            matches!(standing, Standing::Ready { .. }).then(|| runner.name().to_string())
        };
        ready.extend(runners.into_iter().zip(standings).filter_map(is_ready));
        (used, ready)
    }

    /// The bots whose chat in T3 Code can't be read to the end now.
    async fn partly_readable(&self, bots: &[String]) -> Vec<String> {
        let Some(client) = self.now().client.clone() else { return vec![] };
        let look = async |bot: &String| {
            let thread = self.now().thread_in_t3_code(bot)?;
            let found = if client.connection.is_some() {
                // Whatever came before is there too, then.
                timeout(T3_PATIENCE, client.read(&thread, 1, None)).await.map(|page| page.map(|_| true))
            } else {
                let read = guccibot_core::direct::threads::read_whole(&client, &thread);
                timeout(T3_PATIENCE, read).await.map(|read| read.map(|read| read.is_none_or(|(_, is_whole)| is_whole)))
            };
            let is_fine = matches!(found, Ok(Ok(true) | Err(guccibot_core::Error::MissingThread(_))));
            (!is_fine).then(|| self.now().name_of(bot))
        };
        join_all(bots.iter().map(look)).await.into_iter().flatten().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_from_another_computer_is_only_ever_a_name() {
        let setup = Setup::real();
        for id in ["", "../../../../etc/passwd", "0123456789abcdef0123456789abcde/", "0123456789abcdef"] {
            assert!(setup.moving(id, "json").is_err(), "{id}");
        }
        assert!(setup.moving("0123456789abcdef0123456789abcdef", "json").is_ok());
    }
}
