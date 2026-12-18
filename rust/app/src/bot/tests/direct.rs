//! The same app on the other route, with a made-up `claude` that says what the real one was recorded saying.

use super::*;
use crate::view::Alerts;

/// Answers anything, asks before it touches a file, and takes for ever when told to dawdle.
const CLAUDE: &str = r#"#!/bin/sh
cd "$(dirname "$0")"
echo "$@" >> claude.log
if [ "$1" = auth ]; then cat claude.status; exit; fi
says() { sed -n 's/^< //p'; }
case "$*" in *--resume*) if [ -f claude.forgot ]; then says < "$RECORDINGS/no_conversation.ndjson"; exit 1; fi ;; esac
answers() {
    echo '{"type": "system", "subtype": "init"}'
    echo '{"type": "stream_event", "event": {"type": "message_start", "message": {"id": "'$$-$count'"}}, "parent_tool_use_id": null}'
    echo '{"type": "stream_event", "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Claude here."}}, "parent_tool_use_id": null}'
    echo '{"type": "result", "subtype": "success", "is_error": false, "result": "Claude here."}'
}
count=0
while IFS= read -r line; do
    count=$((count + 1))
    printf '%s\n' "$line" >> claude.said
    case "$line" in
    *'"initialize"'*'"sdkMcpServers"'*|*'"sdkMcpServers"'*'"initialize"'*) says < "$RECORDINGS/hello.ndjson" ;;
    *'"interrupt"'*) sed '1,/"interrupt"/d' "$RECORDINGS/interrupted.ndjson" | says ;;
    *'"behavior":"allow"'*) sed '1,/"behavior"/d' "$RECORDINGS/allowed.ndjson" | says ;;
    *'"behavior":"deny"'*) sed '1,/"behavior"/d' "$RECORDINGS/declined.ndjson" | says ;;
    *'touch a file'*) sed '/"behavior"/,$d' "$RECORDINGS/allowed.ndjson" | says ;;
    *'dawdle'*) sed '/"interrupt"/,$d' "$RECORDINGS/interrupted.ndjson" | says ;;
    *'"type":"user"'*) answers ;;
    esac
done
"#;

const RECORDINGS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../core/tests/recordings");

/// The app on T3 Code, with a Claude Code that's installed and signed in.
async fn world() -> World {
    let world = World::start(|_, _| done("T3 Code here.")).await;
    install(&world);
    world
}

