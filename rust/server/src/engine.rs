//! Every call to the bots' engine. See "The engine" in docs/homes.md.

use std::time::Duration;

use guccibot_home::{
    bot::{Home, Setup, Status},
    vault::BotVault,
    view::Phase,
};
use tokio::time::timeout;

/// How long the bots' programs have to end.
const ENDING: Duration = Duration::from_secs(10);

pub struct Engine(Home);

impl Engine {
    /// Wakes up the bots in the user's own folder. The secrets need their place before this.
    pub fn start() -> Self {
        Self(Home::start(Setup::real(), None))
    }

    /// For the devices, which each get a seat of their own. The server has none, as nobody looks at it.
    pub fn home(&self) -> Home {
        self.0.clone()
    }

    /// The names of the bots, and how they are in words for the user.
    pub async fn status(&self) -> (Vec<String>, String) {
        let Some(status) = self.0.status().await else { return (vec![], "The bots have ended.".into()) };
        let doing = doing(&status);
        (status.bots, doing)
    }

    /// Ends the bots' programs.
    pub async fn end(&self) {
        if timeout(ENDING, self.0.quit()).await.is_err() {
            log::warn!("The bots' programs took too long to end");
        }
    }
}

fn doing(status: &Status) -> String {
    match (&status.phase, &status.problem) {
        (Phase::Broken(problem), _) | (_, Some(problem)) => problem.clone(),
        (Phase::Loading(what), _) => what.clone(),
        (Phase::Choosing, _) => "Waiting for you to choose what runs the bots, on a device you join.".into(),
        _ => status.agent.as_ref().map_or("Ready.".into(), |agent| format!("Ready, with {agent}.")),
    }
}

/// How many secrets the bots have, or why nobody can tell.
pub fn secrets() -> Result<usize, String> {
    BotVault::system().names().map(|names| names.len())
}
