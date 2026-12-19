//! Groups and teams in the sidebar, and what bots on a team say to each other.

use super::*;

/// Every group's name and whether it's a team, with the names of its bots.
fn groups(view: &View) -> Vec<(&str, bool, Vec<&str>)> {
    let is_in = |bot: &str, group: &str| view.roster.group_of(bot).is_some_and(|it| it.id == group);
    let bots = |group: &str| view.roster.bots().iter().filter(|bot| is_in(&bot.id, group)).map(|bot| bot.name.as_str()).collect();
    view.roster.groups().iter().map(|group| (group.name.as_str(), group.is_team, bots(&group.id))).collect()
}

fn team_up(bot: &str, with: &str) -> Act {
    Act::TeamUp { bot: bot.into(), with: with.into() }
}

#[tokio::test]
async fn groups_and_teams_survive_a_restart_until_they_are_removed() {
    let mut world = World::start(|_, _| done("Okay.")).await;
    world.act(team_up("z", "w"));
    world.act(Act::MakeGroup { bot: Some("p".into()) });
    let view = world.wait("both", |view| view.roster.groups().len() == 2).await;
    let [team, group] = [0, 1].map(|at| view.roster.groups()[at].id.clone());
    world.act(Act::RenameGroup { id: team.clone(), name: " Breakfast (club) ".into() });
    world.act(Act::RenameGroup { id: group.clone(), name: " () ".into() });
    world.act(Act::SetTeam { id: group.clone(), on: true });
    world.act(Act::MoveTo { bot: "first".into(), group: Some(group.clone()) });
    let expected = [("Breakfast club", true, vec!["Waffle", "Zebra"]), ("New Group", true, vec!["T3Bot", "Pumpkin"])];
    world.wait("all of it", |view| groups(view) == expected).await;

    world.open();
    assert_eq!(groups(&world.bot().view()), expected);
    world.wait("the start", View::can_submit).await;
    world.act(Act::RemoveGroup { id: group });
    world.act(Act::MoveTo { bot: "w".into(), group: None });
    world.act(Act::Delete { id: "z".into() });
    let view = world.wait("no groups", |view| view.roster.groups().is_empty()).await;
    assert_eq!(names(&view), ["T3Bot", "Waffle", "Pumpkin"], "only Zebra was deleted");
    assert!(view.roster.bots().iter().all(|bot| bot.group.is_none()));
}

#[tokio::test]
async fn what_changes_no_group_saves_nothing() {
    let world = World::start(|_, _| done("Okay.")).await;
    world.act(team_up("z", "w"));
    let view = world.wait("the team", |view| !view.roster.groups().is_empty()).await;
    let team = view.roster.groups()[0].id.clone();
    world.until("the bot in T3 Code", || world.read("support/settings.json").contains("\"shown\"")).await;
    let settings = world.folder.path().join("support/settings.json");
    fs::remove_file(&settings).unwrap();
    world.act(team_up("w", "z"));
    world.act(team_up("w", "gone"));
    world.act(Act::MoveTo { bot: "p".into(), group: Some("gone".into()) });
    world.act(Act::RenameGroup { id: team.clone(), name: "Waffle & Zebra".into() });
    world.act(Act::SetTeam { id: team, on: true });
    world.act(Act::Type { bot: "first".into(), text: "Still here".into() });
    world.until("all of it", || world.bot().view().draft.text == "Still here").await;
    assert!(!settings.exists());
}