fn install(world: &World) {
    let file = |name: &str| world.folder.path().join(name);
    write(file("claude.status"), r#"{"loggedIn": true, "authMethod": "claude.ai"}"#);
    write(file("claude"), CLAUDE.replace("$RECORDINGS", RECORDINGS));
    fs::set_permissions(file("claude"), fs::Permissions::from_mode(0o755)).unwrap();
}

async fn run_directly(world: &World, on: bool) -> View {
    world.act(Act::RunDirectly { on });
    world.wait("the other route", |view| view.agents.is_direct == on && view.can_submit()).await
}

fn saved(world: &World) -> Value {
    serde_json::from_str(&world.read("support/settings.json")).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_is_left_alone_until_the_user_chooses_it() {
    let mut world = world().await;
    assert_eq!(last(&world.say("Hello").await), "T3 Code here.");
    world.open();
    world.wait("the next start", View::can_submit).await;
    assert!(!world.view().agents.is_direct);
    assert_eq!(world.read("claude.log"), "");
}

#[tokio::test(flavor = "multi_thread")]
async fn each_route_goes_on_where_it_was() {
    let mut world = world().await;
    world.say("Hello").await;
    let before = saved(&world);

    run_directly(&world, true).await;
    let sent = world.sent_to("main");
    let view = world.say("Are you there?").await;
    assert_eq!(texts(&view)[texts(&view).len() - 2..], ["Are you there?", "Claude here."]);
    assert_eq!(world.sent_to("main"), sent, "nothing goes to T3 Code");
    let now = saved(&world);
    assert_eq!((&now["bots"], &now["sync"], &now["watches"]), (&before["bots"], &before["sync"], &before["watches"]));

    world.open();
    let view = world.wait("the next start", View::can_submit).await;
    assert!(view.agents.is_direct);
    assert_eq!(last(&view), "Claude here.");
    world.say("Still there?").await;
    let log = world.read("claude.log");
    assert_eq!((log.matches("--session-id").count(), log.matches("--resume").count()), (1, 1), "{log}");

    let view = run_directly(&world, false).await;
    assert_eq!(last(&view), "T3 Code here.");
    assert_eq!(last(&world.say("And you?").await), "T3 Code here.");
    assert!(world.last_sent().contains("And you?"));
    assert!(!world.read("claude.said").contains("And you?"));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_users_click_lets_a_bot_do_something() {
    let world = world().await;
    run_directly(&world, true).await;
    for (allows, behavior, answer) in [(false, "deny", "The command was refused"), (true, "allow", "I ran")] {
        world.submit("Please touch a file");
        let view = world.wait("the question", |view| !view.agents.approvals.is_empty()).await;
        let asked = view.agents.approvals[0].clone();
        assert_eq!((asked.tool.as_str(), view.agents.approvals.len()), ("Bash", 1));
        assert!(asked.input.contains("command: touch allowed.txt"), "{}", asked.input);
        assert!(!world.read("claude.said").contains(behavior));

        world.act(Act::Decide { thread: asked.thread, request: asked.request, allows });
        let view = world.wait("the answer", |view| view.can_submit() && last(view).starts_with(answer)).await;
        assert!(view.agents.approvals.is_empty());
        assert!(world.read("claude.said").contains(&format!(r#""behavior":"{behavior}""#)));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_that_waits_for_an_ok_catches_the_eye() {
    let world = world().await;
    run_directly(&world, true).await;
    world.act(Act::ChooseAlerts { alerts: Alerts::On });
    world.submit("Please touch a file");
    world.wait("the mark", |view| view.attention.contains_key("first") && !view.agents.approvals.is_empty()).await;
    let view = run_directly(&world, false).await;
    assert!(view.attention.is_empty(), "that was about the other conversation");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_reply_can_be_stopped() {
    let world = world().await;
    run_directly(&world, true).await;
    world.submit("Now dawdle");
    world.until("the start of it", || world.read("claude.said").contains("dawdle")).await;
    world.wait("the thinking", |view| view.phase != Phase::Ready).await;
    world.act(Act::Stop);
    world.wait("the end", View::can_submit).await;
    assert_eq!(last(&world.say("Something else").await), "Claude here.");
    assert!(world.read("claude.said").contains(r#""interrupt""#));
}

#[tokio::test(flavor = "multi_thread")]
async fn t3_code_still_works_when_claude_does_not() {
    let world = world().await;
    for (status, problem) in [(r#"{"loggedIn": false}"#, "sign"), ("", "version")] {
        write(world.folder.path().join("claude.status"), status);
        world.act(Act::RunDirectly { on: true });
        let view = world.wait("the problem", |view| matches!(view.phase, Phase::Broken(_))).await;
        let Phase::Broken(shown) = &view.phase else { unreachable!() };
        assert!(shown.to_lowercase().contains(problem), "{shown}");
        assert_eq!(view.agents.problem.as_ref(), Some(shown));

        run_directly(&world, false).await;
        assert_eq!(last(&world.say("Hello").await), "T3 Code here.");
    }
    // Without the file, it would look for the real one.
    write(world.folder.path().join("claude"), "#!/bin/sh\nexit 1");
    world.act(Act::RunDirectly { on: true });
    world.wait("the problem", |view| matches!(view.phase, Phase::Broken(_))).await;
    install(&world);
    world.act(Act::TryAgain);
    world.wait("it to be there after all", View::can_submit).await;
    assert_eq!(last(&world.say("Hello").await), "Claude here.");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_claude_cleared_away_is_begun_again() {
    let mut world = world().await;
    run_directly(&world, true).await;
    world.say("Hello").await;
    let before = world.view().roster.current().thread.clone();
    write(world.folder.path().join("claude.forgot"), "");
    world.open();
    world.wait("the next start", View::can_submit).await;
    let view = world.say("Do you remember me?").await;
    assert_eq!((&texts(&view)[texts(&view).len() - 2..], &view.problem), (&["Do you remember me?", "Claude here."][..], &None));
    let said = world.read("claude.said");
    assert_eq!(said.matches("You are T3Bot").count(), 2, "it needs its instructions again");
    assert_eq!(said.matches("Do you remember me?").count(), 1);
    assert_ne!(world.view().roster.current().thread, before);
}

#[tokio::test(flavor = "multi_thread")]
async fn quitting_asks_first_when_that_cuts_something_off() {
    let world = world().await;
    run_directly(&world, true).await;
    world.submit("Now dawdle");
    world.until("the start of it", || world.read("claude.said").contains("dawdle")).await;
    let told = |wanted: fn(&Change) -> bool| world.changes.lock().unwrap().iter().any(wanted);
    world.bot().quit(false);
    world.until("the question", || told(|change| matches!(change, Change::AskToQuit))).await;
    assert!(!told(|change| matches!(change, Change::Quit)));
    world.bot().quit(true);
    world.until("the end", || told(|change| matches!(change, Change::Quit))).await;
}
