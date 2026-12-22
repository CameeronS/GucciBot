use std::rc::Rc;

use super::super::{Asked, Bots};
use crate::view::Phase;
use guccibot_core::{
    brain::Kind,
    roster::Profile,
    rounds::{Round, Schedule, Source, Threads, Weekday},
};

#[derive(Clone, Debug, PartialEq)]
pub(in crate::bot) struct Proposal {
    pub speaker: String,
    pub question: String,
    words: String,
    target: String,
    command: Command,
}

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Save(Option<Box<Round>>, String, Source, Threads, u32),
    Weekly { round: Box<Round>, runner: String },
    Switch(Box<Round>, bool),
    Remove(Box<Round>),
    Run(Box<Round>),
}

struct WeeklySkill {
    day: Weekday,
    task: String,
}

impl WeeklySkill {
    fn parse(words: &str) -> Option<Self> {
        let (every, rest) = words.trim().split_once(char::is_whitespace)?;
        if !every.eq_ignore_ascii_case("every") {
            return None;
        }
        let (day, rest) = rest.trim_start().split_once(char::is_whitespace)?;
        let day = Weekday::parse(day.trim_end_matches(','))?;
        let (run, task) = rest.trim_start().split_once(char::is_whitespace)?;
        let task = task.trim().trim_end_matches(['.', '!', '?']);
        (run.eq_ignore_ascii_case("run") && task.starts_with('/')).then(|| Self { day, task: task.into() })
    }

    fn project(&self) -> Result<Option<&str>, String> {
        let Some((before, after)) = self.task.split_once('@') else { return Ok(None) };
        let mut words = before.split_whitespace().skip(1);
        if !words.next().is_some_and(|word| word.eq_ignore_ascii_case("on")) || words.next().is_some() || after.contains('@') {
            return Err("Use one project after the skill, like “Every Sunday, run /audit on @GucciBot”.".into());
        }
        let name = match after.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').map(|(name, _)| name),
            None => after.split_whitespace().next().map(|name| name.trim_end_matches(',')),
        };
        name.filter(|name| !name.is_empty()).map(Some).ok_or_else(|| "Choose a project after @.".into())
    }
}

impl Bots {
    pub(in crate::bot) fn confirm_round(self: &Rc<Self>, proposal: &Proposal) {
        let id = &proposal.target;
        let current = match &proposal.command {
            Command::Weekly { round, runner } => {
                self.now().current() == id
                    && self.owns(id)
                    && self.task_runner() == Some(runner.as_str())
                    && !self.now().view.roster.current().rounds.iter().any(|r| r.name.eq_ignore_ascii_case(&round.name))
            }
            _ => self.propose_round(&proposal.words).and_then(|(_, p)| p).as_ref() == Some(proposal),
        };
        if !current {
            self.change().add_line(Kind::Reply, "The bot or round changed. I made no changes. Please ask again.", vec![]);
            return;
        }
        match &proposal.command {
            Command::Save(old, name, source, threads, minutes) => {
                let key = old.as_ref().map(|r| r.id.clone());
                let own = old.as_ref().and_then(|r| r.runner.as_deref());
                let consent = own.or(self.task_runner()).map(|runner| (runner, *threads, None, Default::default()));
                self.save_round(id, key, name, source.clone(), *minutes, None, Default::default(), consent)
            }
            Command::Weekly { round, runner } => {
                let mut new = round.as_ref().clone();
                new.advance(super::now());
                self.store_round(id, None, new, Some((runner, Threads::None, None, round.access.clone())));
            }
            Command::Switch(r, paused) => self.switch_round(id, &r.id, *paused),
            Command::Remove(r) => self.remove_round(id, &r.id),
            Command::Run(r) => self.run_round(id, &r.id),
        }
    }

