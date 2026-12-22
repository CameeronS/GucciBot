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
async fn a_skill_is_saved_once_the_user_agrees_and_only_for_the_bot_that_did_it() {
    let mut world = World::start(workflow).await;
    let card = world.say("Save this workflow").await.proposed.unwrap();
    assert_eq!(card.question, "Save /morning-report for GucciBot only?");
    assert_eq!(card.skill.unwrap(), "Collect the overnight results.\nList the failures.");
    assert!(world.bot().round_skills().await.is_empty());
    world.say("No").await;
    assert!(world.bot().round_skills().await.is_empty());

    world.say("Save this workflow").await;
    let saved = "Saved /morning-report for GucciBot only. Type /morning-report here to run it again, or add it to a Round to run \
        it on a schedule.";
    assert_eq!(last(&world.say("Yes").await), saved);
    world.open();
    world.wait("the next start", View::can_submit).await;
    let list = json!(world.bot().skill_connections("first".into()).await.unwrap());
    assert_eq!((&list["owned"][0]["name"], &list["private"]), (&json!("morning-report"), &json!([])));
    world.say("/morning-report").await;
    assert!(world.last_sent().contains("List the failures."));

    choose(&world, "w").await;
    assert!(world.bot().round_skills().await.is_empty());
    assert!(!json!(world.bot().skill_connections("w".into()).await.unwrap()).to_string().contains("morning-report"));
    assert!(world.bot().set_skill("w".into(), "morning-report".into(), true).await.is_err());
    world.submit("/morning-report too");
    world.wait("the problem", |v| v.problem.as_ref().is_some_and(|s| s.contains("isn’t available"))).await;
}

#[tokio::test]
async fn skills_named_inside_a_message_come_along_without_being_run() {
    let world = World::start(|_, message| {
        done(match message {
            _ if message.starts_with("Save a report") => "(save skill morning-report)\nList the failures.",
            _ if message.starts_with("Save an audit") => "(save skill audit)\nCheck the report.",
            _ => "Okay.",
        })
    })
    .await;
    for ask in ["Save a report", "Yes", "Save an audit", "Yes"] {
        world.say(ask).await;
    }
    let words = "Create a bot called shipper whose task is to run /morning-report, then /audit";
    assert!(world.say(words).await.lines.iter().any(|line| line.text == words));
    let sent = world.last_sent();
    assert!(sent.trim_start().starts_with(&format!("{words}\n\n[Typed message]")), "{sent}");
    assert!(sent.contains("List the failures.") && sent.contains("Check the report."), "{sent}");
    assert!(!sent.contains("Follow it now"), "{sent}");
}

#[tokio::test]
async fn a_bot_replaces_its_own_skill_but_no_other() {
    let world = World::start(|_, message| {
        done(match message {
            _ if message.starts_with("Save this again") => "(save skill morning-report)\nList only the failures.",
            _ if message.starts_with("Save this") => "(save skill morning-report)\nList everything.",
            _ if message.starts_with("Save an audit") => "(save skill audit)\nCheck nothing.",
            _ => "Okay.",
        })
    })
    .await;
    world.say("Save this workflow").await;
    world.say("Yes").await;
    let card = world.say("Save this again").await.proposed.unwrap();
    assert_eq!(card.question, "Replace /morning-report for GucciBot?");
    world.say("/morning-report").await;
    assert!(!world.last_sent().contains("List only the failures."), "not before the user agrees");
    world.say("Save this again").await;
    world.say("Yes").await;
    world.say("/morning-report").await;
    let sent = world.last_sent();
    assert!(sent.contains("List only the failures.") && !sent.contains("List everything."), "{sent}");

    world.bot().set_skill("first".into(), "morning-report".into(), false).await.unwrap();
    world.say("Save this again").await;
    assert!(last(&world.say("Yes").await).contains("still off"));
    assert!(world.bot().round_skills().await.is_empty());

    write(world.folder.path().join("home/.claude/skills/audit/SKILL.md"), "Check the report.");
    assert!(world.say("Save an audit").await.proposed.is_none(), "the user installed that one");
    choose(&world, "w").await;
    assert!(world.say("Save this workflow").await.proposed.is_none(), "that's the other bot's");
}

#[tokio::test]
async fn the_user_has_ten_minutes_to_read_a_skill() {
    let mut world = World::new(workflow).await;
    world.second = Duration::from_millis(10);
    world.open();
    world.wait("the start", View::can_submit).await;
    let start = Instant::now();
    world.say("Save this workflow").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(world.view().proposed.is_some());
    world.wait("the end of the wait", |v| v.proposed.is_none()).await;
    assert!(start.elapsed() > Duration::from_secs(5));
    assert!(world.bot().round_skills().await.is_empty());
}

