use super::*;

fn workflow(_: &str, message: &str) -> Reply {
    done(if message.starts_with("Save this") {
        "(save skill morning-report)\nCollect the overnight results.\nList the failures."
    } else {
        "Okay."
    })
}

async fn team(world: &World) {
    world.act(Act::TeamUp { bots: vec!["w".into()], with: "first".into() });
    world.wait("the team", |v| v.roster.team_of("w").is_some()).await;
}

async fn choose(world: &World, id: &str) {
    world.act(switch(id));
    world.wait("the selected bot", |v| v.can_submit() && v.roster.current().id == id).await;
}

#[tokio::test]
async fn saving_a_skill_requires_approval_for_the_current_scope() {
    let world = World::start(workflow).await;
    let card = world.say("Save this workflow").await.proposed.unwrap();
    assert!(card.question.contains("Private skills"));
    assert_eq!(card.skill.unwrap(), "Collect the overnight results.\nList the failures.");
    assert!(world.bot().round_skills().await.is_empty());
    world.say("No").await;
    assert!(world.bot().round_skills().await.is_empty());

    world.say("Save this workflow").await;
    team(&world).await;
    world.act(Act::AnswerProposal { yes: true });
    world.wait("changed team", |v| v.problem.as_ref().is_some_and(|s| s.contains("team changed"))).await;
    assert!(world.bot().round_skills().await.is_empty());
}

#[tokio::test]
async fn private_skills_share_a_library_but_access_is_per_bot_and_survives_restart() {
    let mut world = World::start(workflow).await;
    world.say("Save this workflow").await;
    world.say("Yes").await;
    world.say("/morning-report").await;
    assert!(world.last_sent().contains("List the failures."));
    team(&world).await;
    choose(&world, "w").await;
    let list = json!(world.bot().skill_connections("w".into()).await.unwrap());
    assert_eq!(list["private"][0]["name"], "morning-report");
    assert!(world.bot().round_skills().await.is_empty());
    world.bot().set_skill("w".into(), "morning-report".into(), true).await.unwrap();
    world.open();
    world.wait("the next start", View::can_submit).await;
    assert_eq!(json!(world.bot().round_skills().await)[0]["name"], "morning-report");
    world.bot().set_skill("w".into(), "morning-report".into(), false).await.unwrap();
    assert!(world.bot().round_skills().await.is_empty());
    choose(&world, "first").await;
    assert_eq!(json!(world.bot().round_skills().await)[0]["name"], "morning-report");
}

#[cfg(feature = "direct")]
#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_can_run_a_team_skill_in_chat_or_a_round() {
    let mut world = World::start(workflow).await;
    direct::install(&world);
    team(&world).await;
    let card = world.say("Save this workflow as your skill").await.proposed.unwrap();
    assert!(card.question.contains("this bot only"));
    world.act(Act::AnswerProposal { yes: true });
    world.wait("saved", |v| last(v).contains("Saved /morning-report")).await;
    world.open();
    world.wait("the next start", View::can_submit).await;
    direct::run_with(&world, crate::view::Runner::Claude).await;
    assert_eq!(json!(world.bot().round_skills().await)[0]["name"], "morning-report");
    world.say("/morning-report now").await;
    assert!(world.read("claude.said").contains("List the failures."));
    let task = direct::add_task(&world, "Run the morning report skill").await;
    choose(&world, "w").await;
    assert!(world.bot().round_skills().await.is_empty());
    assert!(!json!(world.bot().skill_connections("w".into()).await.unwrap()).to_string().contains("morning-report"));
    assert!(world.bot().set_skill("w".into(), "morning-report".into(), true).await.is_err());
    world.submit("/morning-report teammate");
    world.wait("blocked", |v| v.problem.as_ref().is_some_and(|s| s.contains("isn’t available"))).await;
    assert!(!world.read("claude.said").contains("/morning-report teammate"));

    world.act(Act::RunRound { id: "first".into(), round: task.id });
    world.wait("owner’s run", |v| v.roster.get("first").unwrap().rounds[0].result == "Claude here.").await;
    assert!(
        world
            .read("claude.said")
            .lines()
            .any(|line| line.contains("Run the morning report skill") && line.contains("List the failures."))
    );

    world.act(Act::SaveRound {
        id: "w".into(),
        round: None,
        name: "Waffle's round".into(),
        source: guccibot_core::rounds::Source::Task("/morning-report forbidden".into()),
        threads: Default::default(),
        vault: None,
        consent: Some("Claude Code".into()),
        minutes: 60,
    });
    let view = world.wait("teammate’s task", |v| !v.roster.current().rounds.is_empty()).await;
    world.act(Act::RunRound { id: "w".into(), round: view.roster.current().rounds[0].id.clone() });
    world.wait("denied", |v| v.roster.current().rounds[0].result.contains("isn’t available")).await;
    assert!(!world.read("claude.said").contains("/morning-report forbidden"));
}

#[cfg(feature = "direct")]
#[tokio::test(flavor = "multi_thread")]
async fn revoking_a_private_installed_skill_blocks_an_existing_round() {
    let world = direct::world().await;
    direct::run_with(&world, crate::view::Runner::Claude).await;
    write(world.folder.path().join("home/.agents/skills/audit/SKILL.md"), "Check the latest report.");
    team(&world).await;
    assert!(world.bot().round_skills().await.is_empty());
    world.bot().set_skill("first".into(), "audit".into(), true).await.unwrap();
    assert_eq!(json!(world.bot().round_skills().await)[0]["name"], "audit");
    let task = direct::add_task(&world, "/audit").await;
    world.bot().set_skill("first".into(), "audit".into(), false).await.unwrap();
    world.act(Act::RunRound { id: "first".into(), round: task.id });
    world.wait("revoked", |v| v.roster.current().rounds[0].result.contains("Enable /audit")).await;
    assert!(!world.read("claude.said").contains("Check the latest report."));
}
