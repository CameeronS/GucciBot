use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;
use unicode_segmentation::UnicodeSegmentation;

#[cfg(feature = "direct")]
use crate::direct::threads::Direct;
use crate::{Result, connection::T3Connection, orders::ThreadRef, place};

/// Every status of a thread that is doing something.
const ACTIVE: [&str; 5] = ["running", "waiting", "starting", "queued", "preparing"];
/// How long what is known about a machine counts as recent.
const RECENT: SignedDuration = SignedDuration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub text: String,
    /// The same facts without the passing of time, to tell whether anything changed.
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    /// Nothing for this computer.
    pub id: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub thread_id: String,
    pub project_id: String,
    pub title: String,
    pub status: String,
    pub waiting_for_input: Option<bool>,
    pub pending_background_tasks: Option<Vec<serde::de::IgnoredAny>>,
    pub updated_at: String,
}

impl Thread {
    fn needs_answer(&self) -> bool {
        self.waiting_for_input == Some(true)
    }

    fn is_active(&self) -> bool {
        self.needs_answer()
            || self.pending_background_tasks.as_ref().is_some_and(|tasks| !tasks.is_empty())
            || ACTIVE.contains(&self.status.as_str())
    }

    fn state(&self) -> &str {
        match self.status.as_str() {
            _ if self.needs_answer() => "needs the user's answer",
            "waiting" => "waiting",
            _ if self.is_active() => "running",
            status => status,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub title: String,
    pub workspace_root: Option<String>,
}

impl Project {
    fn is_own(&self) -> bool {
        self.workspace_root.as_deref().is_some_and(place::is_own)
    }
}

/// What one machine was doing when it was last checked.
#[derive(Debug, Clone)]
pub struct State {
    pub threads: Vec<Thread>,
    pub projects: Vec<Project>,
    pub checked: Timestamp,
}

impl State {
    /// Leaves out T3Bot's own threads, and helpers inside other threads, which can't be messaged.
    fn visible(&self) -> Vec<&Thread> {
        let own: HashSet<_> = self.projects.iter().filter(|project| project.is_own()).map(|project| &project.id).collect();
        let is_visible =
            |thread: &&Thread| !own.contains(&thread.project_id) && !thread.thread_id.starts_with("thread:subagent:");
        self.threads.iter().filter(is_visible).collect()
    }
}

#[derive(Deserialize)]
struct Links {
    links: Vec<Link>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    environment_id: String,
    label: String,
    status: String,
}

#[derive(Deserialize)]
struct Threads {
    threads: Vec<Thread>,
}

#[derive(Deserialize)]
struct Projects {
    projects: Vec<Project>,
}

/// A thread the user could talk to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub thread: ThreadRef,
    pub name: String,
    pub machine: String,
}

/// What is going on across all the user's machines, gathered while they are still talking so the
/// brain can answer without looking anything up. Copies share what they know.
#[derive(Clone)]
pub struct Overview {
    source: Source,
    known: Arc<Mutex<Known>>,
}

#[derive(Clone)]
enum Source {
    T3(T3Connection),
    #[cfg(feature = "direct")]
    Direct(Arc<Direct>),
}

#[derive(Debug)]
struct Known {
    /// This computer comes first.
    machines: Vec<Machine>,
    states: HashMap<String, State>,
    /// The names of the machines being checked, and `LINKS` while the list of machines is.
    checking: HashSet<String>,
}

const LINKS: &str = "links";

impl Overview {
    pub fn new(connection: T3Connection) -> Self {
        Self::of(Source::T3(connection))
    }

    /// Only of the threads T3Bot runs itself, which are all on this computer.
    #[cfg(feature = "direct")]
    pub fn direct(direct: Arc<Direct>) -> Self {
        Self::of(Source::Direct(direct))
    }

    fn of(source: Source) -> Self {
        let this = Machine { id: None, name: format!("This {}", place::COMPUTER) };
        let known = Known { machines: vec![this], states: HashMap::new(), checking: HashSet::new() };
        Self { source, known: Arc::new(Mutex::new(known)) }
    }

    /// Starts checking every machine at once. Machines still being checked are left to finish.
    pub fn refresh(&self) {
        let known = &mut *self.known.lock().unwrap();
        for machine in &known.machines {
            self.check(&mut known.checking, machine);
        }
        #[cfg_attr(not(feature = "direct"), expect(irrefutable_let_patterns))]
        let Source::T3(connection) = &self.source else { return };
        if !known.checking.insert(LINKS.into()) {
            return;
        }
        let (this, connection) = (self.clone(), connection.clone());
        tokio::spawn(async move {
            let found: Result<Links> = connection.call("t3_environment_links", json!({})).await;
            let known = &mut *this.known.lock().unwrap();
            if let Ok(found) = found {
                let reachable = found.links.into_iter().filter(|link| link.status == "reachable");
                known.machines.truncate(1);
                known.machines.extend(reachable.map(|link| Machine { id: Some(link.environment_id), name: link.label }));
                for machine in known.machines.iter().filter(|machine| !known.states.contains_key(&machine.name)) {
                    this.check(&mut known.checking, machine);
                }
            }
            known.checking.remove(LINKS);
        });
    }

