#[cfg(feature = "direct")]
use std::sync::{Arc, Mutex};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

use guccibot_core::Error;
#[cfg(feature = "direct")]
use guccibot_core::direct::Skills;
use serde::{Deserialize, Serialize};

#[cfg(feature = "direct")]
use super::permissions::Policy;
use super::{Bot, Bots, RoundSkill, State, elsewhere};

const NO_SHELL: &str = "\n\nShell commands can’t run here, because you run with Codex. If the skill needs one, stop and tell \
    the user to choose Claude Code or Gemini (Antigravity) under Run bots with in Settings.";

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
    speaker_name: String,
    pub name: String,
    pub body: String,
    replaces: bool,
}

impl Proposal {
    pub fn question(&self) -> String {
        let Self { speaker_name: bot, name, .. } = self;
        if self.replaces { format!("Replace /{name} for {bot}?") } else { format!("Save /{name} for {bot} only?") }
    }

    pub fn saved(&self) -> String {
        let Self { speaker_name: bot, name, .. } = self;
        format!("Saved /{name} for {bot} only. Type /{name} here to run it again, or add it to a Round to run it on a schedule.")
    }
}

#[derive(Serialize, Default)]
pub(crate) struct Connections {
    private: Vec<RoundSkill>,
    owned: Vec<RoundSkill>,
    enabled: BTreeSet<String>,
}

impl Connections {
    fn usable(self) -> Vec<RoundSkill> {
        let Self { owned: mut usable, private, enabled } = self;
        usable.extend(private.into_iter().filter(|skill| enabled.contains(&skill.name)));
        usable.sort_by(|a, b| a.name.cmp(&b.name));
        usable
    }
}

pub(super) struct Skill {
    pub name: String,
    pub text: String,
}

pub(super) struct Shelf {
    bot: String,
    on_team: bool,
    runner: Option<&'static str>,
    library: Library,
    home: PathBuf,
}

impl Shelf {
    pub fn new(bot: String, on_team: bool, runner: Option<&'static str>, library: Library, home: PathBuf) -> Self {
        Self { bot, on_team, runner, library, home }
    }

    fn connections(&self) -> Connections {
        let mut list = Connections::default();
        if let Some(runner) = self.runner {
            list.private = installed_skills(&self.home, runner);
            list.private.retain(|skill| !self.library.saved.contains_key(&skill.name));
        }
        for (name, skill) in &self.library.saved {
            let target = match &skill.owner {
                Some(owner) if *owner == self.bot => &mut list.owned,
                Some(_) => continue,
                None => &mut list.private,
            };
            target.push(RoundSkill { name: name.clone(), description: skill_description(&skill.body) });
        }
        list.private.sort_by(|a, b| a.name.cmp(&b.name));
        let enabled = list.private.iter().filter(|skill| self.library.enabled(&self.bot, &skill.name, self.on_team));
        list.enabled = enabled.map(|skill| skill.name.clone()).collect();
        list
    }

    pub fn find(&self, name: &str, loosely: bool) -> Result<Option<Skill>, String> {
        let found = self.exactly(name)?;
        if found.is_some() || !loosely {
            return Ok(found);
        }
        fn words(name: &str) -> BTreeSet<&str> {
            name.split(['-', '_']).filter(|word| !word.is_empty()).collect()
        }
        let wanted = words(name);
        if wanted.is_empty() {
            return Ok(None);
        }
        let mut matches = self.connections().usable().into_iter().filter(|skill| wanted.is_subset(&words(&skill.name)));
        match (matches.next(), matches.next()) {
            (Some(only), None) => self.exactly(&only.name),
            _ => Ok(None),
        }
    }

    fn exactly(&self, name: &str) -> Result<Option<Skill>, String> {
        if !valid(name) {
            return Ok(None);
        }
        let is_enabled = self.library.enabled(&self.bot, name, self.on_team);
        let disabled = || format!("Enable /{name} for this bot in Connect apps under Private skills.");
        let text = if let Some(skill) = self.library.saved.get(name) {
            if !is_enabled {
                return Err(match skill.owner {
                    Some(_) => format!("The /{name} skill isn’t available to this bot."),
                    None => disabled(),
                });
            }
            format!("\n\nUse the /{name} skill:\n{}", skill.body)
        } else {
            let Some(runner) = self.runner else { return Ok(None) };
            let Some((file, body)) = read_skill(&self.home, runner, name)? else { return Ok(None) };
            if !is_enabled {
                return Err(disabled());
            }
            format!("\n\nUse the skill in {}:\n{body}", file.display())
        };
        let note = if self.runner == Some("Codex") { NO_SHELL } else { "" };
        Ok(Some(Skill { name: name.into(), text: format!("{note}{text}") }))
    }
}

