#[cfg(feature = "direct")]
use std::sync::{Arc, Mutex};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

use guccibot_core::Error;
use guccibot_core::bundle::BundleSkill;
#[cfg(feature = "direct")]
use guccibot_core::direct::Skills;
use serde::{Deserialize, Serialize};

#[cfg(feature = "direct")]
use super::permissions::Policy;
use super::{Bot, Bots, RoundSkill, State, elsewhere};

const MANAGED_SHELL: &str = "\n\nFor shell commands, use GucciBot's run_command tool. Use run_with_secrets for Vault secrets.";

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

#[derive(PartialEq, Eq)]
enum Access {
    Unavailable,
    Disabled,
    Enabled,
}

impl Library {
    pub(super) fn forget(&mut self, id: &str) {
        self.access.remove(id);
        self.saved.retain(|_, skill| skill.owner.as_deref() != Some(id));
    }

    fn skill_access(&self, id: &str, name: &str, team: bool) -> Access {
        let default = match self.saved.get(name) {
            Some(Saved { owner: Some(owner), .. }) if owner != id => return Access::Unavailable,
            Some(Saved { owner, .. }) => owner.is_some(),
            None => !team,
        };
        if self.access.get(id).and_then(|map| map.get(name)).copied().unwrap_or(default) {
            Access::Enabled
        } else {
            Access::Disabled
        }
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

    pub fn saved(&self, state: &State) -> String {
        let Self { speaker_name: bot, name, .. } = self;
        if !state.can_use_skill(&self.speaker, name) {
            return format!("Saved /{name} for {bot} only. It’s still off. Turn it on in Bot Profile → Skills.");
        }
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
        let Self { owned, private, enabled } = self;
        let mut usable: Vec<_> = owned.into_iter().chain(private).filter(|skill| enabled.contains(&skill.name)).collect();
        usable.sort_by(|a, b| a.name.cmp(&b.name));
        usable
    }
}

pub(super) struct Skill {
    pub name: String,
    pub text: String,
}

enum Source<'a> {
    Saved(&'a Saved),
    Installed(PathBuf),
}

impl Source<'_> {
    fn owned(&self) -> bool {
        matches!(self, Self::Saved(Saved { owner: Some(_), .. }))
    }

    fn body(&self, name: &str) -> Result<Cow<'_, str>, String> {
        match self {
            Self::Saved(skill) => Ok(Cow::Borrowed(&skill.body)),
            Self::Installed(file) => {
                read_body(file, name)?.map(Cow::Owned).ok_or_else(|| format!("Couldn’t find {name}/SKILL.md."))
            }
        }
    }
}

pub(super) struct Shelf {
    bot: String,
    on_team: bool,
    runner: Option<String>,
    library: Library,
    home: PathBuf,
    folder: PathBuf,
}

impl Shelf {
    pub fn new(bot: String, on_team: bool, runner: Option<&str>, library: Library, home: PathBuf, folder: PathBuf) -> Self {
        Self { bot, on_team, runner: runner.map(str::to_owned), library, home, folder }
    }

