use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

use guccibot_core::Error;
use serde::{Deserialize, Serialize};

use super::{Bot, Bots, RoundSkill, State, elsewhere};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Saved {
    owner: Option<String>,
    body: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Library {
    saved: BTreeMap<String, Saved>,
    access: BTreeMap<String, BTreeMap<String, bool>>,
}

impl Library {
    pub(super) fn forget(&mut self, id: &str) {
        self.access.remove(id);
        self.saved.retain(|_, skill| skill.owner.as_deref() != Some(id));
    }

    fn enabled(&self, id: &str, name: &str, team: bool) -> bool {
        let saved = self.saved.get(name);
        if let Some(owner) = saved.and_then(|skill| skill.owner.as_deref()) {
            return owner == id;
        }
        self.access.get(id).and_then(|map| map.get(name)).copied().unwrap_or(!team && saved.is_none())
    }
}

#[derive(Clone, Debug)]
pub(super) struct Proposal {
    pub speaker: String,
    pub name: String,
    pub body: String,
    team: bool,
}

impl Proposal {
    pub fn question(&self) -> String {
        let scope = if self.team { "for this bot only" } else { "in Private skills and enable it for this bot" };
        format!("Save /{} {scope}?", self.name)
    }
}

#[derive(Serialize, Default)]
pub(crate) struct Connections {
    private: Vec<RoundSkill>,
    owned: Vec<RoundSkill>,
    enabled: BTreeSet<String>,
}

impl State {
    pub(super) fn on_team(&self, id: &str) -> bool {
        self.view.roster.group_of(id).is_some_and(|group| group.is_team)
    }

    pub(super) fn can_use_skill(&self, id: &str, name: &str) -> bool {
        self.skills.enabled(id, name, self.on_team(id))
    }
}

impl Bot {
    pub(crate) async fn skill_connections(&self, bot: String) -> Result<Connections, String> {
        let (send, receive) = tokio::sync::oneshot::channel();
        self.run(move |bots| {
            let state = bots.now();
            let current = state.current() == bot;
            _ = send.send(
                current.then(|| (bots.setup.home.clone(), state.task_runner(), state.skills.clone(), state.on_team(&bot), bot)),
            );
        });
        let Some((home, runner, library, team, bot)) = receive.await.ok().flatten() else {
            return Err("The selected bot changed.".into());
        };
        Ok(elsewhere(move || {
            let mut list = Connections::default();
            if let Some(runner) = runner {
                list.private = installed_skills(&home, runner);
                list.private.retain(|skill| !library.saved.contains_key(&skill.name));
            }
            for (name, skill) in &library.saved {
                let target = match &skill.owner {
                    Some(owner) if *owner == bot => &mut list.owned,
                    Some(_) => continue,
                    None => &mut list.private,
                };
                target.push(RoundSkill { name: name.clone(), description: skill_description(&skill.body) });
            }
            list.private.sort_by(|a, b| a.name.cmp(&b.name));
            for skill in &list.private {
                if library.enabled(&bot, &skill.name, team) {
                    list.enabled.insert(skill.name.clone());
                }
            }
            list
        })
        .await)
    }

    pub(crate) async fn round_skills(&self) -> Vec<RoundSkill> {
        let bot = self.view().roster.current().id.clone();
        let Ok(Connections { mut owned, private, enabled }) = self.skill_connections(bot).await else { return vec![] };
        owned.extend(private.into_iter().filter(|skill| enabled.contains(&skill.name)));
        owned.sort_by(|a, b| a.name.cmp(&b.name));
        owned
    }

    pub(crate) async fn set_skill(&self, bot: String, name: String, on: bool) -> Result<(), String> {
        let (send, receive) = tokio::sync::oneshot::channel();
        self.run(move |bots| {
            let available = {
                let state = bots.now();
                state.current() == bot
                    && match state.skills.saved.get(&name) {
                        Some(skill) => skill.owner.is_none(),
                        None => state
                            .task_runner()
                            .is_some_and(|runner| matches!(read_skill(&bots.setup.home, runner, &name), Ok(Some(_)))),
                    }
            };
            _ = send.send(if available {
                bots.change_skills(|skills| {
                    skills.access.entry(bot).or_default().insert(name, on);
                })
            } else {
                Err("This private skill is no longer available.".into())
            });
        });
        receive.await.map_err(|_| "The bot is unavailable.")?
    }
}

impl Bots {
    fn change_skills(&self, change: impl FnOnce(&mut Library)) -> Result<(), String> {
        let previous = self.now().skills.clone();
        change(&mut self.state.borrow_mut().skills);
        self.try_save().map_err(|why| {
            self.state.borrow_mut().skills = previous;
            format!("Couldn’t save skills. {why}")
        })
    }

    fn check_name(&self, name: &str) -> Result<(), String> {
        if !valid(name) || name == "notion" || name.len() > 80 {
            return Err("Use a short skill name like daily-report.".into());
        }
        if self.now().skills.saved.contains_key(name)
            || [".agents", ".codex", ".claude"].iter().any(|root| self.setup.home.join(root).join("skills").join(name).exists())
        {
            return Err(format!("A skill named /{name} already exists. Choose another name."));
        }
        Ok(())
    }

    pub(super) fn propose_skill(&self, speaker: String, name: String, body: String) -> Result<Proposal, String> {
        let name = name.to_ascii_lowercase();
        self.check_name(&name)?;
        if body.trim().is_empty() || body.len() > 65536 {
            return Err("Include the workflow instructions in at most 64 KB.".into());
        }
        let team = self.now().on_team(&speaker);
        Ok(Proposal { speaker, name, body, team })
    }

    pub(super) fn save_skill(&self, proposal: &Proposal) -> Result<(), String> {
        let Proposal { speaker, name, body, team } = proposal;
        self.check_name(name)?;
        if self.now().current() != speaker || self.now().on_team(speaker) != *team {
            return Err("The bot or its team changed. Ask the bot to save the skill again.".into());
        }
        self.change_skills(|skills| {
            for grants in skills.access.values_mut() {
                grants.remove(name);
            }
            let owner = team.then(|| speaker.clone());
            skills.saved.insert(name.clone(), Saved { owner, body: body.clone() });
            if !team {
                skills.access.entry(speaker.clone()).or_default().insert(name.clone(), true);
            }
        })
    }

    pub(super) fn skill(&self, state: &State, id: &str, name: &str) -> Result<Option<String>, String> {
        let disabled = || format!("Enable /{name} for this bot in Connect apps under Private skills.");
        if let Some(skill) = state.skills.saved.get(name) {
            if !state.can_use_skill(id, name) {
                return Err(if skill.owner.is_some() {
                    format!("The /{name} skill isn’t available to this bot.")
                } else {
                    disabled()
                });
            }
            return Ok(Some(format!("\n\nUse the /{name} skill:\n{}", skill.body)));
        }
        let Some(runner) = state.task_runner() else { return Ok(None) };
        if !valid(name) {
            return Ok(None);
        }
        let Some((file, body)) = read_skill(&self.setup.home, runner, name)? else { return Ok(None) };
        if !state.can_use_skill(id, name) {
            return Err(disabled());
        }
        Ok(Some(format!("\n\nUse the skill in {}:\n{body}", file.display())))
    }

    pub(super) fn chat_skill(&self, state: &State, text: &str) -> Result<Option<String>, Error> {
        let Some(name) = command(text) else { return Ok(None) };
        self.skill(state, state.current(), &name).map_err(Error::new)
    }
}

fn valid(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

pub(super) fn command(task: &str) -> Option<String> {
    let lower = task.trim().to_lowercase();
    let name = if let Some(slash) = lower.strip_prefix('/') {
        slash.split_whitespace().next()
    } else {
        lower.strip_prefix("run ").or_else(|| lower.strip_prefix("use ")).and_then(|words| {
            let words = words.strip_prefix("the ").unwrap_or(words);
            let (name, rest) = words.split_once(" skill")?;
            (!rest.starts_with(char::is_alphanumeric)).then_some(name)
        })
    };
    Some(name?.split_whitespace().collect::<Vec<_>>().join("-"))
}

fn skill_roots(runner: &str) -> [&'static str; 2] {
    [if runner == "Codex" { ".codex" } else { ".claude" }, ".agents"]
}

fn read_skill(home: &Path, runner: &str, name: &str) -> Result<Option<(PathBuf, String)>, String> {
    if !valid(name) {
        return Err("Use a skill name like free-disk-space.".into());
    }
    let roots = skill_roots(runner);
    for root in roots {
        let file = home.join(root).join("skills").join(name).join("SKILL.md");
        if file.metadata().is_ok_and(|info| !info.is_file()) {
            return Err(format!("Couldn’t open {name}. Expected a regular file."));
        }
        let mut body = String::new();
        let mut input = match File::open(&file) {
            Ok(file) => file.take(65537),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("Couldn’t open {name}. {e}")),
        };
        input.read_to_string(&mut body).map_err(|e| format!("Couldn’t read {name}. {e}"))?;
        if body.len() > 65536 || body.trim().is_empty() {
            return Err(format!("The {name} skill must contain instructions of at most 64 KB."));
        }
        return Ok(Some((file, body)));
    }
    Ok(None)
}

fn installed_skills(home: &Path, runner: &str) -> Vec<RoundSkill> {
    let mut names = BTreeSet::new();
    for root in skill_roots(runner) {
        let Ok(entries) = fs::read_dir(home.join(root).join("skills")) else { continue };
        for entry in entries.flatten() {
            if let Ok(name) = entry.file_name().into_string() {
                names.insert(name.to_ascii_lowercase());
            }
        }
    }
    names
        .into_iter()
        .filter_map(|name| {
            let (_, body) = read_skill(home, runner, &name).ok()??;
            Some(RoundSkill { name, description: skill_description(&body) })
        })
        .collect()
}

fn skill_description(body: &str) -> String {
    let mut lines = body.trim_start_matches('\u{feff}').lines();
    let mut description = String::new();
    if lines.clone().next().is_some_and(|line| line.trim_end() == "---") {
        lines.next();
        let fields: Vec<_> = lines.by_ref().take_while(|line| line.trim_end() != "---").collect();
        let mut header = fields.into_iter();
        if let Some(value) = header.find_map(|line| line.strip_prefix("description:")) {
            let value = value.trim();
            if !matches!(value, "|" | "|-" | "|+" | ">" | ">-" | ">+") {
                description.push_str(value);
            }
            for line in header.take_while(|line| line.is_empty() || line.starts_with(char::is_whitespace)) {
                description.push(' ');
                description.push_str(line.trim());
            }
        }
    }
    let value = description.trim();
    let mut text = if let Some(quoted) = value.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        quoted.replace("''", "'")
    } else {
        serde_json::from_str::<String>(value).unwrap_or_else(|_| value.to_owned())
    };
    if text.trim().is_empty() {
        text = lines.map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().trim_start_matches('#').to_owned();
    }
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return "No description provided.".into();
    }
    let mut chars = line.chars();
    let mut summary: String = chars.by_ref().take(240).collect();
    if chars.next().is_some() {
        summary.push('…');
    }
    summary
}