#[cfg(feature = "direct")]
pub struct Reader {
    pub policy: Arc<Mutex<Policy>>,
    pub home: PathBuf,
}

#[cfg(feature = "direct")]
impl Reader {
    fn shelf(&self, folder: &Path) -> Result<Shelf, String> {
        let shelf = self.policy.lock().unwrap().shelf(folder, &self.home);
        shelf.ok_or_else(|| "Only the user's own bots have skills.".into())
    }
}

#[cfg(feature = "direct")]
impl Skills for Reader {
    fn list(&self, folder: &Path) -> Result<Vec<(String, String)>, String> {
        let usable = self.shelf(folder)?.connections().usable();
        Ok(usable.into_iter().map(|skill| (skill.name, skill.description)).collect())
    }

    fn read(&self, folder: &Path, name: &str) -> Result<String, String> {
        let found = self.shelf(folder)?.find(name, false)?;
        let skill = found.ok_or_else(|| format!("You have no skill {name}. Call use_skill without a name to see yours."))?;
        Ok(skill.text.trim_start().into())
    }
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
            _ = send.send((state.current() == bot).then(|| bots.shelf(&state, &bot)));
        });
        let Some(shelf) = receive.await.ok().flatten() else {
            return Err("The selected bot changed.".into());
        };
        Ok(elsewhere(move || shelf.connections()).await)
    }

    pub(crate) async fn round_skills(&self) -> Vec<RoundSkill> {
        let bot = self.view().roster.current().id.clone();
        self.skill_connections(bot).await.map(Connections::usable).unwrap_or_default()
    }

    pub(crate) async fn import_skill(&self, bot: String, file: PathBuf) -> Result<(), String> {
        let (name, body) = elsewhere(move || project_skill(&file)).await?;
        let (send, receive) = tokio::sync::oneshot::channel();
        self.run(move |bots| {
            let result = if bots.now().current() != bot || bots.now().asked.is_some() || !bots.is_quiet() {
                Err("Open the bot’s idle chat and try again.".into())
            } else {
                bots.propose_skill(bot, name, body).map(|proposal| {
                    bots.set_asked(Some(super::answering::Asked::Skill(proposal)));
                    bots.wait_for_answer();
                })
            };
            _ = send.send(result);
        });
        receive.await.map_err(|_| "The bot is unavailable.")?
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
            #[cfg(feature = "direct")]
            self.refresh_policy();
            format!("Couldn’t save skills. {why}")
        })
    }

    pub(super) fn shelf(&self, state: &State, id: &str) -> Shelf {
        Shelf::new(id.into(), state.on_team(id), state.task_runner(), state.skills.clone(), self.setup.home.clone())
    }

    fn check_name(&self, speaker: &str, name: &str) -> Result<bool, String> {
        if !valid(name) || name == "notion" || name.len() > 80 {
            return Err("Use a short skill name like daily-report.".into());
        }
        let saved = self.now().skills.saved.get(name).map(|skill| skill.owner.as_deref() == Some(speaker));
        if saved == Some(true) {
            return Ok(true);
        }
        let installed = ["Claude Code", "Codex", "Antigravity"]
            .into_iter()
            .flat_map(|runner| skill_roots(&self.setup.home, runner))
            .any(|root| root.join(name).exists());
        if saved.is_some() || installed {
            return Err(format!("A skill named /{name} already exists. Choose another name."));
        }
        Ok(false)
    }

    pub(super) fn propose_skill(&self, speaker: String, name: String, body: String) -> Result<Proposal, String> {
        let name = name.to_ascii_lowercase();
        let replaces = self.check_name(&speaker, &name)?;
        if body.trim().is_empty() || body.len() > 65536 {
            return Err("Include the workflow instructions in at most 64 KB.".into());
        }
        let speaker_name = self.now().view.roster.get(&speaker).ok_or("That bot is gone.")?.name.clone();
        Ok(Proposal { speaker, speaker_name, name, body, replaces })
    }

    pub(super) fn save_skill(&self, proposal: &Proposal) -> Result<(), String> {
        let Proposal { speaker, name, body, .. } = proposal;
        self.check_name(speaker, name)?;
        if self.now().current() != speaker {
            return Err("The bot changed. Ask it to save the skill again.".into());
        }
        self.change_skills(|skills| {
            skills.saved.insert(name.clone(), Saved { owner: Some(speaker.clone()), body: body.clone() });
        })
    }

    pub(super) fn chat_skill(&self, state: &State, text: &str) -> Result<Option<String>, Error> {
        let Some((name, loosely)) = command(text) else { return Ok(None) };
        let found = self.shelf(state, state.current()).find(&name, loosely).map_err(Error::new)?;
        Ok(found.map(|skill| skill.text))
    }
}