    fn propose_round(&self, words: &str) -> Option<(String, Option<Proposal>)> {
        let state = self.now();
        let roster = &state.view.roster;
        let request = words.trim().trim_end_matches(['.', '?', '!']);
        let address = request.split_once(',');
        let named = |name: &str| roster.named(name.trim().trim_start_matches('@'));
        let addressed = address.and_then(|(name, rest)| named(name).map(|b| (b, rest.trim()))).or_else(|| {
            request
                .match_indices(' ')
                .take(30)
                .filter_map(|(at, _)| {
                    let (name, rest) = request.split_at(at);
                    named(name).map(|b| (b, rest.trim()))
                })
                .last()
        });
        let (target, request) = addressed.unwrap_or((roster.current(), request));
        let runner = self.task_runner();
        let Some((text, command)) = interpret(target, request, runner) else {
            if addressed.is_none()
                && let Some((_, rest)) = address
                && interpret(target, rest.trim(), runner).is_some()
            {
                return Some(("I couldn't find that bot. Select the bot first.".into(), None));
            }
            return None;
        };
        if addressed.is_some() && roster.bots().iter().any(|b| b.id != target.id && roster.named(&b.name) == Some(target)) {
            return Some(("More than one bot has that name. Select the bot first.".into(), None));
        }
        if !self.owns(&target.id) {
            return Some((format!("Manage {}'s rounds on its home computer.", target.name), None));
        }
        if let Some(old) = command.as_ref().and_then(Command::previous)
            && state.view.running_rounds.contains(&old.id)
        {
            return Some(("Wait for this run to finish, then ask again.".into(), None));
        }
        if command.as_ref().and_then(Command::previous).is_some_and(|r| r.vault.is_some())
            && !matches!(command, Some(Command::Switch(_, true)))
        {
            return Some(("Open Rounds to manage a task that uses the Vault.".into(), None));
        }
        if command.as_ref().and_then(Command::previous).is_some_and(|r| r.access != Default::default())
            && !matches!(command, Some(Command::Switch(_, true) | Command::Remove(_)))
        {
            return Some(("Open Rounds to review this task’s custom permissions before changing or running it.".into(), None));
        }
        let proposal = command.map(|command| Proposal {
            speaker: roster.current().id.clone(),
            words: words.to_owned(),
            target: target.id.clone(),
            question: text.clone(),
            command,
        });
        Some((text, proposal))
    }

    async fn weekly_proposal(&self, words: &str, request: WeeklySkill) -> Result<Proposal, String> {
        let project = request.project()?;
        let day = request.day;
        let task = &request.task;
        let id = self.now().current().to_owned();
        if !self.owns(&id) {
            return Err("Schedule this round on the bot’s home computer.".into());
        }
        let runner = self.task_runner().ok_or(super::task::CHOOSE_RUNNER)?;
        let Some((skill, false)) = crate::bot::skills::command(task) else {
            return Err("Choose a slash skill to schedule.".into());
        };
        if self.shelf(&self.now(), &id, Some(runner)).find(&skill, false)?.is_none() {
            return Err(format!("I couldn’t find /{skill}. Install or import the skill for this bot first."));
        }
        let (name, folder) = if let Some(project) = project {
            let connection = self.now().connection().ok_or("Connect to T3 Code to look up that project.")?;
            let path = guccibot_core::shelf::project_folder(&connection, project).await.map_err(|e| e.to_string())?;
            let root = std::path::Path::new(&path);
            if !root.is_absolute() || path.contains(char::is_control) || !root.is_dir() {
                return Err(format!("I can’t open the local folder for @{project}. Check its path in T3 Code."));
            }
            (format!("{skill} · @{project} · {day:?}"), Some(path))
        } else {
            (format!("{skill} · {day:?}"), None)
        };
        let state = self.now();
        let bot = state.view.roster.current();
        if bot.id != id || self.task_runner() != Some(runner) {
            return Err("The selected bot or runner changed. Please ask again.".into());
        }
        if bot.rounds.iter().any(|r| r.name.eq_ignore_ascii_case(&name)) {
            return Err(format!("You already have “{name}”. Edit it in Rounds."));
        }
        let now = super::now();
        let mut round = Round::new(&name, Source::Task(task.clone()), 10080, now)
            .ok_or("Use a shorter skill name, project name or instruction.")?;
        round.schedule_weekly(day, now);
        round.access.folder = folder;
        let location = round.access.folder.as_ref().map_or_else(String::new, |path| format!(" in {path}"));
        let question = format!(
            "Every {day:?} at 9:00 AM local time, {} will run “{task}”{location} with {runner} while GucciBot is open. \
             This uses your plan and can change files under the bot’s permissions. Schedule this round? Reply yes or no.",
            bot.name
        );
        let command = Command::Weekly { round: Box::new(round), runner: runner.into() };
        Ok(Proposal { speaker: id.clone(), target: id, words: words.into(), question, command })
    }