    fn inventory(&self) -> BTreeMap<String, Source<'_>> {
        let roots = self.runner.iter().flat_map(|runner| skill_roots(&self.home, &self.folder, runner));
        self.library.inventory(roots)
    }

    fn connections(&self) -> Connections {
        let mut list = Connections::default();
        for (name, source) in self.inventory() {
            let access = self.library.skill_access(&self.bot, &name, self.on_team);
            if access == Access::Unavailable {
                continue;
            }
            let Ok(body) = source.body(&name) else { continue };
            if access == Access::Enabled {
                list.enabled.insert(name.clone());
            }
            let skill = RoundSkill { name, description: skill_description(&body) };
            if source.owned() {
                list.owned.push(skill);
            } else {
                list.private.push(skill);
            }
        }
        list
    }

    pub fn find(&self, name: &str, loosely: bool) -> Result<Option<Skill>, String> {
        if !valid(name) {
            return Ok(None);
        }
        let inventory = self.inventory();
        if let Some(source) = inventory.get(name) {
            return self.resolve(name, source).map(Some);
        }
        if !loosely {
            return Ok(None);
        }
        fn words(name: &str) -> BTreeSet<&str> {
            name.split(['-', '_']).filter(|word| !word.is_empty()).collect()
        }
        let wanted = words(name);
        if wanted.is_empty() {
            return Ok(None);
        }
        let mut matches = inventory
            .iter()
            .filter(|(name, _)| wanted.is_subset(&words(name)))
            .filter_map(|(name, source)| self.resolve(name, source).ok());
        Ok(match (matches.next(), matches.next()) {
            (Some(only), None) => Some(only),
            _ => None,
        })
    }

    fn resolve(&self, name: &str, source: &Source<'_>) -> Result<Skill, String> {
        match self.library.skill_access(&self.bot, name, self.on_team) {
            Access::Unavailable => return Err(format!("The /{name} skill isn’t available to this bot.")),
            Access::Disabled => return Err(format!("Enable /{name} for this bot under Bot Profile → Skills.")),
            Access::Enabled => {}
        }
        let body = source.body(name)?;
        let text = match source {
            Source::Saved(_) => format!("\n\nUse the /{name} skill:\n{body}"),
            Source::Installed(file) => format!("\n\nUse the skill in {}:\n{body}", file.display()),
        };
        let note = if self.runner.as_deref() == Some("Codex") { MANAGED_SHELL } else { "" };
        Ok(Skill { name: name.into(), text: format!("{note}{text}") })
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
        self.skills.skill_access(id, name, self.on_team(id)) == Access::Enabled
    }
}

impl Bot {
    pub(crate) async fn skill_connections(&self, bot: String) -> Result<Connections, String> {
        let (send, receive) = tokio::sync::oneshot::channel();
        self.run(move |bots| {
            let state = bots.now();
            _ = send.send((state.current() == bot).then(|| bots.shelf(&state, &bot, state.task_runner())));
        });
        let Some(shelf) = receive.await.ok().flatten() else {
            return Err("The selected bot changed.".into());
        };
        Ok(elsewhere(move || shelf.connections()).await)
    }

    /// What a round of the current bot can use with this runner.
    pub(crate) async fn skills_with(&self, runner: String) -> Vec<RoundSkill> {
        let (send, receive) = tokio::sync::oneshot::channel();
        self.run(move |bots| {
            let state = bots.now();
            _ = send.send(bots.shelf(&state, state.current(), Some(&runner)));
        });
        let Ok(shelf) = receive.await else { return vec![] };
        elsewhere(move || shelf.connections()).await.usable()
    }

    pub(crate) async fn round_skills(&self) -> Vec<RoundSkill> {
        let bot = self.view().roster.current().id.clone();
        self.skill_connections(bot).await.map(Connections::usable).unwrap_or_default()
    }