fn valid(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

pub(super) fn command(task: &str) -> Option<(String, bool)> {
    let lower = task.trim().to_lowercase();
    let (name, loosely) = if let Some(slash) = lower.strip_prefix('/') {
        (slash.split_whitespace().next()?, false)
    } else {
        let words = lower.strip_prefix("run ").or_else(|| lower.strip_prefix("use "))?;
        let words = words.strip_prefix("the ").unwrap_or(words);
        let (name, rest) = words.split_once(" skill")?;
        if rest.starts_with(char::is_alphanumeric) {
            return None;
        }
        (name, true)
    };
    Some((name.split_whitespace().collect::<Vec<_>>().join("-"), loosely))
}

fn skill_roots(home: &Path, runner: &str) -> Vec<PathBuf> {
    let mut roots = vec![];
    match runner {
        "Claude Code" => roots.push(home.join(".claude/skills")),
        "Codex" => roots.push(home.join(".codex/skills")),
        "Antigravity" => {
            roots.push(home.join(".gemini/skills"));
            let plugins = |path| {
                let mut folders: Vec<_> =
                    fs::read_dir(path).into_iter().flatten().flatten().map(|entry| entry.path().join("skills")).collect();
                folders.sort();
                folders
            };
            roots.extend(plugins(home.join(".gemini/config/plugins")));
            #[cfg(feature = "direct")]
            if std::env::var_os("GUCCIBOT_ANTIGRAVITY").is_none()
                && home == guccibot_core::place::home()
                && let Ok(Some(profile)) = guccibot_core::direct::antigravity::profile()
            {
                roots.extend(plugins(profile.join("config/plugins")));
            }
        }
        _ => {}
    }
    roots.push(home.join(".agents/skills"));
    roots
}

fn read_skill(home: &Path, runner: &str, name: &str) -> Result<Option<(PathBuf, String)>, String> {
    find_skill(&skill_roots(home, runner), name)
}

fn find_skill(roots: &[PathBuf], name: &str) -> Result<Option<(PathBuf, String)>, String> {
    if !valid(name) {
        return Err("Use a skill name like free-disk-space.".into());
    }
    for root in roots {
        let file = root.join(name).join("SKILL.md");
        let Some(body) = read_body(&file, name)? else { continue };
        return Ok(Some((file, body)));
    }
    Ok(None)
}

fn read_body(file: &Path, name: &str) -> Result<Option<String>, String> {
    if file.metadata().is_ok_and(|info| !info.is_file()) {
        return Err(format!("Couldn’t open {name}. Expected a regular file."));
    }
    let mut body = String::new();
    let mut input = match File::open(file) {
        Ok(file) => file.take(65537),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Couldn’t open {name}. {e}")),
    };
    input.read_to_string(&mut body).map_err(|e| format!("Couldn’t read {name}. {e}"))?;
    if body.len() > 65536 || body.trim().is_empty() {
        return Err(format!("The {name} skill must contain instructions of at most 64 KB."));
    }
    Ok(Some(body))
}

fn project_skill(file: &Path) -> Result<(String, String), String> {
    let invalid = "Choose SKILL.md inside a skill folder such as morning-report.";
    let folder = file.parent().ok_or(invalid)?;
    let name = folder.file_name().and_then(|part| part.to_str()).ok_or(invalid)?;
    if file.file_name().is_none_or(|part| part != "SKILL.md") || !valid(name) {
        return Err(invalid.into());
    }
    let mut body = read_body(file, name)?.ok_or("That file is no longer available.")?;
    if let Some(parent) = folder.parent()
        && [".agents/skills", ".claude/skills", ".codex/skills", ".gemini/skills"].iter().any(|suffix| parent.ends_with(suffix))
        && let Some(root) = parent.ancestors().nth(2)
    {
        body.push_str(&format!("\n\nRun relative commands in {}.", root.display()));
    }
    Ok((name.into(), body))
}

fn installed_skills(home: &Path, runner: &str) -> Vec<RoundSkill> {
    let mut names = BTreeSet::new();
    let roots = skill_roots(home, runner);
    for root in &roots {
        let Ok(entries) = fs::read_dir(root) else { continue };
        for entry in entries.flatten() {
            if let Ok(name) = entry.file_name().into_string() {
                names.insert(name.to_ascii_lowercase());
            }
        }
    }
    names
        .into_iter()
        .filter_map(|name| {
            let (_, body) = find_skill(&roots, &name).ok()??;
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