    pub(in crate::bot) fn round_request(self: &Rc<Self>, words: &str, spoken: bool) -> bool {
        enum Request {
            Weekly(WeeklySkill),
            Spoken(String, Option<Proposal>),
        }
        let request = match WeeklySkill::parse(words) {
            Some(skill) => Request::Weekly(skill),
            None if spoken => {
                let Some((text, proposal)) = self.propose_round(words) else { return false };
                Request::Spoken(text, proposal)
            }
            None => return false,
        };
        let words = words.to_owned();
        {
            let mut state = self.change();
            state.add_line(Kind::User, &words, vec![]);
            state.view.phase = Phase::Thinking;
            if !spoken && state.view.draft.pending.take().is_none() {
                state.view.draft.clear();
            }
        }
        self.start_turn(async move |this| {
            let (text, proposal) = match request {
                Request::Spoken(text, proposal) => (text, proposal),
                Request::Weekly(skill) => match this.weekly_proposal(&words, skill).await {
                    Ok(p) => (p.question.clone(), Some(p)),
                    Err(why) => (why, None),
                },
            };
            let aloud = this.now().view.is_hands_free;
            if let Ok(mouth) = &this.now().mouth {
                mouth.start_reply();
            }
            if let Some(proposal) = proposal {
                this.ask_about(Asked::Round(proposal), &[text], aloud);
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

impl Command {
    fn previous(&self) -> Option<&Round> {
        match self {
            Self::Save(old, ..) => old.as_deref(),
            Self::Weekly { .. } => None,
            Self::Switch(r, _) | Self::Remove(r) | Self::Run(r) => Some(r),
        }
    }
}

/// What the instructions need from T3 Code. The readback says it, so the user's yes covers it.
fn threads_for(task: &str) -> Threads {
    let lower = task.to_lowercase().replace('’', "'");
    let words = lower.split(|c: char| !c.is_alphanumeric() && c != '\'').collect::<Vec<_>>().join(" ");
    let has = |any: &[&str]| any.iter().any(|it| format!(" {words} ").contains(&format!(" {it} ")));
    if !has(&["thread", "threads", "t3 code"]) {
        Threads::None
    } else if has(&["continue", "resume", "restart", "go on"]) && !has(&["don't", "do not", "never", "without"]) {
        Threads::Continue
    } else {
        Threads::Read
    }
}

fn task_question(name: &str, task: &str, threads: Threads, runner: &str, interval: &str, action: &str) -> String {
    let access = match threads {
        Threads::None => "",
        Threads::Read => "It can read your T3 Code threads. ",
        Threads::Continue => {
            "It can read your T3 Code threads and continue ones that stopped with an error, also on another model. "
        }
    };
    let publishing = if runner == "Antigravity" {
        "Check Antigravity’s own permissions before scheduling."
    } else {
        "It always asks before publishing."
    };
    let limit = match runner {
        "Codex" => "Codex can run shell commands through GucciBot. ",
        "Antigravity" => "Antigravity permission requests need your approval each time. ",
        _ => "",
    };
    format!(
        "{name}'s instruction for {runner} is “{task}”. The schedule is every {interval} while GucciBot is open. \
         Each run uses your plan and may change or delete files unattended. \
         If a command needs approval, the round waits up to an hour. {publishing} \
         {access}{limit}{action}?"
    )
}

fn schedule(words: &str, existing: bool) -> Option<(&str, Option<&str>)> {
    let lower = words.to_ascii_lowercase();
    for prefix in ["add round ", "change round ", "round "] {
        if let Some(after) = lower.strip_prefix(prefix) {
            let rest = &words[prefix.len()..];
            if let Some(at) = after.find(" to ") {
                return Some((rest[..at].trim(), Some(rest[at + 4..].trim())));
            }
            return Some((rest[..after.trim_end_matches(" to").len()].trim(), None));
        }
    }
    for prefix in ["schedule task ", "add task ", "run task ", "task "] {
        if lower.starts_with(prefix) {
            let task = words[prefix.len()..].trim();
            return Some((task, Some(task)));
        }
    }
    for prefix in ["run the ", "run ", "use the ", "use "] {
        if let Some(skill) = lower.strip_prefix(prefix).and_then(|rest| rest.strip_suffix(" skill")) {
            return Some((&words[prefix.len()..prefix.len() + skill.len()], Some(words)));
        }
    }
    (existing
        || matches!(
            lower.as_str(),
            "sweep"
                | "watcher"
                | "check activity"
                | "check watched threads"
                | "check pull requests"
                | "check usage"
                | "check plan usage"
                | "check my usage"
        ))
    .then_some((words, None))
}

fn cadence(round: &Round) -> String {
    let time = |hour: i8, minute: i8| {
        let suffix = if hour < 12 { "AM" } else { "PM" };
        let hour = match hour % 12 {
            0 => 12,
            other => other,
        };
        format!("{hour}:{minute:02} {suffix}")
    };
    match round.clock_schedule() {
        Some(Schedule::Hourly { minute: 0 }) => "hour on the hour".into(),
        Some(Schedule::Hourly { minute: 1 }) => "hour at one minute past".into(),
        Some(Schedule::Hourly { minute }) => format!("hour at {minute} minutes past"),
        Some(Schedule::Daily { hour, minute }) => format!("day at {}", time(hour, minute)),
        Some(Schedule::Weekly { weekday, hour, minute }) => format!("{weekday:?} at {}", time(hour, minute)),
        None => format!("{} minutes", round.minutes),
    }
}

fn interpret(bot: &Profile, request: &str, runner: Option<&str>) -> Option<(String, Option<Command>)> {
    let name = &bot.name;
    let rounds = &bot.rounds;
    let lower = request.to_ascii_lowercase();
    if matches!(lower.as_str(), "what rounds are running" | "list rounds" | "list my rounds" | "show rounds") {
        let list = rounds
            .iter()
            .map(|r| format!("{}, every {}{}", r.name, cadence(r), if r.paused { ", paused" } else { "" }))
            .collect::<Vec<_>>()
            .join(". ");
        return Some((
            if list.is_empty() { format!("{name} has no rounds.") } else { format!("{name}'s rounds. {list}.") },
            None,
        ));
    }
    let find = |title: &str| {
        let title = title.to_lowercase();
        rounds.iter().filter(|r| r.name.to_lowercase() == title).collect::<Vec<_>>()
    };
    if let Some((words, interval)) = lower.rsplit_once(" every ") {
        let (title, task) = schedule(request[..words.len()].trim(), !find(words).is_empty())?;
        let (count, unit) = interval.split_once(' ').unwrap_or(("1", interval));
        let count = match count {
            "one" | "an" | "a" => Some(1u32),
            "two" => Some(2),
            "five" => Some(5),
            "ten" => Some(10),
            "fifteen" => Some(15),
            "twenty" => Some(20),
            "thirty" => Some(30),
            n => n.parse().ok(),
        };
        let scale = match unit.trim_end_matches('s') {
            "minute" => 1,
            "hour" => 60,
            "day" => 1440,
            _ => 0,
        };
        let minutes = count.unwrap_or_default().saturating_mul(scale);
        let existing = find(title);
        if existing.len() > 1 {
            return Some(("More than one round has that name. Choose one in Rounds.".into(), None));
        }
        let old = existing.first().copied();
        let source = match (task, old) {
            (Some(task), _) => Source::Task(task.to_owned()),
            (_, Some(old)) => old.source.clone(),
            _ if title.to_ascii_lowercase().contains("usage") => Source::Usage,
            _ if title.to_ascii_lowercase().contains("pull request") => Source::PullRequests,
            _ if title.to_ascii_lowercase().contains("watch") => Source::Watched,
            _ => Source::Activity,
        };
        let threads = match (task, old) {
            (Some(task), _) => threads_for(task),
            (None, old) => old.map(|r| r.threads).unwrap_or_default(),
        };
        let title = old.map_or(title, |r| &r.name);
        let Some(new) = Round::new(title, source, minutes, 0) else {
            return Some((
                "Use a short round name, valid instructions and an interval between one minute and seven days.".into(),
                None,
            ));
        };
        let how = if old.is_some() { "Change" } else { "Add" };
        let check = |what| format!("{how} {title} for {name} to report on {what} every {interval} while GucciBot is open?");
        let question = match &new.source {
            Source::Watched => check("watched threads"),
            Source::Usage => check("plan usage and alert you at 10% left or less"),
            Source::Activity => check("bot activity"),
            Source::PullRequests => check("pull requests"),
            Source::Task(task) => {
                let own = old.and_then(|r| r.runner.as_deref());
                let Some(runner) = own.or(runner) else { return Some((super::task::CHOOSE_RUNNER.into(), None)) };
                let paused = if old.is_some_and(|r| r.paused) { " and keep it paused" } else { "" };
                task_question(name, task, threads, runner, interval, &format!("{how} the {title} round{paused}"))
            }
        };
        return Some((question, Some(Command::Save(old.cloned().map(Box::new), new.name, new.source, threads, minutes))));
    }
    let (verb, title) = lower.split_once(' ')?;
    if !matches!(verb, "pause" | "resume" | "delete" | "remove" | "run") {
        return None;
    }
    let title = title.trim_start_matches("the ").trim_start_matches("round ").trim_end_matches(" now").trim_end_matches(" round");
    let matches = find(title);
    let [r] = matches.as_slice() else {
        return (lower.split_whitespace().any(|w| w == "round") || matches.len() > 1)
            .then(|| ("I couldn't identify one round with that name.".into(), None));
    };
    let question = if let Source::Task(task) = &r.source
        && matches!(verb, "run" | "resume")
    {
        let Some(runner) = r.runner.as_deref() else { return Some((super::task::EDIT_RUNNER.into(), None)) };
        let action =
            if verb == "run" { format!("Run the {} round once now", r.name) } else { format!("Resume the {} round", r.name) };
        task_question(name, task, r.threads, runner, &cadence(r), &action)
    } else {
        format!("Should I {verb} the {} round for {name}?", r.name)
    };
    let old = Box::new((*r).clone());
    let command = match verb {
        "pause" | "resume" => Command::Switch(old, verb == "pause"),
        "run" => Command::Run(old),
        _ => Command::Remove(old),
    };
    Some((question, Some(command)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listings_and_task_confirmations_say_the_clock_time() {
        let mut bot = Profile::new("Janitor", "Harper");
        let mut round = Round::new("Audit", Source::Task("/audit".into()), 10080, 0).unwrap();
        round.runner = Some("Codex".into());
        round.schedule_weekly(Weekday::Sunday, 0);
        assert_eq!(cadence(&round), "Sunday at 9:00 AM");
        round.weekday = None;
        round.schedule = Some(Schedule::Weekly { weekday: Weekday::Monday, hour: 17, minute: 5 });
        bot.rounds.push(round);
        for request in ["List rounds", "Run Audit now", "Resume Audit"] {
            let (answer, _) = interpret(&bot, request, Some("Codex")).unwrap();
            assert!(answer.contains("every Monday at 5:05 PM"), "{answer}");
        }
        let round = &mut bot.rounds[0];
        round.schedule = Some(Schedule::Hourly { minute: 15 });
        assert_eq!(cadence(round), "hour at 15 minutes past");
        round.schedule = Some(Schedule::Daily { hour: 0, minute: 0 });
        assert_eq!(cadence(round), "day at 12:00 AM");
    }

    #[test]
    fn weekly_skill_preserves_the_request_and_recognizes_quoted_projects() {
        let request = WeeklySkill::parse("every Friday, run /review on @\"My Project\" and report.").unwrap();
        assert_eq!(request.day, Weekday::Friday);
        assert_eq!(request.project().unwrap(), Some("My Project"));
        assert_eq!(request.task, "/review on @\"My Project\" and report");
        assert!(WeeklySkill::parse("Every Friday, run /review on @one and @two").unwrap().project().is_err());
        assert!(WeeklySkill::parse("Every Friday, run the tests").is_none());
    }

    #[test]
    fn plan_usage_needs_no_task_runner() {
        let bot = Profile::new("Janitor", "Harper");
        let (question, proposal) = interpret(&bot, "Check plan usage every hour", None).unwrap();
        assert!(question.contains("10% left"));
        assert!(matches!(proposal, Some(Command::Save(None, _, Source::Usage, Threads::None, 60))));
    }

    #[test]
    fn ordinary_speech_is_left_to_the_bot() {
        let bot = Profile::new("Janitor", "Harper");
        for text in [
            "rename it in every file",
            "run the tests every day",
            "remove the background",
            "run around the block",
            "play a round every day",
            "run the free disk space skill",
        ] {
            assert!(interpret(&bot, text, Some("Codex")).is_none(), "{text}");
        }
        assert!(interpret(&bot, "sweep every 2 hours", None).unwrap().1.is_some());
    }

    #[test]
    fn task_readback_preserves_case_and_only_the_final_interval_sets_the_schedule() {
        let bot = Profile::new("Janitor", "Harper");
        for (request, task) in [
            ("Add round Cleanup to Check every file in /tmp/MyCache every hour", "Check every file in /tmp/MyCache"),
            ("Schedule task Rebuild ProjectX every hour", "Rebuild ProjectX"),
            ("Run the free disk space skill every hour", "Run the free disk space skill"),
        ] {
            let (question, proposal) = interpret(&bot, request, Some("Codex")).unwrap();
            assert!(question.contains(task) && question.contains("every hour"), "{question}");
            assert!(matches!(proposal, Some(Command::Save(None, _, Source::Task(t), Threads::None, 60)) if t == task));
        }
    }

    #[test]
    fn antigravity_task_readback_explains_one_time_approvals() {
        let bot = Profile::new("Janitor", "Harper");
        let (question, proposal) = interpret(&bot, "Schedule task Rebuild ProjectX every hour", Some("Antigravity")).unwrap();
        assert!(proposal.is_some());
        assert!(question.contains("Antigravity permission requests need your approval each time."), "{question}");
    }

    #[test]
    fn the_readback_says_what_the_task_may_do_in_t3_code() {
        let mut bot = Profile::new("Janitor", "Harper");
        for (task, threads, says) in [
            ("summarize the build log", Threads::None, None),
            ("profile the multithreaded build", Threads::None, None),
            ("summarize my Claude threads", Threads::Read, Some("It can read your T3 Code threads. ")),
            ("report stopped threads but don’t continue any", Threads::Read, Some("It can read your T3 Code threads. ")),
            (
                "check my Claude threads and continue any that ran out of usage on GPT Astra 6.3",
                Threads::Continue,
                Some("read your T3 Code threads and continue ones that stopped with an error, also on another model"),
            ),
        ] {
            let request = format!("Add round Watch to {task} every ten minutes");
            let (question, proposal) = interpret(&bot, &request, Some("Claude Code")).unwrap();
            assert_eq!(says.is_some_and(|says| question.contains(says)), threads != Threads::None, "{question}");
            assert_eq!(question.contains("T3 Code"), threads != Threads::None, "{question}");
            assert!(matches!(proposal, Some(Command::Save(None, _, _, found, 10)) if found == threads), "{question}");
        }
        let mut round = Round::new("Watch", Source::Task("Check my threads".into()), 10, 0).unwrap();
        (round.runner, round.threads) = (Some("Claude Code".into()), Threads::Continue);
        bot.rounds.push(round);
        for request in ["Change round Watch to every hour", "Run Watch now", "Resume Watch"] {
            let (question, _) = interpret(&bot, request, Some("Claude Code")).unwrap();
            assert!(question.contains("continue ones that stopped with an error"), "{question}");
        }
    }

    #[test]
    fn editing_resuming_or_running_a_task_repeats_the_warning() {
        let mut bot = Profile::new("Janitor", "Harper");
        let mut round = Round::new("Cleanup", Source::Task("Clean /tmp/MyCache".into()), 30, 0).unwrap();
        round.runner = Some("Codex".into());
        round.paused = true;
        bot.rounds.push(round.clone());
        for request in ["Change round Cleanup to every day", "Resume Cleanup", "Run Cleanup now"] {
            let (question, proposal) = interpret(&bot, request, Some("Codex")).unwrap();
            assert!(proposal.is_some());
            for part in [
                "Janitor",
                "Clean /tmp/MyCache",
                "Codex",
                "uses your plan",
                "delete files unattended",
                "needs approval",
                "waits up to an hour",
                "always asks before publishing",
                "can run shell commands through GucciBot",
            ] {
                assert!(question.contains(part), "{question}");
            }
            for chats in [Some("Claude Code"), None] {
                assert_eq!(interpret(&bot, request, chats).unwrap().0, question, "it keeps its own runner");
            }
        }
        assert!(interpret(&bot, "Add round Disk to Clean /tmp every day", None).unwrap().1.is_none());
        bot.rounds.push(round);
        assert!(interpret(&bot, "Run Cleanup now", Some("Codex")).unwrap().1.is_none());
        assert!(interpret(&bot, "Change round Cleanup to Print OK every day", Some("Codex")).unwrap().1.is_none());
    }
}
