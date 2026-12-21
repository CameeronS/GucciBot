use std::rc::Rc;

use futures_util::future::BoxFuture;
use guccibot_core::{
    Error, Result,
    bundle::{BotBundle, BundleRule},
    direct::{BotDetail, BotSummary, Fleet, ModelSummary, RoundSummary},
    roster::Profile,
    rounds::Round,
};
use tokio::sync::{mpsc, oneshot};

use super::{Bots, Job};

const JOB_PREVIEW_CHARS: usize = 120;

pub(super) struct FleetBridge {
    jobs: mpsc::WeakUnboundedSender<Job>,
}

impl FleetBridge {
    pub(super) fn new(jobs: mpsc::WeakUnboundedSender<Job>) -> Self {
        Self { jobs }
    }

    fn ask<T: Send + 'static>(
        &self, work: impl FnOnce(&Rc<Bots>) -> Result<T> + Send + 'static,
    ) -> BoxFuture<'static, Result<T>> {
        let jobs = self.jobs.clone();
        Box::pin(async move {
            let jobs = jobs.upgrade().ok_or_else(|| Error::new("GucciBot is closing."))?;
            let (send, recv) = oneshot::channel();
            jobs.send(Box::new(move |bots| _ = send.send(work(bots)))).map_err(|_| Error::new("GucciBot is closing."))?;
            recv.await.map_err(|_| Error::new("GucciBot is closing."))?
        })
    }
}

impl Fleet for FleetBridge {
    fn list_bots(&self) -> BoxFuture<'static, Result<Vec<BotSummary>>> {
        self.ask(|bots| {
            let state = bots.now();
            Ok(state
                .view
                .roster
                .bots()
                .iter()
                .map(|bot| BotSummary {
                    id: bot.id.clone(),
                    name: bot.name.clone(),
                    tag: bot.tag.as_str().to_owned(),
                    job_preview: bot.job.chars().take(JOB_PREVIEW_CHARS).collect(),
                    model: bot.model.clone(),
                    voice: bot.voice.clone(),
                    is_on_team: state.on_team(&bot.id),
                    rule_count: bot.rules.iter().filter(|rule| !rule.is_allowance()).count(),
                    skill_count: bots.owned_skills(&bot.id).len(),
                    round_count: bot.rounds.len(),
                    last_activity_at: bot.last_activity_at,
                })
                .collect())
        })
    }

    fn read_bot(&self, id_or_name: String) -> BoxFuture<'static, Result<BotDetail>> {
        self.ask(move |bots| read_bot_detail(bots, &id_or_name))
    }

    fn list_models(&self) -> BoxFuture<'static, Result<Vec<ModelSummary>>> {
        self.ask(|bots| {
            let state = bots.now();
            Ok(state
                .view
                .models
                .iter()
                .map(|model| ModelSummary { id: model.id.clone(), name: model.name.clone(), provider: model.provider.clone() })
                .collect())
        })
    }

    fn create_bot(&self, bundle: BotBundle) -> BoxFuture<'static, Result<BotDetail>> {
        self.ask(move |bots| {
            let id = bots.install_bundle_quiet(bundle).map_err(Error::new)?;
            read_bot_detail(bots, &id)
        })
    }
}

fn read_bot_detail(bots: &Bots, id_or_name: &str) -> Result<BotDetail> {
    let state = bots.now();
    let bot = state
        .view
        .roster
        .get(id_or_name)
        .or_else(|| state.view.roster.named(id_or_name))
        .ok_or_else(|| Error::new(format!("No bot found matching '{id_or_name}'.")))?;
    let mut owned_skills: Vec<String> = bots.owned_skills(&bot.id).into_iter().map(|skill| skill.name).collect();
    owned_skills.sort();
    Ok(detail_of(bot, state.on_team(&bot.id), owned_skills))
}

fn detail_of(bot: &Profile, is_on_team: bool, owned_skills: Vec<String>) -> BotDetail {
    BotDetail {
        id: bot.id.clone(),
        name: bot.name.clone(),
        tag: bot.tag.as_str().to_owned(),
        job: bot.job.clone(),
        voice: bot.voice.clone(),
        model: bot.model.clone(),
        reasoning: bot.reasoning.clone(),
        is_on_team,
        rules: bot
            .rules
            .iter()
            .filter(|rule| !rule.is_allowance())
            .map(|rule| BundleRule { text: rule.text.clone(), is_on: rule.is_on, kind: rule.kind })
            .collect(),
        owned_skills,
        rounds: bot.rounds.iter().map(round_summary).collect(),
        last_activity_at: bot.last_activity_at,
    }
}

fn round_summary(round: &Round) -> RoundSummary {
    RoundSummary {
        id: round.id.clone(),
        name: round.name.clone(),
        source: round.source.clone(),
        minutes: round.minutes,
        schedule: round.schedule,
        weekday: round.weekday,
        run_in: round.run_in,
        paused: round.paused,
        last: round.last,
        failures: round.failures,
        result: round.result.clone(),
    }
}
