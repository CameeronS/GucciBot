//! What a bot may do without asking, when a local agent runs it. See `guccibot_core::permissions`.
//!
//! The gate runs away from the app's own thread, so it works from a copy of what it needs, which `Bots::save` keeps
//! up to date. What the user said to a bot and denied it since goes into the copy as it happens. A thread is a bot's
//! by its folder, which it has from its first turn on.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::future::{BoxFuture, FutureExt};
use guccibot_core::{
    direct::{Agent, Errand, Gate, RUN_WITH_SECRETS, Reply, Request, WorkspaceAccess, threads::Waiting},
    permissions::{self, Allowance, Choices, Computer, DENIED, NEVER_ALLOWED, Rules, Screened},
    rules::{self, Rule},
};
use jiff::Timestamp;
use tokio::time::timeout;

use super::{
    Bots,
    direct::written,
    seats::Here,
    skills::{Library, Shelf},
};
use crate::view::Answer;

/// How long the check may take before the user is asked instead.
const CHECK: Duration = Duration::from_secs(20);

#[derive(Default)]
pub struct Policy {
    computer: Computer,
    /// Each bot by its folder.
    folders: HashMap<PathBuf, String>,
    bots: HashMap<String, Known>,
    skills: Library,
    runner: Option<&'static str>,
}

#[derive(Default)]
struct Known {
    computer: Option<Computer>,
    additional_folders: Vec<PathBuf>,
    rules: Vec<Rule>,
    /// The user's last message to the bot.
    latest: Option<String>,
    /// What the user denied it since.
    denied: Vec<Allowance>,
    is_on_team: bool,
}

/// What the gate goes by for one request.
#[derive(PartialEq)]
struct Facts {
    choices: Choices,
    ask_once: bool,
    /// The bot's rules that are on, by kind, which the check reads.
    rules: Rules,
    latest: Option<String>,
}

impl Policy {
    /// The user wrote or said this to the bot, so what they denied it before may be what they want now.
    pub fn heard(&mut self, bot: &str, text: String) {
        let known = self.bots.entry(bot.into()).or_default();
        (known.latest, known.denied) = (Some(text), vec![]);
    }

    fn known(&mut self, folder: &Path) -> Option<&mut Known> {
        self.bots.get_mut(self.folders.get(folder)?)
    }

    /// Whether the bot in this folder is on a team now, or none when no bot is there.
    pub(super) fn is_on_team(&self, folder: &Path) -> Option<bool> {
        Some(self.bots.get(self.folders.get(folder)?)?.is_on_team)
    }

    pub(super) fn bot_id(&self, folder: &Path) -> Option<String> {
        self.folders.get(folder).cloned()
    }

    pub(super) fn shelf(&self, folder: &Path, home: &Path) -> Option<Shelf> {
        let on_team = self.is_on_team(folder)?;
        Some(Shelf::new(self.bot_id(folder)?, on_team, self.runner, self.skills.clone(), home.into(), folder.into()))
    }

