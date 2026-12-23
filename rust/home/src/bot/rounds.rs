mod task;
mod voice;

pub(super) use voice::Proposal;

use std::{rc::Rc, time::Duration};

use super::{Bots, Doing, seats::Here};
use crate::view::Attention;
use guccibot_core::{
    orders::ThreadRef,
    roster::Profile,
    rounds::{Round, RoundAccess, RunPlace, Schedule, Source, Threads},
    vault::Grant,
    watcher::Watch,
};
use jiff::Timestamp;

fn now() -> i64 {
    Timestamp::now().as_millisecond()
}

impl Bots {
    /// Whether the bot's rounds are this computer's to run, and not those of the computer it was copied from.
    fn owns(&self, id: &str) -> bool {
        let state = self.now();
        // One that's due while the bots are leaving waits, and runs where they live after that.
        #[cfg(feature = "direct")]
        if state.hold.is_some() {
            return false;
        }
        state.view.roster.get(id).is_some() && !state.view.lives_on.contains_key(id)
    }
}

impl Here {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn save_round(
        &self, id: &str, key: Option<String>, name: &str, source: Source, minutes: u32, schedule: Option<Schedule>,
        run_in: RunPlace, consent: Option<(&str, Threads, Option<Grant>, RoundAccess)>,
    ) {
        let Some(mut new) = Round::new_with_schedule(name, source, minutes, schedule, now()) else {
            self.problem("Check the round name, instructions and schedule.");
            return;
        };
        new.run_in = run_in;
        self.store_round(id, key, new, consent);
    }

    fn store_round(
        &self, id: &str, key: Option<String>, mut new: Round, consent: Option<(&str, Threads, Option<Grant>, RoundAccess)>,
    ) {
        if !self.owns(id) {
            return;
        }
        if key.as_ref().is_some_and(|key| self.now().view.running_rounds.contains(key)) {
            return;
        }
        if matches!(new.source, Source::Task(_)) {
            let Some((runner, threads, vault, mut access)) = consent.filter(|(runner, ..)| task::is_runner(runner)) else {
                self.problem("Review the task and confirm which runner may run it unattended.");
                return;
            };
            if access
                .folder
                .as_ref()
                .is_some_and(|path| !std::path::Path::new(path).is_absolute() || path.contains(char::is_control))
            {
                self.problem("Choose an absolute path for the command folder.");
                return;
            }
            if runner == "Codex" && key.is_none() {
                access.web_search = true;
            }
            new.access = access;
            new.runner = Some(runner.to_owned());
            new.threads = threads;
            new.vault = vault;
            if (new.access.mode == guccibot_core::rounds::RoundMode::Project
                || new.access.allow_subagents
                || (new.access.web_search && new.runner.as_deref() != Some("Codex"))
                || new.access.retries > 2)
                && let Err(reason) = self.preflight(id, &new)
            {
                self.problem(reason);
                return;
            }
        }
        let mut orphaned_thread = None;
        self.edit(id, |bot| {
            if let Some(key) = key {
                if let Some(old) = bot.rounds.iter_mut().find(|r| r.id == key) {
                    let old_thread = old.thread.clone();
                    new.inherit_history(old);
                    if new.thread != old_thread {
                        orphaned_thread = old_thread;
                    }
                    new.id = key;
                    new.paused = old.paused;
                    *old = new;
                }
            } else {
                bot.rounds.push(new);
            }
        });
        #[cfg(feature = "direct")]
        if let Some(thread) = orphaned_thread
            && let Some(direct) = self.now().direct.clone()
        {
            direct.forget_thread(&thread);
        }
    }
}

impl Bots {
    pub(super) fn switch_round(&self, id: &str, key: &str, paused: bool) {
        if self.owns(id) && !self.now().view.running_rounds.contains(key) {
            self.edit(id, |bot| {
                if let Some(r) = bot.rounds.iter_mut().find(|r| r.id == key) {
                    r.pause(paused, now())
                }
            });
        }
    }

    pub(super) fn remove_round(&self, id: &str, key: &str) {
        if self.owns(id) && !self.now().view.running_rounds.contains(key) {
            let mut removed_thread = None;
            self.edit(id, |bot| {
                if let Some(pos) = bot.rounds.iter().position(|r| r.id == key) {
                    removed_thread = bot.rounds.remove(pos).thread;
                }
            });
            #[cfg(feature = "direct")]
            if let Some(thread) = removed_thread
                && let Some(direct) = self.now().direct.clone()
            {
                direct.forget_thread(&thread);
            }
        }
    }

    pub(super) fn schedule_rounds(self: &Rc<Self>) {
        self.report_interrupted_tasks();
        let this = self.clone();
        self.spawn(async move {
            let mut previous = now();
            loop {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let time = now();
                let due: Vec<_> = {
                    let state = this.now();
                    state
                        .view
                        .roster
                        .bots()
                        .iter()
                        .flat_map(|b| b.rounds.iter().filter(|r| r.due(time)).map(|r| (b.id.clone(), r.id.clone())))
                        .collect()
                };
                for (id, key) in due {
                    this.dispatch_round(&id, &key, Some(previous));
                }
                previous = time;
                this.seats().iter().for_each(Here::speak_round);
            }
        });
    }

