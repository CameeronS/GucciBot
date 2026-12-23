use guccibot_core::{
    bundle::{BUNDLE_VERSION, BotBundle, BundleRound, BundleRule, BundleSkill},
    permissions::Allowance,
    roster::{Appearance, Tag},
    rounds::{RunPlace, Schedule, Source, Weekday},
    rules::{Author, Kind, Rule},
};

use super::*;

fn sample_bundle(name: &str, skill_name: &str) -> BotBundle {
    BotBundle {
        version: BUNDLE_VERSION,
        name: name.into(),
        tag: Tag::from("Bot designer".to_owned()),
        job: "Design specialized bots.\n\nKeep instructions crisp and grounded.".into(),
        voice: "Harper".into(),
        model: Some("claude-opus-5-5".into()),
        reasoning: Some("high".into()),
        appearance: Some(Appearance { shape: 2, color: 6 }),
        rules: vec![
            BundleRule { text: "Keep rounds paused on import".into(), is_on: true, kind: Some(Kind::Remember) },
            BundleRule { text: "Ask before deleting".into(), is_on: false, kind: Some(Kind::AskFirst) },
        ],
        skills: vec![BundleSkill { name: skill_name.into(), body: "Outline the bot bundle fields.".into() }],
        rounds: vec![
            BundleRound {
                name: "Daily review".into(),
                source: Source::Task("Check bot designs".into()),
                minutes: 1440,
                schedule: Some(Schedule::Daily { hour: 8, minute: 15 }),
                weekday: None,
                run_in: RunPlace::Thread,
            },
            BundleRound {
                name: "Weekly sweep".into(),
                source: Source::Usage,
                minutes: 10080,
                schedule: None,
                weekday: Some(Weekday::Monday),
                run_in: RunPlace::Chat,
            },
        ],
    }
}