    fn facts(&self, folder: &Path, request: &Request, errand: Option<Errand<'_>>) -> Option<Facts> {
        let known = self.bots.get(self.folders.get(folder)?)?;
        let covers = |allowance: &Allowance| permissions::matches(allowance, &request.tool, &request.input);
        let rules = Rules::of(&known.rules);
        let access = errand.and_then(|task| task.access);
        let granted = errand.is_some_and(|task| task.is_granted);
        let vault = request.tool == RUN_WITH_SECRETS;
        let linked = vault && granted && request.input["command"].is_string();
        let destination = vault && granted && request.input["method"] == "GET";
        let mode = access.and_then(|a| a.computer).or(known.computer).unwrap_or(self.computer);
        let in_workspace = if mode == Computer::WorkspaceOnly {
            let mut roots = vec![folder.to_path_buf()];
            roots.extend(known.additional_folders.iter().cloned());
            if let Some(round_folder) = access.and_then(|a| a.folder.as_deref()) {
                roots.push(PathBuf::from(round_folder));
            }
            let target = permissions::request_path(&request.tool, &request.input)
                .map(|path| if path.is_absolute() { path } else { folder.join(path) })
                .unwrap_or_else(|| folder.to_path_buf());
            permissions::is_inside_roots(&target, &roots)
        } else {
            false
        };
        let computer = match mode {
            Computer::NeverAllow => Computer::NeverAllow,
            Computer::FullAccess if linked => Computer::FullAccess,
            Computer::WorkspaceOnly if linked && in_workspace => Computer::FullAccess,
            _ if vault => Computer::AskEveryTime,
            _ if granted => Computer::AlwaysAllow,
            Computer::WorkspaceOnly if in_workspace => Computer::FullAccess,
            Computer::WorkspaceOnly => Computer::AskEveryTime,
            mode => mode,
        };
        let choices = Choices {
            computer,
            has_ask_rules: !rules.ask_first.is_empty(),
            edit: matches!(request.tool.as_str(), "Edit" | "Write" | "MultiEdit" | "NotebookEdit"),
            publish_granted: !granted && !vault && access.is_some_and(|access| access.publish),
            denied: known.denied.iter().any(covers),
            publishes: permissions::publishes(if vault { "Command" } else { &request.tool }, &request.input),
            allowed: destination
                || known.rules.iter().filter(|rule| rule.is_on).filter_map(|rule| rule.allows.as_ref()).any(covers),
            has_allow_rules: !rules.allow.is_empty(),
        };
        let ask_once =
            request.tool == permissions::ANTIGRAVITY_TOOL || (vault && !destination && computer != Computer::FullAccess);
        Some(Facts { choices, ask_once, rules, latest: known.latest.clone() })
    }
}

/// The app's gate, over the copy it shares with the app.
pub struct Screen(pub Arc<Mutex<Policy>>);

impl Gate for Screen {
    fn workspace(&self, folder: &Path) -> WorkspaceAccess {
        let policy = self.0.lock().unwrap();
        let Some(known) = policy.folders.get(folder).and_then(|id| policy.bots.get(id)) else {
            return WorkspaceAccess::default();
        };
        let mode = known.computer.unwrap_or(policy.computer);
        match mode {
            Computer::FullAccess => WorkspaceAccess { full_access: true, writable_roots: vec![] },
            Computer::WorkspaceOnly => {
                let mut writable_roots = vec![folder.to_path_buf()];
                writable_roots.extend(known.additional_folders.iter().cloned());
                WorkspaceAccess { full_access: false, writable_roots }
            }
            _ => WorkspaceAccess::default(),
        }
    }

    fn screen<'a>(
        &'a self, folder: &'a Path, request: &'a Request, agent: Arc<dyn Agent>, errand: Option<Errand<'a>>,
    ) -> BoxFuture<'a, Screened> {
        async move {
            let finish = |decision| match decision {
                Screened::Ask(note) if errand.and_then(|task| task.access).is_some_and(|access| access.skip_approval) => {
                    let why = note.unwrap_or_else(|| "This action needs approval.".into());
                    Screened::Deny(format!("{why} This Round stops when approval is needed."))
                }
                other => other,
            };
            let facts = {
                let policy = self.0.lock().unwrap();
                match policy.facts(folder, request, errand) {
                    Some(facts) => facts,
                    // No bot's, which shouldn't happen. The user still decides, unless they decided for everything.
                    None if policy.computer == Computer::NeverAllow => return Screened::Deny(NEVER_ALLOWED.into()),
                    None => return finish(Screened::Ask(None)),
                }
            };
            let Facts { choices, ask_once, ref rules, ref latest } = facts;
            if ask_once {
                return match choices.computer {
                    Computer::NeverAllow => Screened::Deny(NEVER_ALLOWED.into()),
                    _ if choices.denied => Screened::Deny(DENIED.into()),
                    _ => finish(Screened::Ask(None)),
                };
            }
            let mut judgment = None;
            if choices.needs_check() {
                let written = written(&request.input);
                let instruction = errand.and_then(|errand| errand.instruction);
                let question = permissions::question(
                    &request.tool,
                    request.about.as_deref(),
                    &written,
                    rules,
                    instruction.or(latest.as_deref()),
                );
                judgment = Some(match timeout(CHECK, agent.judge(question, permissions::schema())).await {
                    Err(_) => Err("it took too long.".into()),
                    Ok(Err(error)) => Err(error.to_string()),
                    Ok(Ok(answer)) => permissions::judgment(&answer, rules),
                });
            }
            if errand.is_some() && self.0.lock().unwrap().facts(folder, request, errand).as_ref() != Some(&facts) {
                return finish(Screened::Ask(Some("The bot’s permissions or conversation changed during the check.".into())));
            }
            finish(permissions::decide(choices, judgment))
        }
        .boxed()
    }
}

