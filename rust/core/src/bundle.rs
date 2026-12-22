use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    roster::{Appearance, Profile, Tag},
    rounds::{self, Round},
    rules::{self, Author, Rule},
};

pub const BUNDLE_VERSION: u32 = 1;
const MAX_SKILL_BYTES: usize = 65536;

fn default_true() -> bool {
    true
}

fn default_minutes() -> u32 {
    60
}

fn valid_skill_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotBundle {
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Tag::is_empty")]
    pub tag: Tag,
    #[serde(default)]
    pub job: String,
    #[serde(default)]
    pub voice: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<Appearance>,
    #[serde(default)]
    pub rules: Vec<BundleRule>,
    #[serde(default)]
    pub skills: Vec<BundleSkill>,
    #[serde(default)]
    pub rounds: Vec<BundleRound>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleRule {
    pub text: String,
    #[serde(default = "default_true", alias = "is_on")]
    pub is_on: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<rules::Kind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleSkill {
    pub name: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleRound {
    pub name: String,
    pub source: rounds::Source,
    #[serde(default = "default_minutes")]
    pub minutes: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<rounds::Schedule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekday: Option<rounds::Weekday>,
    #[serde(default, rename = "runIn", alias = "run_in")]
    pub run_in: rounds::RunPlace,
}

/// Says what's wrong with the JSON and shows where, as nothing counts its lines for the user.
fn explain(json: &str, error: &serde_json::Error) -> String {
    let line = json.lines().nth(error.line().saturating_sub(1)).unwrap_or_default();
    let before = line.char_indices().take_while(|(at, _)| at + 1 < error.column()).count();
    let near: String = line.chars().skip(before.saturating_sub(30)).take(60).collect();
    match near.trim() {
        "" => format!("Invalid bot bundle JSON: {error}"),
        near => format!("Invalid bot bundle JSON: {error}. Look near: {near}"),
    }
}

impl BotBundle {
    pub fn parse(json: &str) -> std::result::Result<Self, String> {
        let bundle: Self = serde_json::from_str(json).map_err(|error| explain(json, &error))?;
        if bundle.version != BUNDLE_VERSION {
            return Err(format!("Unsupported bot bundle version {}. Expected {BUNDLE_VERSION}.", bundle.version));
        }
        if bundle.name.trim().is_empty() {
            return Err("Bot bundle name cannot be empty.".into());
        }
        for rule in &bundle.rules {
            if rule.text.trim().is_empty() {
                return Err("Bot bundle rule text cannot be empty.".into());
            }
        }
        let mut seen_skills = HashSet::new();
        for skill in &bundle.skills {
            if !valid_skill_name(&skill.name) {
                return Err(format!("Invalid skill name '{}'. Use lowercase letters, digits, '-' or '_'.", skill.name));
            }
            if !seen_skills.insert(skill.name.as_str()) {
                return Err(format!("Duplicate skill '{}' in bot bundle.", skill.name));
            }
            if skill.body.trim().is_empty() || skill.body.len() > MAX_SKILL_BYTES {
                return Err(format!("Skill '{}' must have non-empty instructions of at most 64 KB.", skill.name));
            }
        }
        for round in &bundle.rounds {
            if Round::new_with_schedule(&round.name, round.source.clone(), round.minutes, round.schedule, 0).is_none() {
                return Err(format!("Invalid round '{}' in bot bundle.", round.name));
            }
        }
        Ok(bundle)
    }

    pub fn to_json(&self) -> std::result::Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|error| format!("Couldn't serialize bot bundle: {error}"))
    }

    pub fn from_profile(bot: &Profile, owned_skills: Vec<BundleSkill>) -> Self {
        let rules = bot
            .rules
            .iter()
            .filter(|rule| !rule.is_allowance())
            .map(|rule| BundleRule { text: rule.text.clone(), is_on: rule.is_on, kind: rule.kind })
            .collect();
        let rounds = bot
            .rounds
            .iter()
            .map(|round| BundleRound {
                name: round.name.clone(),
                source: round.source.clone(),
                minutes: round.minutes,
                schedule: round.schedule,
                weekday: round.weekday,
                run_in: round.run_in,
            })
            .collect();
        Self {
            version: BUNDLE_VERSION,
            name: bot.name.clone(),
            tag: bot.tag.clone(),
            job: bot.job.clone(),
            voice: bot.voice.clone(),
            model: bot.model.clone(),
            reasoning: bot.reasoning.clone(),
            appearance: Some(bot.appearance()),
            rules,
            skills: owned_skills,
            rounds,
        }
    }

    pub fn into_rules(&self, now: i64) -> Vec<Rule> {
        self.rules
            .iter()
            .map(|rule| Rule {
                id: Uuid::new_v4().to_string(),
                text: rule.text.trim().into(),
                is_on: rule.is_on,
                added_by: Author::User,
                added_at: now,
                allows: None,
                kind: rule.kind,
            })
            .collect()
    }

    pub fn into_rounds(&self, now: i64) -> Vec<Round> {
        self.rounds
            .iter()
            .filter_map(|it| {
                let mut round = Round::new_with_schedule(&it.name, it.source.clone(), it.minutes, it.schedule, now)?;
                if it.schedule.is_none()
                    && let Some(day) = it.weekday
                {
                    round.schedule_weekly(day, now);
                }
                round.run_in = it.run_in;
                round.paused = true;
                Some(round)
            })
            .collect()
    }
}