    /// The latest overview. Gives machines it knows nothing recent about a moment, then goes with what
    /// it has, so one slow machine doesn't hold up every answer.
    pub async fn report(&self, patience: Duration) -> Option<Report> {
        let deadline = Instant::now() + patience;
        self.wait(deadline, |known| {
            let now = Timestamp::now();
            let is_recent = |state: &State| now.duration_since(state.checked) <= RECENT;
            known.machines.iter().all(|machine| known.states.get(&machine.name).is_some_and(is_recent))
        })
        .await;
        // With no facts at all yet, a little longer still beats making the brain look it up.
        self.wait(deadline + Duration::from_secs(2), |known| !known.states.is_empty()).await;
        let known = self.known.lock().unwrap();
        (!known.states.is_empty()).then(|| write(&known.machines, &known.states, Timestamp::now()))
    }

    /// Waits until enough is known, nothing is being checked any more, or time is up.
    async fn wait(&self, deadline: Instant, is_enough: impl Fn(&Known) -> bool) {
        let is_over = || {
            let known = self.known.lock().unwrap();
            known.checking.is_empty() || is_enough(&known)
        };
        while Instant::now() < deadline && !is_over() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn check(&self, checking: &mut HashSet<String>, machine: &Machine) {
        if !checking.insert(machine.name.clone()) {
            return;
        }
        let (this, Machine { id, name }) = (self.clone(), machine.clone());
        tokio::spawn(async move {
            let found = this.look(id.as_deref()).await;
            let known = &mut *this.known.lock().unwrap();
            if let Ok((threads, projects)) = found {
                let projects =
                    projects.or_else(|| known.states.get(&name).map(|state| state.projects.clone())).unwrap_or_default();
                known.states.insert(name.clone(), State { threads, projects, checked: Timestamp::now() });
            }
            known.checking.remove(&name);
        });
    }

    /// The threads on a machine, and its projects if it would say.
    async fn look(&self, machine: Option<&str>) -> Result<(Vec<Thread>, Option<Vec<Project>>)> {
        let connection = match &self.source {
            Source::T3(connection) => connection,
            #[cfg(feature = "direct")]
            Source::Direct(direct) => return Ok((direct.threads(), Some(direct.projects()))),
        };
        let on_machine = |mut arguments: Value| {
            if let Some(id) = machine {
                arguments["environmentId"] = id.into();
            }
            arguments
        };
        let busy = json!({"allProjects": true, "statuses": ACTIVE, "limit": 30});
        let recent = json!({"allProjects": true, "limit": 8});
        let (busy, recent, projects) = tokio::try_join!(
            connection.call::<Threads>("t3_thread_list", on_machine(busy)),
            connection.call::<Threads>("t3_thread_list", on_machine(recent)),
            async { Ok(connection.call::<Projects>("t3_project_list", on_machine(json!({"limit": 50}))).await.ok()) },
        )?;
        let mut threads = busy.threads;
        let known: HashSet<_> = threads.iter().map(|thread| thread.thread_id.clone()).collect();
        threads.extend(recent.threads.into_iter().filter(|thread| !known.contains(&thread.thread_id)));
        Ok((threads, projects.map(|found| found.projects)))
    }

    pub fn contacts(&self) -> Vec<Contact> {
        let known = self.known.lock().unwrap();
        let mut all = vec![];
        for machine in &known.machines {
            let Some(state) = known.states.get(&machine.name) else { continue };
            all.extend(state.visible().into_iter().map(|thread| Contact {
                thread: ThreadRef { id: thread.thread_id.clone(), environment: machine.id.clone() },
                name: thread.title.clone(),
                machine: machine.name.clone(),
            }));
        }
        all
    }
}

/// Puts what is known into words. `states` goes by machine name.
pub fn write(machines: &[Machine], states: &HashMap<String, State>, now: Timestamp) -> Report {
    let ago = |time: Timestamp| match now.duration_since(time).as_secs() / 60 {
        ..1 => "just now".into(),
        minutes @ 1..60 => format!("{minutes} min ago"),
        minutes @ 60..2880 => format!("{} h ago", minutes / 60),
        minutes => format!("{} days ago", minutes / 1440),
    };
    let (mut text, mut key) = (vec![], vec![]);
    for machine in machines {
        let name = &machine.name;
        key.push(name.clone());
        let Some(state) = states.get(name) else {
            text.push(format!("{name}: still being checked."));
            continue;
        };
        let id = machine.id.as_ref().map(|id| format!(" (environmentId {id})")).unwrap_or_default();
        let is_stale = now.duration_since(state.checked) > RECENT;
        let stale = if is_stale { format!(", checked {}", ago(state.checked)) } else { String::new() };
        text.push(format!("{name}{id}{stale}:"));
        let threads = state.visible();
        if !threads.iter().any(|thread| thread.is_active()) {
            text.push("- nothing running".into());
        }
        for thread in threads {
            let title: String = thread.title.replace('\n', " ").graphemes(true).take(90).collect();
            let project = state.projects.iter().find(|project| project.id == thread.project_id);
            let place = project.map(|project| format!(" in {}", project.title)).unwrap_or_default();
            let when = thread.updated_at.parse().map(|time| format!(", {}", ago(time))).unwrap_or_default();
            let fact = format!("- {}: \"{title}\"{place}", thread.state());
            text.push(format!("{fact}{when} [{}]", thread.thread_id));
            key.push(fact);
        }
        let projects: Vec<_> = state
            .projects
            .iter()
            .filter(|project| !project.is_own())
            .map(|project| format!("{} [{}]", project.title, project.id))
            .collect();
        if !projects.is_empty() {
            let projects = projects.join(", ");
            text.push(format!("- projects: {projects}"));
            key.push(projects);
        }
    }
    Report { text: text.join("\n"), key: key.join("\n") }
}