    pub(crate) async fn import_skill(&self, bot: String, file: PathBuf) -> Result<(), String> {
        let (name, body) = elsewhere(move || imported_skill(&file)).await?;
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
                    && state.skills.skill_access(&bot, &name, state.on_team(&bot)) != Access::Unavailable
                    && bots
                        .shelf(&state, &bot, state.task_runner())
                        .inventory()
                        .get(&name)
                        .is_some_and(|source| source.body(&name).is_ok())
            };
            _ = send.send(if available {
                bots.change_skills(|skills| {
                    skills.access.entry(bot).or_default().insert(name, on);
                })
            } else {
                Err("This skill is no longer available to this bot.".into())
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

    pub(super) fn shelf(&self, state: &State, id: &str, runner: Option<&str>) -> Shelf {
        Shelf::new(id.into(), state.on_team(id), runner, state.skills.clone(), self.setup.home.clone(), self.setup.folder(id))
    }

    fn check_name(&self, speaker: &str, name: &str) -> Result<bool, String> {
        if !valid(name) || name == "notion" || name.len() > 80 {
            return Err("Use a short skill name like daily-report.".into());
        }
        let saved = self.now().skills.saved.get(name).map(|skill| skill.owner.as_deref() == Some(speaker));
        if saved == Some(true) {
            return Ok(true);
        }
        let folder = self.setup.folder(speaker);
        let roots =
            ["Claude Code", "Codex", "Antigravity"].into_iter().flat_map(|runner| skill_roots(&self.setup.home, &folder, runner));
        if self.now().skills.inventory(roots).contains_key(name) {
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

    pub(super) fn owned_skills(&self, id: &str) -> Vec<BundleSkill> {
        self.now()
            .skills
            .saved
            .iter()
            .filter(|(_, skill)| skill.owner.as_deref() == Some(id))
            .map(|(name, skill)| BundleSkill { name: name.clone(), body: skill.body.clone() })
            .collect()
    }

    pub(super) fn check_bundle_skills(&self, skills: &[BundleSkill]) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        let state = self.now();
        let roots = ["Claude Code", "Codex", "Antigravity"]
            .into_iter()
            .flat_map(|runner| skill_roots(&self.setup.home, &self.setup.home, runner));
        let inventory = state.skills.inventory(roots);
        for skill in skills {
            let name = &skill.name;
            if !valid(name) || name.chars().any(|c| c.is_ascii_uppercase()) || name == "notion" || name.len() > 80 {
                return Err("Use a short skill name like daily-report.".into());
            }
            if !seen.insert(name.as_str()) {
                return Err(format!("Duplicate skill /{name} in bundle."));
            }
            if skill.body.trim().is_empty() || skill.body.len() > 65536 {
                return Err("Include the workflow instructions in at most 64 KB.".into());
            }
            if inventory.contains_key(name) {
                return Err(format!("A skill named /{name} already exists. Choose another name."));
            }
        }
        Ok(())
    }

    pub(super) fn install_owned_skills(&self, id: &str, skills: &[BundleSkill]) -> Result<(), String> {
        self.check_bundle_skills(skills)?;
        if skills.is_empty() {
            return Ok(());
        }
        self.change_skills(|library| {
            for skill in skills {
                library.saved.insert(skill.name.clone(), Saved { owner: Some(id.to_owned()), body: skill.body.clone() });
            }
        })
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
        let found = self.shelf(state, state.current(), state.task_runner()).find(&name, loosely).map_err(Error::new)?;
        Ok(found.map(|skill| skill.text))
    }
}

fn valid(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

pub(super) fn command(task: &str) -> Option<(String, bool)> {
    let lower = task.trim().to_lowercase();
    let request = lower.strip_prefix("run ").or_else(|| lower.strip_prefix("use ")).map(str::trim_start);
    let words = request.unwrap_or(&lower);
    if let Some(explicit) = words.strip_prefix(['/', '$']) {
        let token = explicit.split(char::is_whitespace).next()?;
        let token = token.strip_prefix("pstack:").unwrap_or(token);
        let name = token.trim_end_matches(['.', ',', ':', ';', '!', '?']);
        return valid(name).then(|| (name.into(), false));
    }
    let words = request?;
    let words = words.strip_prefix("the ").unwrap_or(words);
    let (name, rest) = words.split_once(" skill")?;
    if rest.starts_with(char::is_alphanumeric) {
        return None;
    }
    Some((name.split_whitespace().collect::<Vec<_>>().join("-"), true))
}

fn skill_roots(home: &Path, folder: &Path, runner: &str) -> Vec<PathBuf> {
    let mut roots = vec![];
    for base in [folder, home] {
        match runner {
            "Claude Code" => roots.push(base.join(".claude/skills")),
            "Codex" => roots.push(base.join(".codex/skills")),
            "Antigravity" => {
                roots.push(base.join(".gemini/skills"));
                let plugins = |path| {
                    let mut folders: Vec<_> =
                        fs::read_dir(path).into_iter().flatten().flatten().map(|entry| entry.path().join("skills")).collect();
                    folders.sort();
                    folders
                };
                roots.extend(plugins(base.join(".gemini/config/plugins")));
                #[cfg(feature = "direct")]
                if std::env::var_os("GUCCIBOT_ANTIGRAVITY").is_none()
                    && base == home
                    && home == guccibot_core::place::home()
                    && let Ok(Some(profile)) = guccibot_core::direct::antigravity::profile()
                {
                    roots.extend(plugins(profile.join("config/plugins")));
                }
            }
            _ => {}
        }
        roots.push(base.join(".agents/skills"));
    }
    roots
}

impl Library {
    fn inventory(&self, roots: impl IntoIterator<Item = PathBuf>) -> BTreeMap<String, Source<'_>> {
        let mut skills: BTreeMap<_, _> = self.saved.iter().map(|(name, skill)| (name.clone(), Source::Saved(skill))).collect();
        let mut visited = BTreeSet::new();
        for root in roots {
            let Ok(canonical_root) = root.canonicalize() else { continue };
            let mut queue = VecDeque::from([root]);
            while let Some(folder) = queue.pop_front() {
                let Ok(canonical_folder) = folder.canonicalize() else { continue };
                if !canonical_folder.starts_with(&canonical_root) || !visited.insert(canonical_folder) {
                    continue;
                }
                let Ok(entries) = fs::read_dir(folder) else { continue };
                let mut dirs: Vec<_> =
                    entries.flatten().map(|entry| entry.path()).filter(|path| !path.ends_with(".git") && path.is_dir()).collect();
                dirs.sort();
                for dir in dirs {
                    let file = dir.join("SKILL.md");
                    if !file.exists() {
                        queue.push_back(dir);
                        continue;
                    }
                    if let Some(name) = dir.file_name().and_then(|part| part.to_str()).filter(|name| valid(name)) {
                        skills.entry(name.to_ascii_lowercase()).or_insert(Source::Installed(file));
                    }
                }
            }
        }
        skills
    }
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

const PROJECT_ROOTS: [&str; 4] = [".agents/skills", ".codex/skills", ".claude/skills", ".gemini/skills"];

pub(super) fn project_skill(folder: &Path, name: &str) -> Result<Option<String>, String> {
    if !valid(name) {
        return Ok(None);
    }
    for root in PROJECT_ROOTS {
        'candidate: for prefix in ["", "pstack/skills"] {
            let relative = Path::new(root).join(prefix).join(name).join("SKILL.md");
            let mut file = folder.to_owned();
            for component in relative.iter() {
                file.push(component);
                match file.symlink_metadata() {
                    Ok(info) if info.is_symlink() => return Err(format!("Project skill /{name} cannot use symbolic links.")),
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue 'candidate,
                    Err(e) => return Err(format!("Couldn’t open {name}. {e}")),
                }
            }
            if let Some(body) = read_body(&file, name)? {
                return Ok(Some(format!("\n\nUse the skill in {}:\n{body}", file.display())));
            }
        }
    }
    Ok(None)
}

fn imported_skill(file: &Path) -> Result<(String, String), String> {
    let invalid = "Choose SKILL.md inside a skill folder such as morning-report.";
    let folder = file.parent().ok_or(invalid)?;
    let name = folder.file_name().and_then(|part| part.to_str()).ok_or(invalid)?;
    if file.file_name().is_none_or(|part| part != "SKILL.md") || !valid(name) {
        return Err(invalid.into());
    }
    let mut body = read_body(file, name)?.ok_or("That file is no longer available.")?;
    if let Some(parent) = folder.parent()
        && PROJECT_ROOTS.iter().any(|suffix| parent.ends_with(suffix))
        && let Some(root) = parent.ancestors().nth(2)
    {
        body.push_str(&format!("\n\nRun relative commands in {}.", root.display()));
    }
    Ok((name.into(), body))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_local_skills_stay_in_the_owners_profile_only() {
        let mut shelf = Shelf::new("one".into(), true, None, Library::default(), PathBuf::new(), PathBuf::new());
        shelf.library.saved.insert("audit".into(), Saved { owner: Some("one".into()), body: "Review changes.".into() });
        assert_eq!(shelf.connections().usable()[0].name, "audit");
        shelf.library.access.entry("one".into()).or_default().insert("audit".into(), false);
        shelf.library = serde_json::from_value(serde_json::to_value(&shelf.library).unwrap()).unwrap();
        let list = shelf.connections();
        assert_eq!(list.owned[0].name, "audit");
        assert!(list.usable().is_empty());
        assert!(shelf.find("audit", false).err().unwrap().contains("Enable /audit"));
        shelf.bot = "two".into();
        shelf.library.access.entry("two".into()).or_default().insert("audit".into(), true);
        assert!(shelf.connections().owned.is_empty());
        assert!(shelf.find("audit", false).is_err());
        shelf.bot = "one".into();
        shelf.library.access.get_mut("one").unwrap().insert("audit".into(), true);
        assert!(shelf.find("audit", false).unwrap().unwrap().text.contains("Review changes."));
    }
}