impl Bots {
    /// Has the gate go by the app as it is now.
    pub(super) fn refresh_policy(&self) {
        let state = self.now();
        let mut policy = state.policy.lock().unwrap();
        let bots = state.view.roster.bots();
        policy.computer = state.view.agents.computer;
        policy.skills.clone_from(&state.skills);
        policy.runner = state.task_runner();
        policy.folders = bots.iter().map(|bot| (self.setup.folder(&bot.id), bot.id.clone())).collect();
        policy.bots.retain(|id, _| bots.iter().any(|bot| bot.id == *id));
        for bot in bots {
            let known = policy.bots.entry(bot.id.clone()).or_default();
            known.computer = bot.computer;
            known.additional_folders = bot.folders.iter().map(PathBuf::from).collect();
            known.rules.clone_from(&bot.rules);
            known.is_on_team = state.on_team(&bot.id);
        }
    }
}

impl Here {
    /// Only ever from the user's click. A spoken yes couldn't tell which command it's for.
    pub(super) fn decide(&self, thread: &str, request: &str, answer: Answer) {
        let Some(direct) = self.now().direct.clone() else { return };
        let asked = direct.waiting().into_iter().find(|waiting| waiting.thread == thread && waiting.request.id == request);
        let allowance = |Request { tool, input, .. }: &Request| permissions::allowance_for(tool, input);
        let reply = match (answer, asked) {
            (Answer::Always, Some(asked)) if asked.can_always_allow() => {
                let bot = self.now().policy.lock().unwrap().folders.get(&asked.folder).cloned();
                if let Some(bot) = bot {
                    let allowance = allowance(&asked.request);
                    let now = Timestamp::now().as_millisecond();
                    self.edit(&bot, |bot| _ = rules::always_allow(&mut bot.rules, allowance, now));
                }
                Reply::Allow
            }
            (Answer::Deny, Some(Waiting { folder, request, is_round: false, .. })) => {
                if let Some(known) = self.now().policy.lock().unwrap().known(&folder) {
                    known.denied.push(allowance(&request));
                }
                Reply::Deny(DENIED.into())
            }
            (Answer::Deny, Some(_)) => Reply::Deny(DENIED.into()),
            (Answer::Once, Some(_)) => Reply::Allow,
            // They answered it on another device already.
            (_, None) | (Answer::Always, _) => return,
        };
        if let Err(error) = direct.respond(thread, request, reply) {
            self.problem(error.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use guccibot_core::{direct::Secrets, vault::SecretName};

    use super::*;
    use crate::{
        bot::secrets::{Lender, TEAM},
        vault::BotVault,
    };

    #[test]
    fn saved_thread_continuations_always_get_a_scope_check_unless_denied() {
        use guccibot_core::rounds::RoundAccess;
        let folder = PathBuf::from("bots/max");
        let mut policy = Policy::default();
        policy.folders.insert(folder.clone(), "max".into());
        policy.bots.insert("max".into(), Known::default());
        let request = Request {
            id: "request".into(),
            tool: "Continue a T3 Code thread".into(),
            input: serde_json::json!({"message":"Check the example"}),
            about: None,
        };
        for computer in [None, Some(Computer::AskEveryTime), Some(Computer::FullAccess), Some(Computer::NeverAllow)] {
            let access = RoundAccess { computer, publish: true, ..Default::default() };
            let task = Errand { instruction: Some("Check the example"), is_granted: true, access: Some(&access) };
            let choices = policy.facts(&folder, &request, Some(task)).unwrap().choices;
            assert!(!choices.publish_granted);
            if computer == Some(Computer::NeverAllow) {
                assert_eq!(permissions::decide(choices, None), Screened::Deny(NEVER_ALLOWED.into()));
            } else {
                assert!(choices.needs_check());
                assert_eq!(choices.computer, Computer::AlwaysAllow);
            }
        }
    }

    #[tokio::test]
    async fn a_round_overrides_its_bot_without_changing_chat_or_unrelated_tools() {
        use guccibot_core::rounds::RoundAccess;
        let folder = PathBuf::from("bots/max");
        let mut policy = Policy { computer: Computer::FullAccess, ..Policy::default() };
        policy.folders.insert(folder.clone(), "max".into());
        policy.bots.insert("max".into(), Known::default());
        let gate = Screen(Arc::new(Mutex::new(policy)));
        let agent = Arc::new(
            guccibot_core::direct::antigravity::Antigravity::new(Some(std::env::current_exe().unwrap()), Default::default())
                .unwrap(),
        );
        let command = Request {
            id: "request".into(),
            tool: "Command".into(),
            input: serde_json::json!({"command":"printf hello"}),
            about: None,
        };
        let edit = Request {
            id: "edit".into(),
            tool: "Edit".into(),
            input: serde_json::json!({"file_path":"notes.txt","old_string":"a","new_string":"b"}),
            about: None,
        };
        assert_eq!(gate.screen(&folder, &command, agent.clone(), None).await, Screened::Allow);
        gate.0.lock().unwrap().known(&folder).unwrap().computer = Some(Computer::AutoAcceptEdits);
        assert_eq!(gate.screen(&folder, &command, agent.clone(), None).await, Screened::Ask(None));
        assert_eq!(gate.screen(&folder, &edit, agent.clone(), None).await, Screened::Allow);
        let full = RoundAccess { computer: Some(Computer::FullAccess), ..Default::default() };
        let task = Errand { instruction: Some("Say hello"), is_granted: false, access: Some(&full) };
        assert_eq!(gate.screen(&folder, &command, agent.clone(), Some(task)).await, Screened::Allow);
        for tool in [RUN_WITH_SECRETS, permissions::ANTIGRAVITY_TOOL] {
            let restricted = Request { id: "restricted".into(), tool: tool.into(), input: serde_json::json!({}), about: None };
            assert_eq!(gate.screen(&folder, &restricted, agent.clone(), Some(task)).await, Screened::Ask(None));
        }
        let secret = Request { tool: RUN_WITH_SECRETS.into(), ..command.clone() };
        let linked = Errand { is_granted: true, ..task };
        assert_eq!(gate.screen(&folder, &secret, agent.clone(), Some(linked)).await, Screened::Allow);
        assert_eq!(gate.screen(&folder, &secret, agent.clone(), Some(task)).await, Screened::Ask(None));
        let supervised = Errand { access: None, ..linked };
        assert_eq!(gate.screen(&folder, &secret, agent.clone(), Some(supervised)).await, Screened::Ask(None));
        let publishing = Request { input: serde_json::json!({"command":"npm publish"}), ..secret };
        assert!(matches!(gate.screen(&folder, &publishing, agent.clone(), Some(linked)).await, Screened::Ask(_)));
        let unattended = RoundAccess { skip_approval: true, ..Default::default() };
        let skip = Errand { access: Some(&unattended), ..task };
        assert!(matches!(gate.screen(&folder, &command, agent.clone(), Some(skip)).await, Screened::Deny(_)));
        assert_eq!(gate.screen(&folder, &edit, agent.clone(), Some(skip)).await, Screened::Allow);
        assert_eq!(gate.screen(&folder, &command, agent, None).await, Screened::Ask(None));
    }

    #[tokio::test]
    async fn a_round_of_a_bot_on_full_access_asks_only_before_it_publishes() {
        use guccibot_core::rounds::RoundAccess;
        let folder = PathBuf::from("bots/pear");
        let mut policy = Policy::default();
        policy.folders.insert(folder.clone(), "pear".into());
        policy.bots.insert("pear".into(), Known { computer: Some(Computer::FullAccess), ..Known::default() });
        let gate = Screen(Arc::new(Mutex::new(policy)));
        let agent = Arc::new(
            guccibot_core::direct::antigravity::Antigravity::new(Some(std::env::current_exe().unwrap()), Default::default())
                .unwrap(),
        );
        let access = RoundAccess::default();
        let round = Errand { instruction: Some("Publish News"), is_granted: false, access: Some(&access) };
        let command = |command: &str| Request {
            id: "request".into(),
            tool: "Command".into(),
            input: serde_json::json!({"command": command}),
            about: None,
        };
        let fetch = "python3 - <<'PY'\nimport subprocess\npage = subprocess.run([\"curl\", \"-sL\", \"https://example.com/news\"])\n\
                     published = page.stdout\nopen(\"/tmp/news.html\", \"wb\").write(published)\nPY";
        assert_eq!(gate.screen(&folder, &command(fetch), agent.clone(), Some(round)).await, Screened::Allow);
        let asks = Screened::Ask(Some(permissions::PUBLISHES.into()));
        assert_eq!(gate.screen(&folder, &command("gh release create v1"), agent, Some(round)).await, asks);
    }

    #[tokio::test]
    async fn antigravity_asks_once_even_with_always_allow_and_honors_denials() {
        let folder = PathBuf::from("bots/max");
        let mut policy = Policy { computer: Computer::AlwaysAllow, ..Policy::default() };
        policy.folders.insert(folder.clone(), "max".into());
        policy.bots.insert("max".into(), Known::default());
        let gate = Screen(Arc::new(Mutex::new(policy)));
        let waiting = Waiting {
            thread: "thread".into(),
            folder: folder.clone(),
            title: "Test".into(),
            request: Request {
                id: "request".into(),
                tool: permissions::ANTIGRAVITY_TOOL.into(),
                input: serde_json::json!({"kind":"execute"}),
                about: None,
            },
            note: None,
            is_round: false,
        };
        assert!(!waiting.can_always_allow());
        let unused =
            guccibot_core::direct::antigravity::Antigravity::new(Some(std::env::current_exe().unwrap()), Default::default())
                .unwrap();
        let agent = Arc::new(unused);
        let ask = || gate.screen(&folder, &waiting.request, agent.clone(), None);
        assert_eq!(ask().await, Screened::Ask(None));
        let denied = permissions::allowance_for(&waiting.request.tool, &waiting.request.input);
        gate.0.lock().unwrap().known(&folder).unwrap().denied.push(denied);
        assert_eq!(ask().await, Screened::Deny(DENIED.into()));
        gate.0.lock().unwrap().computer = Computer::NeverAllow;
        assert_eq!(ask().await, Screened::Deny(NEVER_ALLOWED.into()));
    }

    #[test]
    fn the_vault_lends_nothing_to_a_bot_on_a_team_as_it_is_now() {
        let folder = PathBuf::from("bots").join("max");
        let mut policy = Policy::default();
        policy.folders.insert(folder.clone(), "max".into());
        policy.bots.insert("max".into(), Known { is_on_team: true, ..Known::default() });
        let vault = BotVault::named(&format!("dev.guccibot.test.{}", uuid::Uuid::new_v4().simple()));
        let lender = Lender { policy: Arc::new(Mutex::new(policy)), vault, ask: None };
        let token = [SecretName::parse("TOKEN").unwrap()];
        assert_eq!(lender.names(&folder), Err(TEAM.into()));
        assert_eq!(lender.linked(&folder), Err(TEAM.into()));
        assert_eq!(lender.lend_linked(&folder, &token).unwrap_err(), TEAM);
        assert_eq!(lender.lend(&folder, &token).map(|_| ()), Err(TEAM.into()));
        assert!(lender.names(Path::new("elsewhere")).is_err(), "no bot's folder");

        lender.policy.lock().unwrap().bots.get_mut("max").unwrap().is_on_team = false;
        assert_eq!(lender.names(&folder), Ok(vec![]));
        assert!(lender.lend(&folder, &token).unwrap_err().contains("There's no TOKEN in the Vault"));
    }
}
