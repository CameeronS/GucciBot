//! The connection to T3 Code, as Plugins shows it.

use super::*;

// MARK: T3 Code

const SIGN_IN: &str = "support/t3-code-sign-in.json";

/// Opened with this as the saved sign-in.
async fn signed_in_with(saved: Option<Value>) -> World {
    let mut world = World::new(|_, _| done("Quick.")).await;
    let file = world.folder.path().join(SIGN_IN);
    match saved {
        Some(saved) => write(file, saved.to_string()),
        None => fs::remove_file(file).unwrap(),
    }
    world.open();
    world.wait("the start", View::can_submit).await;
    world
}

/// The pages the browser was asked to open, as the fields in their addresses.
fn pages(world: &World) -> Vec<HashMap<String, String>> {
    let changes = world.changes.lock().unwrap();
    let opened = changes.iter().filter_map(|change| if let Change::Open(page) = change { Some(page) } else { None });
    opened.map(|page| url::Url::parse(page).unwrap().query_pairs().into_owned().collect()).collect()
}

fn is_saved(world: &World) -> bool {
    world.folder.path().join(SIGN_IN).exists()
}

#[tokio::test]
async fn giving_up_on_the_browser_leaves_room_for_another_try() {
    let world = signed_in_with(None).await;
    world.act(Act::Connect);
    world.until("the page", || pages(&world).len() == 1).await;
    world.wait("the wait", |view| view.is_connecting).await;
    world.act(Act::CancelConnect);
    let view = world.wait("no more waiting", |view| !view.is_connecting).await;
    assert_eq!((view.is_connected, &view.connection_problem, &view.problem), (false, &None, &None));
    let answer = |page: &HashMap<String, String>, what: &str| format!("{}?{what}&state={}", page["redirect_uri"], page["state"]);
    // Nobody listens to that page any more.
    assert!(reqwest::get(answer(&pages(&world)[0], "code=yes")).await.is_err());

    world.act(Act::Connect);
    world.until("the next page", || pages(&world).len() == 2).await;
    reqwest::get(answer(&pages(&world)[1], "error=access_denied")).await.unwrap();
    let view = world.wait("the refusal", |view| view.connection_problem.is_some()).await;
    assert_eq!(view.connection_problem.as_deref(), Some("You didn't approve GucciBot."));
    assert!(!view.is_connecting && view.problem.is_none() && !is_saved(&world));

    world.act(Act::Connect);
    world.until("the last page", || pages(&world).len() == 3).await;
    assert_eq!(world.wait("the wait", |view| view.is_connecting).await.connection_problem, None);
    reqwest::get(answer(&pages(&world)[2], "code=yes")).await.unwrap();
    let view = world.wait("the connection", |view| view.is_connected && !view.is_connecting).await;
    assert!(view.connection_problem.is_none() && is_saved(&world));
}

#[tokio::test]
async fn without_t3_code_it_says_to_open_it() {
    let mut world = signed_in_with(None).await;
    let runtime = world.read("t3home/userdata/server-runtime.json");
    fs::remove_file(world.folder.path().join("t3home/userdata/server-runtime.json")).unwrap();
    world.act(Act::Connect);
    let is_told = |view: &View| view.connection_problem.as_deref().is_some_and(|it| it.starts_with("T3 Code isn't running"));
    let view = world.wait("why not", is_told).await;
    assert!(!view.is_connecting && view.problem.is_none() && pages(&world).is_empty());

    // Also at the start, when the user connected before.
    write(world.folder.path().join(SIGN_IN), json!({"token": "test", "expires": 4e9}).to_string());
    world.open();
    assert!(is_told(&world.wait("the start", View::can_submit).await) && is_saved(&world));
    // Once it runs, the saved sign-in is good again without a word from the user.
    write(world.folder.path().join("t3home/userdata/server-runtime.json"), runtime);
    let view = world.wait("the connection", |view| view.is_connected).await;
    assert!(view.connection_problem.is_none() && pages(&world).is_empty());
}

#[tokio::test]
async fn disconnecting_forgets_the_sign_in_and_bots_carry_on_through_the_command() {
    let mut world = signed_in_with(Some(json!({"token": "test", "expires": 4e9}))).await;
    assert!(world.say("First").await.is_connected);
    world.act(Act::DisconnectT3);
    let view = world.wait("no connection", |view| !view.is_connected).await;
    assert!(view.connection_problem.is_none() && view.problem.is_none() && !is_saved(&world));
    let view = world.say("Second").await;
    assert_eq!(texts(&view), ["First", "Quick.", "Second", "Got it the slower way."]);
    assert!(world.sent_to("main").iter().all(|message| !message.contains("Second")));
    assert!(view.connection_problem.is_none(), "it's what the user wanted");
    world.open();
    let view = world.wait("the next start", View::can_submit).await;
    assert!(!view.is_connected && view.connection_problem.is_none());
}

#[tokio::test]
async fn a_sign_in_that_expired_since_says_so_at_the_start() {
    let world = signed_in_with(Some(json!({"token": "test", "expires": 1.0}))).await;
    let view = world.view();
    assert_eq!((view.is_connected, view.connection_problem.as_deref()), (false, Some(crate::bot::RAN_OUT)));
    assert!(view.problem.is_none());
    world.act(Act::DisconnectT3);
    world.wait("nothing to say", |view| view.connection_problem.is_none()).await;
    assert!(!is_saved(&world));
}