    pub(super) fn run_round(self: &Rc<Self>, id: &str, key: &str) {
        self.dispatch_round(id, key, None);
    }

    fn dispatch_round(self: &Rc<Self>, id: &str, key: &str, previous: Option<i64>) {
        if !self.owns(id) || self.now().view.running_rounds.contains(key) {
            return;
        }
        let (round, threads, provider) = {
            let mut state = self.change();
            let Some(bot) = state.view.roster.get(id) else { return };
            let Some(round) = bot.rounds.iter().find(|r| r.id == key).cloned() else { return };
            let threads: Vec<_> = match round.source {
                Source::Task(_) => {
                    drop(state);
                    return self.run_task(id, round, previous);
                }
                Source::Usage => Vec::new(),
                _ if previous.is_some() && state.provider().is_none() => return,
                Source::Activity => bot.thread.iter().map(|id| ThreadRef { id: id.clone(), environment: None }).collect(),
                Source::PullRequests => state
                    .labels
                    .iter()
                    .filter(|label| label.owner.as_deref() == Some(id))
                    .map(|label| label.thread.clone())
                    .collect(),
                Source::Watched => state
                    .watches
                    .as_ref()
                    .and_then(|v| serde_json::from_value::<Vec<Watch>>(v.clone()).ok())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|w| w.owner.as_deref() == Some(id))
                    .map(|w| w.thread)
                    .collect(),
            };
            state.view.running_rounds.insert(key.to_string());
            (round, threads, state.provider())
        };
        let this = self.clone();
        let id = id.to_owned();
        self.spawn(async move {
            let started = now();
            let check = async {
                if round.source == Source::Usage {
                    let report = crate::usage::snapshot(&this.setup.t3_home).await;
                    return Ok((report.text, report.low, false));
                }
                if round.source == Source::PullRequests {
                    let connection = this.now().connection().ok_or("Connect to T3 Code in Plugins.")?;
                    return guccibot_core::rounds_pr::check(&connection, &threads).await;
                }
                let mut runs = vec![];
                let mut statuses = vec![];
                let mut problem = false;
                for thread in threads {
                    let snapshot = provider
                        .as_ref()
                        .ok_or("Waiting for the bot to connect.")?
                        .show(&thread, 1)
                        .await
                        .inspect_err(|error| log::warn!("Couldn't read a thread's status for a round: {error}"))
                        .map_err(|_| "Couldn't read thread status.")?;
                    let info = snapshot.thread;
                    let status =
                        if info.pending_request_count.unwrap_or(0) > 0 { "needs an answer" } else { info.status.as_str() };
                    problem |= matches!(status, "failed" | "needs an answer" | "interrupted");
                    runs.push(format!("{}:{}", thread.id, info.latest_run_id.unwrap_or_default()));
                    statuses.push(match round.source {
                        Source::Activity => format!("Latest turn: {status}."),
                        _ => format!(
                            "{}: {status}",
                            info.title.as_deref().unwrap_or("Thread").chars().take(80).collect::<String>()
                        ),
                    });
                }
                let text = match round.source {
                    Source::Activity if statuses.is_empty() => "No conversation yet.".into(),
                    Source::Watched if statuses.is_empty() => "No watched threads.".into(),
                    _ => statuses.join(", "),
                };
                Ok((text, runs, problem))
            };
            let report = tokio::time::timeout(Duration::from_secs(60), check).await.unwrap_or(Err("Check timed out."));
            if let Err(why) = &report {
                log::warn!("A round on {:?} failed: {why}", round.source);
            }
            this.change().view.running_rounds.remove(&round.id);
            if !this.owns(&id) {
                return;
            }
            let failed = report.is_err();
            let mut completed = None;
            this.edit(&id, |bot| {
                if let Some(r) = bot.rounds.iter_mut().find(|r| **r == round) {
                    let announce = r.finish_check(started, now(), report);
                    completed = Some((r.clone(), announce));
                }
            });
            let Some((round, announce)) = completed else { return };
            if round.source != Source::Usage || previous.is_none() || announce {
                this.record_round(&id, &round, failed);
            }
            if announce {
                this.notice(&id, Attention::Finished);
                let speech = if round.source == Source::Usage && !failed {
                    "A plan limit has 10 percent or less left. Check Rounds for details.".into()
                } else {
                    format!("{}: {}", round.name, round.result)
                };
                this.change_at(&id, |own| {
                    if own.likes.speaks_up && own.is_hands_free {
                        own.round_speech.push((id.clone(), round.id.clone(), speech.clone()));
                    }
                });
            }
        });
    }
}

impl Here {
    fn speak_round(&self) {
        let bot = self.current();
        if !self.is_quiet() || self.now().is_asked(&bot) {
            return;
        }
        let Some((id, key, text)) = self.seat.change_own().round_speech.pop() else { return };
        let is_there = |bot: &Profile| bot.rounds.iter().any(|round| round.id == key);
        let is_wanted = self.own().talks_with(&id) && self.own().likes.speaks_up;
        if !is_wanted || !self.now().view.roster.get(&id).is_some_and(is_there) {
            return;
        }
        self.does(Doing::Speaking);
        self.start_doing(async move |this| {
            this.start_reply();
            this.say_aloud(&text);
            this.finish_talking().await;
            this.settle();
            Ok(())
        });
    }
}