#[tokio::test]
async fn importing_a_bundle_creates_the_bot_with_owned_skills_and_paused_rounds_and_switches() {
    let world = World::start(|_, _| done("Okay.")).await;
    let json = sample_bundle("Bot Builder", "draft-bundle").to_json().unwrap();
    world.bot().import_bundle(json).await.unwrap();

    let view = world.wait("Bot Builder selected", |v| v.roster.current().name == "Bot Builder" && v.can_submit()).await;
    let bot = view.roster.current();
    assert_eq!(bot.tag.as_str(), "Bot designer");
    assert_eq!(bot.job, "Design specialized bots.\n\nKeep instructions crisp and grounded.");
    assert_eq!(bot.model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(bot.reasoning.as_deref(), Some("high"));
    assert_eq!(bot.appearance(), Appearance { shape: 2, color: 6 });
    assert_eq!(bot.rules.len(), 2);
    assert!(bot.rules.iter().all(|rule| rule.added_by == Author::User && rule.allows.is_none()));
    assert_eq!(bot.rounds.len(), 2);
    assert!(bot.rounds.iter().all(|round| round.paused));
    assert_eq!(bot.rounds[0].schedule, Some(Schedule::Daily { hour: 8, minute: 15 }));
    assert_eq!(bot.rounds[0].run_in, RunPlace::Thread);
    assert_eq!(bot.rounds[1].weekday, Some(Weekday::Monday));

    let skills = json!(world.bot().skill_connections(bot.id.clone()).await.unwrap());
    assert_eq!(skills["owned"][0]["name"], "draft-bundle");
}

#[tokio::test]
async fn a_bundle_that_fails_tells_only_who_imported_it() {
    let world = World::start(|_, _| done("Okay.")).await;
    let import = |json: String| world.bot().import_bundle(json);
    let bundle = |name, skill| sample_bundle(name, skill).to_json().unwrap();
    import(bundle("Bot Builder", "shared-skill")).await.unwrap();
    let view = world.wait("imported", |v| v.roster.current().name == "Bot Builder" && v.can_submit()).await;
    let before = names(&view);

    for (json, reason) in [
        ("{broken".into(), "Invalid bot bundle JSON"),
        (bundle("Waffle", "fresh-skill"), "Waffle"),
        (bundle("Scout Two", "shared-skill"), "shared-skill"),
    ] {
        let error = import(json).await.unwrap_err();
        assert!(error.contains(reason), "{error}");
        let view = world.view();
        assert_eq!(names(&view), before);
        assert_eq!(view.problem, None);
    }
}

#[tokio::test]
async fn export_bundle_excludes_allowances_and_includes_only_owned_skills() {
    let world = World::start(|_, _| done("Okay.")).await;
    let json = sample_bundle("Bot Builder", "builder-skill").to_json().unwrap();
    world.bot().import_bundle(json).await.unwrap();
    let view = world.wait("imported", |v| v.roster.current().name == "Bot Builder" && v.can_submit()).await;
    let id = view.roster.current().id.clone();

    let (send, recv) = tokio::sync::oneshot::channel();
    let target = id.clone();
    world.bot().run(move |bots| {
        bots.edit(&target, |bot| {
            bot.rules.push(Rule {
                id: "allow-1".into(),
                text: "Run git status without asking".into(),
                is_on: true,
                added_by: Author::User,
                added_at: 42,
                allows: Some(Allowance { tool: "Bash".into(), command: None }),
                kind: None,
            });
        });
        bots.install_owned_skills("w", &[BundleSkill { name: "waffle-only".into(), body: "Make waffles.".into() }]).unwrap();
        _ = send.send(bots.export_bundle(&target));
    });
    let exported_json = recv.await.unwrap().unwrap();
    let exported = BotBundle::parse(&exported_json).unwrap();
    assert_eq!(exported.rules.len(), 2);
    assert!(!exported_json.contains("Run git status without asking"));
    assert_eq!(
        exported.skills,
        vec![BundleSkill { name: "builder-skill".into(), body: "Outline the bot bundle fields.".into() }]
    );
}

#[cfg(feature = "direct")]
#[tokio::test]
async fn fleet_bridge_lists_reads_without_allowances_and_creates_quietly() {
    use guccibot_core::direct::Fleet;

    let world = World::start(|_, _| done("Okay.")).await;
    let initial_id = world.view().roster.current().id.clone();

    world.bot().run({
        let initial_id = initial_id.clone();
        move |bots| {
            bots.edit(&initial_id, |bot| {
                bot.job = "x".repeat(150);
                bot.last_activity_at = Some(123456);
                bot.rules.push(Rule {
                    id: "rule-1".into(),
                    text: "Stay concise".into(),
                    is_on: true,
                    added_by: Author::User,
                    added_at: 1,
                    allows: None,
                    kind: None,
                });
                bot.rules.push(Rule {
                    id: "allow-1".into(),
                    text: "Run git status without asking".into(),
                    is_on: true,
                    added_by: Author::User,
                    added_at: 2,
                    allows: Some(Allowance { tool: "Bash".into(), command: None }),
                    kind: None,
                });
            });
            bots.install_owned_skills(&initial_id, &[BundleSkill { name: "alpha".into(), body: "Alpha skill.".into() }]).unwrap();
        }
    });

    let bridge = crate::bot::fleet::FleetBridge::new(world.bot().0.home.jobs.downgrade());

    let models = bridge.list_models().await.unwrap();
    let expected_models = world.view().models;
    assert_eq!(models.len(), expected_models.len());
    if let (Some(got), Some(expected)) = (models.first(), expected_models.first()) {
        assert_eq!(
            (got.id.as_str(), got.name.as_str(), got.provider.as_str()),
            (expected.id.as_str(), expected.name.as_str(), expected.provider.as_str())
        );
    }

    let bots = bridge.list_bots().await.unwrap();
    let current = bots.iter().find(|bot| bot.id == initial_id).unwrap();
    assert_eq!(current.job_preview.chars().count(), 120);
    assert_eq!(current.rule_count, 1);
    assert_eq!(current.skill_count, 1);
    assert_eq!(current.last_activity_at, Some(123456));

    let detail = bridge.read_bot(current.name.clone()).await.unwrap();
    assert_eq!(detail.id, initial_id);
    assert_eq!(detail.rules.len(), 1);
    assert_eq!(detail.rules[0].text, "Stay concise");
    assert_eq!(detail.owned_skills, vec!["alpha"]);
    assert_eq!(detail.last_activity_at, Some(123456));

    let created = bridge.create_bot(sample_bundle("Bot Builder", "draft-bundle")).await.unwrap();
    assert_eq!(created.name, "Bot Builder");
    assert_eq!(created.tag, "Bot designer");
    assert_eq!(created.rules.len(), 2);
    assert_eq!(created.owned_skills, vec!["draft-bundle"]);
    assert_eq!(created.rounds.len(), 2);
    assert!(created.rounds.iter().all(|round| round.paused));
    assert_eq!(world.view().roster.current().id, initial_id, "create_bot must not switch away from the calling bot");
}

#[cfg(feature = "direct")]
#[tokio::test]
async fn fleet_bridge_reads_chat_and_stops_bot() {
    use guccibot_core::direct::Fleet;

    let world = World::start(|_, _| done("Okay.")).await;
    let current_name = world.view().roster.current().name.clone();
    world.say("Hello from chat").await;
    world.say(&"z".repeat(1200)).await;

    let bridge = crate::bot::fleet::FleetBridge::new(world.bot().0.home.jobs.downgrade());

    let chat = bridge.read_bot_chat(current_name.clone(), 2).await.unwrap();
    assert_eq!(chat.name, current_name);
    assert_eq!(chat.lines.len(), 2);
    assert_eq!(chat.lines[0].role, "user");
    assert_eq!(chat.lines[0].text.chars().count(), 1000);
    assert!(chat.lines[0].text.ends_with('…'));
    assert_eq!(chat.lines[1].role, "bot");
    assert_eq!(chat.lines[1].text, "Okay.");

    let full_chat = bridge.read_bot_chat(current_name.clone(), 10).await.unwrap();
    assert!(full_chat.lines.len() >= 4);
    assert!(full_chat.lines.iter().any(|line| line.role == "user" && line.text == "Hello from chat"));

    let created = bridge.create_bot(sample_bundle("Bot Builder", "draft-bundle")).await.unwrap();
    let empty_chat = bridge.read_bot_chat(created.id.clone(), 10).await.unwrap();
    assert_eq!(empty_chat.name, "Bot Builder");
    assert!(empty_chat.lines.is_empty());

    let stopped_inactive = bridge.stop_bot("Bot Builder".into()).await.unwrap();
    assert_eq!(stopped_inactive.id, created.id);
    assert!(!stopped_inactive.stopped);
    assert_eq!(stopped_inactive.detail, "That bot has no active conversation.");

    let stopped_current = bridge.stop_bot(current_name.clone()).await.unwrap();
    assert_eq!(stopped_current.name, current_name);
    assert!(stopped_current.stopped);
    assert_eq!(stopped_current.detail, "Stopped active turn.");
}
