use std::{rc::Rc, time::Duration};

use super::Bots;
use crate::view::{Attention, Phase};
use jiff::Timestamp;
use t3bot_core::{
    brain::Kind,
    orders::ThreadRef,
    rounds::{Round, Source},
    watcher::Watch,
};

fn now() -> i64 {
    Timestamp::now().as_millisecond()
}

impl Bots {
    fn owns(&self, id: &str) -> bool {
        let state = self.now();
        state.view.roster.get(id).is_some_and(|bot| bot.home.is_none()) && state.ledger.home(id).is_none()
    }

    pub(super) fn save_round(&self, id: &str, key: Option<String>, name: &str, source: Source, minutes: u32) {
        if !self.owns(id) {
            return;
        }
        let Some(mut new) = Round::new(name, source, minutes, now()) else { return };
        self.edit(id, |bot| {
            if let Some(key) = key {
                if let Some(old) = bot.rounds.iter_mut().find(|r| r.id == key) {
                    new.id = key;
                    new.paused = old.paused;
                    *old = new;
                }
            } else {
                bot.rounds.push(new);
            }
        });
    }

    pub(super) fn switch_round(&self, id: &str, key: &str, paused: bool) {
        if self.owns(id) {
            self.edit(id, |bot| {
                if let Some(r) = bot.rounds.iter_mut().find(|r| r.id == key) {
                    r.pause(paused, now())
                }
            });
        }
    }

    pub(super) fn remove_round(&self, id: &str, key: &str) {
        if self.owns(id) {
            self.edit(id, |bot| bot.rounds.retain(|r| r.id != key));
        }
    }