#[tokio::test]
async fn skills_from_before_bots_had_their_own_stay_private_ones_to_enable() {
    let mut world = World::new(workflow).await;
    let file = world.folder.path().join("support/settings.json");
    let mut settings: serde_json::Value = serde_json::from_str(&world.read("support/settings.json")).unwrap();
    settings["skills"] = json!({
        "saved": {"morning-report": {"owner": null, "body": "Collect the overnight results.\nList the failures."}},
        "access": {"first": {"morning-report": true}},
    });
    write(file, settings.to_string());
    world.open();
    world.wait("the start", View::can_submit).await;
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
async fn only_the_owner_can_run_a_skill_on_a_team_in_chat_a_round_or_by_itself() {
    let mut world = World::start(workflow).await;
    direct::install(&world);
    team(&world).await;
    let card = world.say("Save this workflow as your skill").await.proposed.unwrap();
    assert_eq!(card.question, "Save /morning-report for GucciBot only?");
    world.act(Act::AnswerProposal { yes: true });
    world.wait("saved", |v| last(v).contains("Saved /morning-report")).await;
    world.open();
    world.wait("the next start", View::can_submit).await;
    direct::run_with(&world, crate::view::Runner::Claude).await;
    assert_eq!(json!(world.bot().round_skills().await)[0]["name"], "morning-report");
    world.say("/morning-report now").await;
    assert!(world.read("claude.said").contains("List the failures."));
    assert!(direct::looked_up(&world, json!({})).await.contains("morning-report: Collect the overnight results."));
    assert!(direct::looked_up(&world, json!({"name": "morning-report"})).await.contains("List the failures."));
    let task = direct::add_task(&world, "Run the morning report skill").await;
    choose(&world, "w").await;
    assert!(world.bot().round_skills().await.is_empty());
    assert!(!json!(world.bot().skill_connections("w".into()).await.unwrap()).to_string().contains("morning-report"));
    assert!(world.bot().set_skill("w".into(), "morning-report".into(), true).await.is_err());
    world.submit("/morning-report teammate");
    world.wait("blocked", |v| v.problem.as_ref().is_some_and(|s| s.contains("isn’t available"))).await;
    assert!(!world.read("claude.said").contains("/morning-report teammate"));
    assert!(direct::looked_up(&world, json!({})).await.contains("You have no skills yet."));
    let refused = direct::looked_up(&world, json!({"name": "morning-report"})).await;
    assert!(refused.contains("isn’t available to this bot") && !refused.contains("List the failures."), "{refused}");

    world.act(Act::RunRound { id: "first".into(), round: task.id });
    world.wait("owner’s run", |v| v.roster.get("first").unwrap().rounds[0].result == "Claude here.").await;
    assert!(
        world
            .read("claude.said")
            .lines()
            .any(|line| line.contains("Run the morning report skill") && line.contains("List the failures."))
    );

    world.act(Act::SaveRound {
        schedule: None,
        run_in: Default::default(),
        access: Default::default(),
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
async fn turning_off_a_bots_own_skill_blocks_an_existing_round_until_reenabled() {
    let mut world = World::start(workflow).await;
    direct::install(&world);
    world.say("Save this workflow").await;
    world.say("Yes").await;
    direct::run_with(&world, crate::view::Runner::Claude).await;
    let task = direct::add_task(&world, "/morning-report").await;
    world.bot().set_skill("first".into(), "morning-report".into(), false).await.unwrap();
    world.open();
    world.wait("the next start", View::can_submit).await;
    let list = json!(world.bot().skill_connections("first".into()).await.unwrap());
    assert_eq!(list["owned"][0]["name"], "morning-report");
    assert!(world.bot().round_skills().await.is_empty());
    world.act(Act::RunRound { id: "first".into(), round: task.id.clone() });
    world.wait("blocked", |v| v.roster.current().rounds[0].result.contains("Enable /morning-report")).await;
    world.bot().set_skill("first".into(), "morning-report".into(), true).await.unwrap();
    world.act(Act::RunRound { id: "first".into(), round: task.id });
    world.wait("enabled", |v| v.roster.current().rounds[0].result == "Claude here.").await;
    assert!(world.read("claude.said").contains("List the failures."));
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

#[cfg(feature = "direct")]
#[tokio::test(flavor = "multi_thread")]
async fn importing_a_project_skill_runs_only_the_copy_the_user_reviewed() {
    let world = direct::world().await;
    direct::run_with(&world, crate::view::Runner::Claude).await;
    let project = world.folder.path().join("Sample project");
    let file = project.join(".agents/skills/release-rehearsal/SKILL.md");
    write(file.clone(), "Summarize the draft notes.");
    let bot = world.bot();
    let import = || bot.import_skill("first".into(), file.clone());
    import().await.unwrap();
    let view = world.wait("review", |v| v.proposed.is_some()).await;
    let preview = view.proposed.unwrap().skill.unwrap();
    assert!(preview.contains("Summarize the draft notes.") && preview.contains(&project.display().to_string()));
    assert!(world.bot().round_skills().await.is_empty());
    world.act(Act::AnswerProposal { yes: false });
    world.wait("declined", |v| v.proposed.is_none()).await;
    assert!(world.bot().round_skills().await.is_empty());

    import().await.unwrap();
    write(file, "These changes were never approved.");
    world.act(Act::AnswerProposal { yes: true });
    world.wait("saved", |v| last(v).contains("Saved /release-rehearsal")).await;
    world.say("Run the release skill").await;
    let said = world.read("claude.said");
    assert!(said.contains("Summarize the draft notes.") && !said.contains("never approved"));
    assert_eq!(json!(world.bot().round_skills().await)[0]["name"], "release-rehearsal");
    choose(&world, "w").await;
    assert!(world.bot().round_skills().await.is_empty());
}

#[cfg(feature = "direct")]
#[test]
fn antigravity_sees_gemini_plugins_and_shared_skills_but_not_other_agents() {
    use crate::bot::skills::{Library, Shelf};
    let home = tempfile::tempdir().unwrap();
    let install = |root: &str, name: &str| write(home.path().join(root).join("skills").join(name).join("SKILL.md"), root);
    install(".gemini", "my-report");
    install(".gemini/config/plugins/local", "my-audit");
    install(".agents", "my-shared");
    install(".agents", "my-report");
    install(".claude", "my-claude");
    install(".codex", "my-codex");
    let shelf = Shelf::new(
        "first".into(),
        false,
        Some(crate::view::Runner::Antigravity.name()),
        Library::default(),
        home.path().into(),
        home.path().join("workspace"),
    );
    for (name, root) in [("my-report", ".gemini"), ("my-audit", ".gemini/config/plugins/local"), ("my-shared", ".agents")] {
        assert!(shelf.find(name, false).unwrap().unwrap().text.ends_with(root));
    }
    for name in ["my-claude", "my-codex"] {
        assert!(shelf.find(name, false).unwrap().is_none());
    }
}

#[cfg(feature = "direct")]
#[tokio::test(flavor = "multi_thread")]
async fn a_nested_skill_appears_runs_and_disappears_without_restarting() {
    let world = direct::world().await;
    direct::run_with(&world, crate::view::Runner::Codex).await;
    let bot = world.bot();
    assert!(bot.round_skills().await.is_empty());

    let root = world.folder.path().join("home/.codex/skills");
    let file = root.join("pstack/skills/hello-world/SKILL.md");
    write(file.clone(), "---\ndescription: Say hello.\n---\nReply with a friendly greeting.");
    std::os::unix::fs::symlink(&root, root.join("pstack/skills/loop")).unwrap();
    let outside = world.folder.path().join("unrelated");
    write(outside.join("hidden/SKILL.md"), "Outside the skill tree.");
    std::os::unix::fs::symlink(outside, root.join("elsewhere")).unwrap();
    assert_eq!(json!(bot.round_skills().await), json!([{"name":"hello-world","description":"Say hello."}]));
    world.say("/hello-world Alex").await;
    let sent = world.read("codex.said");
    assert!(
        sent.lines().any(|line| line.contains("/hello-world Alex") && line.contains("Reply with a friendly greeting.")),
        "{sent}"
    );

    bot.set_skill("first".into(), "hello-world".into(), false).await.unwrap();
    assert!(bot.round_skills().await.is_empty());
    bot.set_skill("first".into(), "hello-world".into(), true).await.unwrap();
    fs::remove_file(file).unwrap();
    assert!(bot.round_skills().await.is_empty());
    assert!(bot.set_skill("first".into(), "hello-world".into(), true).await.is_err());
    std::os::unix::fs::symlink(root.join("elsewhere/hidden"), root.join("linked")).unwrap();
    assert_eq!(json!(bot.round_skills().await)[0]["name"], "linked");
}

#[cfg(feature = "direct")]
#[tokio::test(flavor = "multi_thread")]
async fn the_bots_workspace_wins_for_listing_chat_and_use_skill() {
    let world = direct::world().await;
    direct::run_with(&world, crate::view::Runner::Claude).await;
    let base = world.folder.path();
    write(base.join("home/.claude/skills/greet/SKILL.md"), "Home greeting.");
    write(base.join("support/brain/.agents/skills/greet/SKILL.md"), "Shared greeting.");
    write(base.join("support/brain/.codex/skills/other/SKILL.md"), "Codex only.");
    let root = base.join("support/brain/.claude/skills");
    write(root.join("z/skills/greet/SKILL.md"), "Second greeting.");
    write(root.join("a/skills/greet/SKILL.md"), "First greeting.");
    write(root.join("greet/SKILL.md"), "Local greeting.");
    write(base.join("support/bots/w/.agents/skills/waffle/SKILL.md"), "Waffle only.");

    let listed = |description: &str| json!([{"name":"greet","description":description}]);
    assert_eq!(json!(world.bot().round_skills().await), listed("Local greeting."));
    fs::remove_file(root.join("greet/SKILL.md")).unwrap();
    assert_eq!(json!(world.bot().round_skills().await), listed("First greeting."));
    world.say("/greet").await;
    let said = world.read("claude.said");
    assert!(said.contains("First greeting.") && !said.contains("Second greeting."), "{said}");
    assert!(direct::looked_up(&world, json!({"name":"greet"})).await.contains("First greeting."));

    choose(&world, "w").await;
    assert_eq!(
        json!(world.bot().round_skills().await),
        json!([
            {"name":"greet","description":"Home greeting."},
            {"name":"waffle","description":"Waffle only."}
        ])
    );
}

#[test]
fn explicit_skill_commands_use_the_exact_permission_key() {
    use crate::bot::skills::command;
    for task in
        ["/audit", "Run /audit on the project", "USE  /Audit, then report", "$audit now", "Run $pstack:audit.", "/pstack:audit"]
    {
        assert_eq!(command(task), Some(("audit".into(), false)), "{task}");
    }
    assert_eq!(command("Run the morning report skill"), Some(("morning-report".into(), true)));
    for task in ["Run tests", "Use /tmp/report", "Read $audit", "Run / audit", "$", "/../audit"] {
        assert_eq!(command(task), None, "{task}");
    }
}

#[test]
fn project_skills_require_an_exact_name_and_bounded_instructions() {
    use crate::bot::skills::project_skill;
    let project = tempfile::tempdir().unwrap();
    let folder = project.path();
    let file = folder.join(".agents/skills/daily-audit/SKILL.md");
    write(file.clone(), "Review the report.");
    assert!(project_skill(folder, "audit").unwrap().is_none());
    assert!(project_skill(folder, "../skills/daily-audit").unwrap().is_none());
    let text = project_skill(folder, "daily-audit").unwrap().unwrap();
    assert!(text.contains(file.to_str().unwrap()) && text.ends_with("Review the report."));
    write(file.clone(), " ".repeat(10));
    assert!(project_skill(folder, "daily-audit").is_err());
    write(file, "x".repeat(65537));
    assert!(project_skill(folder, "daily-audit").is_err());
    write(folder.join(".codex/skills/pstack/skills/review/SKILL.md"), "Check changes.");
    assert!(project_skill(folder, "review").unwrap().unwrap().ends_with("Check changes."));
}

#[cfg(unix)]
#[test]
fn project_skills_cannot_follow_links_out_of_the_project() {
    use crate::bot::skills::project_skill;
    use std::os::unix::fs::symlink;
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().join("skills/audit/SKILL.md");
    write(file.clone(), "External instructions.");
    let root = project.path().join(".agents/skills");
    fs::create_dir_all(root.join("audit")).unwrap();
    symlink(&file, root.join("audit/SKILL.md")).unwrap();
    assert!(project_skill(project.path(), "audit").is_err());
    symlink(file.parent().unwrap(), root.join("linked")).unwrap();
    assert!(project_skill(project.path(), "linked").is_err());
    symlink(outside.path(), project.path().join(".codex")).unwrap();
    fs::remove_file(root.join("audit/SKILL.md")).unwrap();
    assert!(project_skill(project.path(), "audit").is_err());
}
