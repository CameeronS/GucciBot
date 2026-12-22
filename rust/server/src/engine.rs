//! Every call to the bots' engine. It has `Bot` now and `Home` once that's there, and nothing else has to change then:
//! see "The engine" in docs/homes.md.

use std::{sync::Arc, time::Duration};

use futures_util::{FutureExt, future::ready};
use guccibot_home::{
    bot::{Bot, Change, Senses, Setup},
    vault::BotVault,
    view::Phase,
    voice::{Heard, Line},
};
use tokio::{sync::Notify, time::timeout};

const NO_SOUND: &str = "This home has no microphone or speakers. The device you talk on has them.";
const NO_CLIPBOARD: &str = "This home has no clipboard.";
/// How long the bots' programs have to end.
const ENDING: Duration = Duration::from_secs(10);

pub struct Engine {
    bot: Bot,
    has_ended: Arc<Notify>,
}

impl Engine {
    /// Wakes up the bots in the user's own folder. The secrets need their place before this.
    pub fn start() -> Self {
        let has_ended = Arc::new(Notify::new());
        let ending = has_ended.clone();
        // The rest is for a device to react to.
        let tell = move |change| {
            if matches!(change, Change::Quit) {
                ending.notify_one();
            }
        };
        let setup = Setup::real(senses(), Arc::new(|_| false), |_| Err(NO_CLIPBOARD.into()), None);
        Self { bot: Bot::start(setup, tell, None), has_ended }
    }

    pub fn bots(&self) -> Vec<String> {
        self.bot.view().roster.bots().iter().map(|bot| bot.name.clone()).collect()
    }

    /// How the bots are, in words for the user.
    pub fn doing(&self) -> String {
        let view = self.bot.view();
        match (view.phase, view.agents.problem) {
            (Phase::Broken(problem), _) | (_, Some(problem)) => problem,
            (Phase::Loading(what), _) => what,
            (Phase::Choosing, _) => "Waiting for you to choose what runs the bots, on a device you join.".into(),
            _ => view.agents.found.map_or("Ready.".into(), |agent| format!("Ready, with {agent}.")),
        }
    }

    /// Ends the bots' programs.
    pub async fn end(&self) {
        self.bot.quit();
        if timeout(ENDING, self.has_ended.notified()).await.is_err() {
            log::warn!("The bots' programs took too long to end");
        }
    }
}

/// How many secrets the bots have, or why nobody can tell.
pub fn secrets() -> Result<usize, String> {
    BotVault::system().names().map(|names| names.len())
}

fn senses() -> Senses {
    Senses {
        elevenlabs: None,
        line: Arc::new(Silence),
        may_listen: || ready(false).boxed_local(),
        load_voice: Arc::new(|_| Err(NO_SOUND.into())),
        load_ears: Arc::new(|_, _| Err(NO_SOUND.into())),
    }
}

struct Silence;

impl Line for Silence {
    fn listen(&self, _: bool, _: Heard) -> Result<Vec<f32>, String> {
        Err(NO_SOUND.into())
    }

    fn stop_listening(&self) {}

    fn stand_by(&self, _: bool) {}

    fn play(&self, _: &[f32], _: u32, _: usize) {}

    fn stop_playing(&self) {}

    fn set_low(&self, _: bool) {}

    fn is_playing(&self) -> bool {
        false
    }

    fn reached(&self) -> Option<usize> {
        None
    }
}