    pub(super) fn schedule_rounds(self: &Rc<Self>) {
        let this = self.clone();
        self.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let time = now();
                let due: Vec<_> = {
                    let state = this.now();
                    if state.provider().is_none() {
                        continue;
                    }
                    state
                        .view
                        .roster
                        .bots()
                        .iter()
                        .flat_map(|b| b.rounds.iter().filter(|r| r.due(time)).map(|r| (b.id.clone(), r.id.clone())))
                        .collect()
                };
                for (id, key) in due {
                    this.run_round(&id, &key);
                }
                this.speak_round();
            }
        });
    }

    pub(super) fn run_round(self: &Rc<Self>, id: &str, key: &str) {
        if !self.owns(id) {
            return;
        }
        let (round, threads, provider) = {
            let mut state = self.state.borrow_mut();
            let Some(bot) = state.view.roster.get(id) else { return };
            let Some(round) = bot.rounds.iter().find(|r| r.id == key).cloned() else { return };
            let threads: Vec<_> = match round.source {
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
            if !state.running_rounds.insert(key.to_string()) {
                return;
            }
            (round, threads, state.provider())
        };
        let this = self.clone();
        let id = id.to_owned();
        self.spawn(async move {
            let check = async {
                if round.source == Source::PullRequests {
                    let connection = this.now().connection().ok_or("Connect to T3 Code in Settings.")?;
                    return t3bot_core::rounds_pr::check(&connection, &threads).await;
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
                        Source::Watched | Source::PullRequests => format!(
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
            this.state.borrow_mut().running_rounds.remove(&round.id);
            if !this.owns(&id) {
                return;
            }
            let mut notice = None;
            this.edit(&id, |bot| {
                if let Some(r) = bot.rounds.iter_mut().find(|r| **r == round)
                    && r.finish(now(), report)
                {
                    notice = Some(format!("{}: {}", r.name, r.result));
                }
            });
            if let Some(text) = notice {
                this.notice(&id, Attention::Finished);
                let mut state = this.change();
                if state.current() == id {
                    state.add_line(Kind::News(round.name.clone()), &text, vec![]);
                    if state.view.speaks_up && state.view.is_hands_free {
                        state.round_speech.push((id, round.id, text));
                    }
                }
            }
        });
    }

    fn speak_round(self: &Rc<Self>) {
        if !self.is_quiet() || self.now().asked.is_some() {
            return;
        }
        let text = {
            let mut state = self.state.borrow_mut();
            let Some((id, key, text)) = state.round_speech.pop() else { return };
            let bot = state.view.roster.current();
            if !state.view.is_hands_free || !state.view.speaks_up || bot.id != id || !bot.rounds.iter().any(|r| r.id == key) {
                return;
            }
            text
        };
        self.change().view.phase = Phase::Speaking;
        self.start_turn(async move |this| {
            if let Ok(mouth) = &this.now().mouth {
                mouth.start_reply();
            }
            this.say_aloud(&text);
            this.finish_talking().await;
            this.settle();
            Ok(())
        });
    }
}

#[derive(Clone, Debug)]
pub(super) struct Proposal {
    pub speaker: String,
    pub question: String,
    target: String,
    command: Command,
}

#[derive(Clone, Debug)]
enum Command {
    Save(Option<String>, String, Source, u32),
    Switch(String, bool),
    Remove(String),
    Run(String),
}

impl Bots {
    pub(super) fn confirm_round(self: &Rc<Self>, proposal: &Proposal) {
        let id = &proposal.target;
        match &proposal.command {
            Command::Save(key, name, source, minutes) => self.save_round(id, key.clone(), name, *source, *minutes),
            Command::Switch(key, paused) => self.switch_round(id, key, *paused),
            Command::Remove(key) => self.remove_round(id, key),
            Command::Run(key) => self.run_round(id, key),
        }
    }

    pub(super) fn spoken_round(self: &Rc<Self>, words: &str) -> bool {
        let roster = self.now().view.roster.clone();
        let lower = words.trim().trim_end_matches(['.', '?', '!']).to_lowercase();
        let (target, request) = lower
            .split_once(',')
            .and_then(|(name, request)| roster.named(name.trim()).map(|b| (b, request.trim())))
            .unwrap_or((roster.current(), lower.as_str()));
        let Some((mut text, mut command)) = interpret(target, request) else { return false };
        if !self.owns(&target.id) {
            text = format!("Manage {}'s rounds on its home computer.", target.name);
            command = None;
        }
        let proposal = command.map(|command| Proposal {
            speaker: roster.current().id.clone(),
            target: target.id.clone(),
            question: text.clone(),
            command,
        });
        self.change().add_line(Kind::User, words, vec![]);
        self.change().view.phase = Phase::Thinking;
        self.start_turn(async move |this| {
            let aloud = this.now().view.is_hands_free;
            if let Ok(mouth) = &this.now().mouth {
                mouth.start_reply();
            }
            if let Some(proposal) = proposal {
                this.ask_about(super::Asked::Round(proposal), &[text], aloud);
            } else {
                this.change().add_line(Kind::Reply, &text, vec![]);
                if aloud {
                    this.change().view.phase = Phase::Speaking;
                    this.say_aloud(&text);
                }
            }
            this.finish_talking().await;
            this.settle();
            Ok(())
        });
        true
    }
}

fn interpret(bot: &t3bot_core::roster::Profile, request: &str) -> Option<(String, Option<Command>)> {
    let name = &bot.name;
    let rounds = &bot.rounds;
    if matches!(request, "what rounds are running" | "list rounds" | "list my rounds" | "show rounds") {
        let list = rounds
            .iter()
            .map(|r| format!("{}, every {} minutes{}", r.name, r.minutes, if r.paused { ", paused" } else { "" }))
            .collect::<Vec<_>>()
            .join(". ");
        return Some((
            if list.is_empty() { format!("{name} has no rounds.") } else { format!("{name}'s rounds. {list}.") },
            None,
        ));
    }
    let find = |title: &str| rounds.iter().filter(|r| r.name.to_lowercase() == title).collect::<Vec<_>>();
    if let Some((title, interval)) = request.rsplit_once(" every ") {
        if !matches!(title, "sweep" | "watcher" | "check activity" | "check watched threads" | "check pull requests")
            && !title.split_whitespace().any(|w| w == "round")
            && find(title).is_empty()
        {
            return None;
        }
        let title = title
            .trim_start_matches("add ")
            .trim_start_matches("change ")
            .trim_start_matches("round ")
            .trim_end_matches(" to")
            .trim();
        let (count, unit) = interval.split_once(' ').unwrap_or(("1", interval));
        let count = match count {
            "one" | "an" | "a" => Some(1u32),
            "two" => Some(2),
            n => n.parse().ok(),
        };
        let scale = match unit.trim_end_matches('s') {
            "minute" => 1,
            "hour" => 60,
            "day" => 1440,
            _ => 0,
        };
        let minutes = count.unwrap_or_default().saturating_mul(scale);
        if title.is_empty() || title.chars().count() > 60 || !(1..=10080).contains(&minutes) {
            return Some(("Use a round name and an interval between one minute and seven days.".into(), None));
        }
        let existing = find(title);
        if existing.len() > 1 {
            return Some(("More than one round has that name. Choose one in Rounds.".into(), None));
        }
        let old = existing.first();
        let source = old.map_or_else(
            || {
                if title.contains("pull request") {
                    Source::PullRequests
                } else if title.contains("watch") {
                    Source::Watched
                } else {
                    Source::Activity
                }
            },
            |r| r.source,
        );
        let what = match source {
            Source::Watched => "watched threads",
            Source::Activity => "bot activity",
            Source::PullRequests => "pull requests",
        };
        let how = if old.is_some() { "Change" } else { "Add" };
        return Some((
            format!("{how} {title} for {name} to report on {what} every {interval} while T3Bot is open?"),
            Some(Command::Save(old.map(|r| r.id.clone()), title.into(), source, minutes)),
        ));
    }
    let (verb, title) = request.split_once(' ')?;
    if !matches!(verb, "pause" | "resume" | "delete" | "remove" | "run") {
        return None;
    }
    let title = title.trim_start_matches("the ").trim_start_matches("round ").trim_end_matches(" now").trim_end_matches(" round");
    let matches = find(title);
    let [r] = matches.as_slice() else {
        return (request.split_whitespace().any(|w| w == "round") || matches.len() > 1)
            .then(|| ("I couldn't identify one round with that name.".into(), None));
    };
    let key = r.id.clone();
    let command = match verb {
        "pause" | "resume" => Command::Switch(key, verb == "pause"),
        "run" => Command::Run(key),
        _ => Command::Remove(key),
    };
    Some((format!("Should I {verb} the {} round for {name}?", r.name), Some(command)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordinary_speech_is_left_to_the_bot() {
        let bot = t3bot_core::roster::Profile::new("Janitor", "Harper");
        for text in ["rename it in every file", "run the tests every day", "remove the background", "run around the block"] {
            assert!(interpret(&bot, text).is_none());
        }
        assert!(interpret(&bot, "sweep every 2 hours").unwrap().1.is_some());
    }
}
