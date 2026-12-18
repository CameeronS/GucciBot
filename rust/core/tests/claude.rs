//! How Claude Code is run. A made-up `claude` replays what the real one wrote, and then misbehaves.
#![cfg(unix)]

use std::{
    collections::BTreeMap,
    env, fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::Command as Program,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::future::{BoxFuture, FutureExt};
use serde_json::{Value, json};
use t3bot_core::{
    Error, Result,
    brain_model::BrainModel,
    chat_image::ChatImage,
    direct::{Agent, Ask, Command, Ending, Happening, Opening, Permission, Reply, Request, Role, Session, Tools, claude::Claude},
    place,
};
use tempfile::TempDir;
use tokio::{sync::Notify, time::timeout};
use uuid::Uuid;

const SIGNED_IN: &str = r#"{"loggedIn": true, "authMethod": "claude.ai", "email": "someone@example.com"}"#;

/// Replays recordings. In them, `> ` is what T3Bot says, which it waits for, and `< ` what Claude Code does.
/// `! ` runs a command, for what can't be recorded.
const REPLAY: &str = r#"#!/bin/sh
cd "$(dirname "$0")"
if [ "$1" = auth ]; then cat status; exit; fi
echo $$ > pid
printf '%s\n' "$@" > arguments
env | cut -d= -f1 > variables
exec 3<&0
while IFS= read -r line; do
    case "$line" in
        "> "*) IFS= read -r said <&3 && printf '%s\n' "$said" >> heard ;;
        "! "*) eval "${line#! }" ;;
        *) printf '%s\n' "${line#< }" ;;
    esac
done < script
cat <&3 >> heard
"#;

struct Fake {
    folder: TempDir,
    claude: Claude,
}

impl Fake {
    /// Each part is the name of a recording, or lines as they are in one.
    fn new(parts: &[&str]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let recordings = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recordings");
        let script = parts.iter().map(|part| match part.contains(' ') {
            true => format!("{part}\n"),
            false => fs::read_to_string(recordings.join(part).with_extension("ndjson")).unwrap(),
        });
        fs::write(folder.path().join("script"), script.collect::<String>()).unwrap();
        fs::write(folder.path().join("status"), SIGNED_IN).unwrap();
        fs::write(folder.path().join("heard"), "").unwrap();
        let file = folder.path().join("claude");
        fs::write(&file, REPLAY).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        Self { claude: Claude::new(Some(file)).unwrap(), folder }
    }

    fn opening(&self, role: Role) -> Opening {
        Opening {
            conversation: "00000000-0000-4000-8000-000000000001".into(),
            is_resuming: false,
            folder: self.folder.path().into(),
            model: model("claude-sonnet-5-5", Some("effort=low")),
            role,
        }
    }

    async fn open(&self, role: Role) -> Session {
        self.claude.open(self.opening(role)).await.unwrap()
    }

    /// A session that has begun with what the parts say.
    async fn bot(parts: &[&str]) -> (Self, Session) {
        let fake = Self::new(&[&["hello"], parts].concat());
        let session = fake.open(bot()).await;
        (fake, session)
    }

    fn lines(&self, file: &str) -> Vec<String> {
        fs::read_to_string(self.folder.path().join(file)).unwrap().lines().map(String::from).collect()
    }

    /// What T3Bot said to it, without the handshake.
    async fn heard(&self, session: Session) -> Vec<Value> {
        assert_eq!(rest(session).await.pop(), Some(Happening::Gone(None)));
        let heard = self.lines("heard").into_iter().map(|line| serde_json::from_str::<Value>(&line).unwrap());
        heard.filter(|said| said["request_id"] != "hello" && said["response"]["response"]["mcp_response"].is_null()).collect()
    }

    async fn is_running(&self) -> bool {
        for _ in 0..200 {
            let process = self.lines("pid").concat();
            if !Program::new("kill").args(["-0", &process]).output().unwrap().status.success() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
            tokio::task::yield_now().await;
        }
        true
    }
}

/// Has one tool that answers, one that fails and one that waits.
#[derive(Default)]
struct Toolbox {
    called: Mutex<Vec<(String, Value)>>,
    go: Notify,
}

impl Tools for Toolbox {
    fn list(&self) -> Vec<Value> {
        vec![json!({"name": "list_threads", "description": "Lists threads", "inputSchema": {"type": "object"}})]
    }

    fn call<'a>(&'a self, name: &'a str, arguments: Value) -> BoxFuture<'a, Result<String>> {
        self.called.lock().unwrap().push((name.into(), arguments));
        async move {
            match name {
                "slow" => self.go.notified().await,
                "broken" => return Err(Error::new("There are no threads.")),
                _ => {}
            }
            Ok("One thread: Purple Giraffe, idle.".into())
        }
        .boxed()
    }
}

/// Variables can't be changed safely in here, so the test runs itself again with them. True the second time.
fn is_again(test: &str, variables: &[(&str, &str)]) -> bool {
    if env::var_os("T3BOT_TEST_AGAIN").is_some() {
        return true;
    }
    let mut again = Program::new(env::current_exe().unwrap());
    let output = again.args(["--exact", test]).env("T3BOT_TEST_AGAIN", "1").envs(variables.iter().copied()).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    false
}

fn bot() -> Role {
    Role::Bot(Arc::new(Toolbox::default()))
}

fn model(slug: &str, fast_option: Option<&str>) -> BrainModel {
    BrainModel {
        provider: "claudeAgent".into(),
        provider_name: "Claude".into(),
        slug: slug.into(),
        name: slug.into(),
        is_legacy: false,
        fast_option: fast_option.map(String::from),
    }
}

fn say(session: &Session, text: &str) {
    session.commands.send(Command::Say { text: text.into(), images: vec![] }).unwrap();
}

fn reply(session: &Session, request: &str, reply: Reply) {
    session.commands.send(Command::Reply { request: request.into(), reply }).unwrap();
}

async fn next(session: &mut Session) -> Option<Happening> {
    timeout(Duration::from_secs(60), session.happenings.recv()).await.expect("something to happen")
}

/// Ends the session, and returns what still happened.
async fn rest(session: Session) -> Vec<Happening> {
    let Session { commands, happenings } = session;
    let mut session = Session { commands: tokio::sync::mpsc::unbounded_channel().0, happenings };
    drop(commands);
    let mut all = vec![];
    while let Some(happening) = next(&mut session).await {
        all.push(happening);
    }
    all
}

/// What happens up to the end of the turn, with the pieces of a message put together.
async fn turn(session: &mut Session) -> Vec<Happening> {
    let mut all = vec![];
    loop {
        match (next(session).await.expect("the turn to end"), all.last_mut()) {
            (Happening::Text { message, piece }, Some(Happening::Text { message: last, piece: text })) if *last == message => {
                text.push_str(&piece);
            }
            (happening, _) => all.push(happening),
        }
        if let Some(Happening::Finished(_)) = all.last() {
            return all;
        }
    }
}

/// What T3Bot answered to one request.
fn answer<'a>(heard: &'a [Value], id: &str) -> &'a Value {
    heard.iter().map(|said| &said["response"]).find(|response| response["request_id"] == id).expect("an answer")
}

fn message(id: &str, piece: &str) -> Happening {
    Happening::Text { message: id.into(), piece: piece.into() }
}

fn asks(happening: Option<Happening>) -> Request {
    let Some(Happening::Asks(request)) = happening else { panic!("{happening:?} instead of a request") };
    request
}

fn touch(id: &str, file: &str) -> Request {
    let about = format!("Create empty file {file}");
    let input = json!({"command": format!("touch {file}"), "description": about});
    Request { id: id.into(), ask: Ask::Approval { tool: "Bash".into(), input, about: Some(about) } }
}

const DONE: Happening = Happening::Finished(Ending::Completed);

// MARK: Check

#[tokio::test]
async fn check_names_the_version_and_the_models_without_saying_anything() {
    let fake = Fake::new(&["hello"]);
    let found = fake.claude.check().await.unwrap();
    assert_eq!(found.name, "Claude Code 2.1.352");
    let haiku = "claude-haiku-4-5-20251001";
    let mut models = [model("claude-sonnet-5-5", Some("effort=low")), model(haiku, None)];
    (models[0].name, models[1].name, models[1].is_legacy) = ("Sonnet 5.5".into(), "Haiku 4.5".into(), true);
    assert_eq!(found.models, models);
    assert!(fake.lines("heard").iter().all(|said| !said.contains(r#""type":"user""#)));
    assert!(fake.lines("arguments").contains(&"--no-session-persistence".into()));
    assert!(!fake.is_running().await);
}

#[tokio::test]
async fn check_says_what_the_user_has_to_do() {
    let fake = Fake::new(&["hello"]);
    fs::write(fake.folder.path().join("status"), r#"{"loggedIn": false, "authMethod": "none"}"#).unwrap();
    let error = fake.claude.check().await.unwrap_err();
    assert_eq!(error, Error::new("Claude Code isn't signed in. Sign in with it in a terminal, then try again."));
    for status in ["", "unknown command", r#"{"authMethod": "claude.ai"}"#] {
        fs::write(fake.folder.path().join("status"), status).unwrap();
        assert!(fake.claude.check().await.unwrap_err().to_string().starts_with("This version of Claude Code"), "{status}");
    }
    fs::remove_file(fake.folder.path().join("claude")).unwrap();
    assert_eq!(fake.claude.check().await.unwrap_err(), Error::new("I couldn't start Claude Code."));
}

#[tokio::test]
async fn a_handshake_it_does_not_understand_fails_the_check() {
    let odd = r#"< {"type": "control_response", "response": {"subtype": "success", "request_id": "hello", "response": {}}}"#;
    let refused = r#"< {"type": "control_response", "response": {"subtype": "error", "request_id": "hello", "error": "No."}}"#;
    for answer in [odd, refused] {
        let error = Fake::new(&["> hello", answer]).claude.check().await.unwrap_err();
        assert!(error.to_string().starts_with("This version of Claude Code"), "{error}");
    }
    let error = Fake::new(&["! echo 'No room left.' >&2; exit 3"]).claude.check().await.unwrap_err();
    assert_eq!(error, Error::new("Claude Code stopped. It said: No room left."));
}

#[test]
fn it_is_found_where_it_installs_itself_unless_another_is_chosen() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().to_str().unwrap();
    if !is_again("it_is_found_where_it_installs_itself_unless_another_is_chosen", &[("HOME", path), ("PATH", "")]) {
        return;
    }
    let found = || Claude::new(None).map(|claude| format!("{claude:?}"));
    // Homebrew's folders are always looked in, and the computer that runs this may have the real one there.
    if let Err(error) = found() {
        assert_eq!(error, Error::new("I can't find the claude command. Install Claude Code, then reopen T3Bot."));
    }
    for folder in [".claude/local", ".local/bin"] {
        let file = place::home().join(folder).join("claude");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(found().unwrap().contains(folder));
    }
    let chosen = env::current_exe().unwrap();
    assert!(format!("{:?}", Claude::new(Some(chosen.clone())).unwrap()).contains(chosen.to_str().unwrap()));
}

// MARK: Opening

#[tokio::test(start_paused = true)]
async fn silence_at_the_handshake_is_an_error_and_ends_the_program() {
    let fake = Fake::new(&["! exec sleep 60"]);
    let error = fake.claude.open(fake.opening(bot())).await.map(drop).unwrap_err();
    assert_eq!(error, Error::NoAnswer("Claude Code took too long to answer.".into()));
}

#[tokio::test]
async fn a_conversation_that_is_gone_is_not_started_anew() {
    let fake = Fake::new(&["no_conversation", "! echo 'No conversation found' >&2; exit 1"]);
    let opening = Opening { is_resuming: true, ..fake.opening(bot()) };
    let error = fake.claude.open(opening).await.map(drop).unwrap_err();
    assert_eq!(error, Error::MissingThread("Claude Code no longer has this conversation.".into()));
    let arguments = fake.lines("arguments");
    assert!(arguments.windows(2).any(|pair| pair == ["--resume", "00000000-0000-4000-8000-000000000001"]));
    assert!(!arguments.contains(&"--session-id".into()));
}

#[tokio::test]
async fn a_bot_asks_about_everything_but_its_tools_and_the_web() {
    let (fake, session) = Fake::bot(&[]).await;
    drop(session);
    let arguments = fake.lines("arguments");
    let has = |pair: [&str; 2]| arguments.windows(2).any(|found| found == pair);
    assert!(has(["--permission-mode", "manual"]) && has(["--setting-sources", "project"]), "{arguments:?}");
    assert!(has(["--session-id", "00000000-0000-4000-8000-000000000001"]) && has(["--permission-prompt-tool", "stdio"]));
    assert!(has(["--model", "claude-sonnet-5-5"]) && has(["--effort", "low"]));
    for argument in
        ["--strict-mcp-config", "--allowedTools=mcp__t3bot__*,WebSearch,WebFetch", "--disallowedTools=AskUserQuestion"]
    {
        assert!(arguments.contains(&argument.into()), "{argument}");
    }
}

#[tokio::test]
async fn a_thread_at_work_has_the_users_settings_and_the_chosen_mode() {
    let modes = [
        (Permission::Ask, "manual"),
        (Permission::AcceptEdits, "acceptEdits"),
        (Permission::Plan, "plan"),
        (Permission::Auto, "auto"),
    ];
    for (permission, mode) in modes {
        let fake = Fake::new(&["hello"]);
        assert!(fake.claude.permissions().contains(&permission));
        let opening = Opening { model: model("old", None), ..fake.opening(Role::Work(permission)) };
        drop(fake.claude.open(opening).await.unwrap());
        let arguments = fake.lines("arguments");
        assert!(arguments.windows(2).any(|pair| pair == ["--permission-mode", mode]), "{arguments:?}");
        let unwanted = ["--setting-sources", "--strict-mcp-config", "--allowedTools", "--effort", "bypass", "--bare"];
        assert!(!arguments.iter().any(|argument| unwanted.iter().any(|it| argument.contains(it))), "{arguments:?}");
        let hello: Value = serde_json::from_str(&fake.lines("heard")[0]).unwrap();
        assert_eq!(hello["request"], json!({"subtype": "initialize", "hooks": null, "sdkMcpServers": []}));
    }
}

#[tokio::test]
async fn it_is_not_taken_for_a_part_of_another_session() {
    let outer = [("CLAUDECODE", "1"), ("CLAUDE_CODE_SESSION_ID", "outer"), ("CLAUDE_CONFIG_DIR", "/nowhere")];
    if !is_again("it_is_not_taken_for_a_part_of_another_session", &outer) {
        return;
    }
    let (fake, session) = Fake::bot(&[]).await;
    drop(session);
    let variables = fake.lines("variables");
    assert!(!variables.iter().any(|name| name == "CLAUDECODE" || name == "CLAUDE_CODE_SESSION_ID"));
    assert!(variables.contains(&"CLAUDE_CONFIG_DIR".into()));
}

// MARK: Asking

#[tokio::test]
async fn a_declined_approval_is_not_carried_out() {
    let (fake, mut session) = Fake::bot(&["declined"]).await;
    say(&session, "Run touch declined.txt");
    assert_eq!(next(&mut session).await, Some(Happening::Began));
    assert_eq!(asks(next(&mut session).await), touch("request-4", "declined.txt"));
    reply(&session, "request-4", Reply::Decline);
    let said = message("message-5", "The command was refused, so I didn't run `");
    assert_eq!(turn(&mut session).await, [said, DONE]);
    let heard = fake.heard(session).await;
    let declined = json!({"behavior": "deny", "message": "The user declined this."});
    let expected = json!({"subtype": "success", "request_id": "request-4", "response": declined});
    assert_eq!(answer(&heard, "request-4"), &expected);
}

#[tokio::test]
async fn an_allowed_approval_gets_its_input_back_unchanged() {
    let (fake, mut session) = Fake::bot(&["allowed"]).await;
    say(&session, "Run touch allowed.txt");
    next(&mut session).await;
    let request = asks(next(&mut session).await);
    reply(&session, "another", Reply::Allow);
    reply(&session, &request.id, Reply::Allow);
    reply(&session, &request.id, Reply::Decline);
    assert_eq!(turn(&mut session).await.pop(), Some(DONE));
    let heard = fake.heard(session).await;
    assert_eq!(heard.len(), 2, "only the open request is answered, and once");
    let Ask::Approval { input, .. } = request.ask else { panic!() };
    assert_eq!(heard[1]["response"]["response"], json!({"behavior": "allow", "updatedInput": input}));
}

#[tokio::test]
async fn a_question_is_answered_under_its_own_text() {
    let fake = Fake::new(&["hello", "question"]);
    let mut session = fake.open(Role::Work(Permission::Ask)).await;
    say(&session, "Ask me: tea or coffee?");
    next(&mut session).await;
    let request = asks(next(&mut session).await);
    let Ask::Questions(asked) = &request.ask else { panic!() };
    assert_eq!((asked[0].id.as_str(), asked[0].question.as_str(), asked[0].multi_select), ("1", "Tea or coffee?", false));
    assert_eq!(asked[0].options.iter().map(|option| option.label.as_str()).collect::<Vec<_>>(), ["Tea", "Coffee"]);
    let both = vec!["Tea".into(), "Coffee".into()];
    reply(&session, &request.id, Reply::Answers(BTreeMap::from([("1".into(), both)])));
    assert_eq!(turn(&mut session).await.pop(), Some(DONE));
    let heard = fake.heard(session).await;
    let answer = &answer(&heard, &request.id)["response"];
    assert_eq!(
        (&answer["behavior"], &answer["updatedInput"]["answers"]),
        (&json!("allow"), &json!({"Tea or coffee?": "Tea, Coffee"}))
    );
    assert_eq!(answer["updatedInput"]["questions"][0]["header"], "Drink");
}

#[tokio::test]
async fn a_reply_that_does_not_fit_declines() {
    let unknown = || Reply::Answers(BTreeMap::from([("2".into(), vec!["Tea".into()])]));
    for (recording, misfit) in [("question", Reply::Allow), ("question", unknown()), ("allowed", unknown())] {
        let (fake, mut session) = Fake::bot(&[recording]).await;
        say(&session, "Go on");
        next(&mut session).await;
        let request = asks(next(&mut session).await);
        reply(&session, &request.id, misfit);
        turn(&mut session).await;
        assert_eq!(answer(&fake.heard(session).await, &request.id)["response"]["behavior"], "deny", "{recording}");
    }
}

#[tokio::test]
async fn what_cannot_be_read_is_never_allowed() {
    let (fake, mut session) = Fake::bot(&[
        r#"< {"type": "control_request", "request_id": "a", "request": {"subtype": "can_use_tool", "tool_name": "Bash"}}"#,
        r#"< {"type": "control_request", "request_id": "b", "request": {"subtype": "can_use_tool", "input": {}}}"#,
        r#"< {"type": "control_request", "request_id": "c", "request": {"subtype": "can_use_tool", "tool_name": "AskUserQuestion", "input": {"questions": [{"header": "?"}]}}}"#,
        r#"< {"type": "control_request", "request_id": "d", "request": {"subtype": "something_new", "input": {}}}"#,
        r#"< {"type": "control_request", "request_id": "e", "request": {"subtype": "mcp_message", "server_name": "other", "message": {}}}"#,
        "> 1\n> 2\n> 3\n> 4\n> 5\n< done",
        "allowed",
    ])
    .await;
    say(&session, "Run touch allowed.txt");
    assert_eq!(next(&mut session).await, Some(Happening::Began), "none of them reach the user");
    let request = asks(next(&mut session).await).id;
    reply(&session, &request, Reply::Decline);
    turn(&mut session).await;
    let heard = fake.heard(session).await;
    for id in ["a", "b", "c"] {
        assert_eq!(answer(&heard, id)["response"]["behavior"], "deny", "{id}");
    }
    for id in ["d", "e"] {
        assert_eq!(answer(&heard, id)["subtype"], "error", "{id}");
    }
}

#[tokio::test]
async fn interrupting_withdraws_what_was_asked() {
    let (fake, mut session) = Fake::bot(&["withdrawn"]).await;
    say(&session, "Run touch x1.txt");
    next(&mut session).await;
    assert_eq!(asks(next(&mut session).await), touch("request-4", "x1.txt"));
    session.commands.send(Command::Interrupt).unwrap();
    let interrupted = Happening::Finished(Ending::Interrupted);
    assert_eq!(turn(&mut session).await, [Happening::Withdrawn("request-4".into()), interrupted]);
    reply(&session, "request-4", Reply::Allow);
    let heard = fake.heard(session).await;
    assert_eq!((heard.len(), &heard[1]["request"]), (2, &json!({"subtype": "interrupt"})));
}

// MARK: Talking

#[tokio::test]
async fn a_turn_can_be_interrupted_while_it_writes() {
    let (_fake, mut session) = Fake::bot(&["interrupted", "signed_out"]).await;
    say(&session, "Count from 1 to 300 in words.");
    assert_eq!(next(&mut session).await, Some(Happening::Began));
    assert_eq!(next(&mut session).await, Some(message("message-1", "**")));
    session.commands.send(Command::Interrupt).unwrap();
    assert_eq!(turn(&mut session).await, [Happening::Finished(Ending::Interrupted)]);
    say(&session, "hi");
    assert_eq!(next(&mut session).await, Some(Happening::Began), "it can be used afterwards");
}

#[tokio::test]
async fn words_during_a_turn_are_taken_up_in_it_or_right_after() {
    let (_fake, mut session) = Fake::bot(&["queued", "steered"]).await;
    say(&session, "Count from 1 to 40 in words.");
    say(&session, "Stop counting; just say banana.");
    let counted = message("message-1", "one, two, three, four, five, six, seven, eight, nine, ten,");
    assert_eq!(turn(&mut session).await, [Happening::Began, counted, DONE]);
    assert_eq!(turn(&mut session).await, [Happening::Began, message("message-3", "Banana."), DONE]);

    say(&session, "Make three files.");
    next(&mut session).await;
    let request = asks(next(&mut session).await).id;
    say(&session, "Just say kiwi.");
    reply(&session, &request, Reply::Allow);
    let all = turn(&mut session).await;
    assert!(matches!(&all[..], [Happening::Text { piece, .. }, DONE] if piece == "kiwi"), "{all:?}");
}

#[tokio::test]
async fn pictures_and_a_new_model_go_along() {
    let (fake, session) = Fake::bot(&[]).await;
    let picture = ChatImage { name: "red.png".into(), mime_type: "image/png", data: Arc::from(*b"red") };
    session.commands.send(Command::Say { text: "Look".into(), images: vec![picture.clone()] }).unwrap();
    session.commands.send(Command::Say { text: String::new(), images: vec![picture] }).unwrap();
    session.commands.send(Command::Use(model("claude-opus-5-5", Some("reasoningEffort=low")))).unwrap();
    session.commands.send(Command::Use(model("old", None))).unwrap();
    let heard = fake.heard(session).await;
    let picture = json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "cmVk"}});
    assert_eq!(heard[0]["message"], json!({"role": "user", "content": [{"type": "text", "text": "Look"}, picture]}));
    assert_eq!(heard[0]["session_id"], "00000000-0000-4000-8000-000000000001");
    assert_eq!(heard[1]["message"]["content"], json!([picture]));
    assert_eq!(heard[2]["request"], json!({"subtype": "set_model", "model": "claude-opus-5-5"}));
    assert_eq!(heard[3]["request"], json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": "low"}}));
    assert_eq!(heard[5]["request"]["settings"], json!({"effortLevel": null}));
}

/// Nothing streams it, and it must not be lost.
#[tokio::test]
async fn an_error_the_program_writes_itself_is_told_once() {
    let (_fake, mut session) = Fake::bot(&["signed_out"]).await;
    say(&session, "hi");
    let error = "Not logged in · Please run /login";
    let failed = Happening::Finished(Ending::Failed(error.into()));
    assert_eq!(turn(&mut session).await, [Happening::Began, message("message-1", error), failed]);
}

#[tokio::test]
async fn something_done_in_the_background_begins_a_turn() {
    let (_fake, mut session) = Fake::bot(&["background"]).await;
    say(&session, "Wait six seconds in the background.");
    let started = [Happening::Began, Happening::Background(1), message("message-5", "started"), DONE];
    assert_eq!(turn(&mut session).await, started);
    let said = message("message-7", "The background command finished with exit code 0. It should have printed \"");
    assert_eq!(turn(&mut session).await, [Happening::Background(0), Happening::Began, said, DONE]);
}

#[tokio::test]
async fn an_agent_under_this_one_can_ask_but_is_not_heard() {
    let (_fake, mut session) = Fake::bot(&["under"]).await;
    say(&session, "Send an agent.");
    let sent = [Happening::Began, Happening::Background(1), message("message-5", "sent"), DONE];
    assert_eq!(turn(&mut session).await, sent);
    // No turn is going on here.
    let request = asks(next(&mut session).await);
    reply(&session, &request.id, Reply::Allow);
    let said = message("message-13", "The background agent finished and reported \"sub-done\".");
    assert_eq!(turn(&mut session).await, [Happening::Background(0), Happening::Began, said, DONE]);
}

// MARK: Tools

fn call(name: &str) -> String {
    let call = json!({"method": "tools/call", "params": {"name": name, "arguments": {"limit": 2}}, "jsonrpc": "2.0", "id": 7});
    let request = json!({"subtype": "mcp_message", "server_name": "t3bot", "message": call});
    format!("< {}", json!({"type": "control_request", "request_id": name, "request": request}))
}

/// What the made-up program got for its calls.
fn results(fake: &Fake, after: usize) -> Vec<Value> {
    let heard = fake.lines("heard").into_iter().map(|line| serde_json::from_str::<Value>(&line).unwrap());
    heard.map(|mut said| said["response"]["response"]["mcp_response"].take()).filter(|it| !it.is_null()).skip(after).collect()
}

#[tokio::test]
async fn a_bot_calls_its_tools_without_asking() {
    let toolbox = Arc::new(Toolbox::default());
    let fake = Fake::new(&["hello", "tool"]);
    let mut session = fake.open(Role::Bot(toolbox.clone())).await;
    say(&session, "Call list_threads");
    let all = turn(&mut session).await;
    assert!(matches!(&all[..], [Happening::Began, Happening::Text { .. }, DONE]), "{all:?}");
    assert_eq!(*toolbox.called.lock().unwrap(), [("list_threads".into(), json!({}))]);
    rest(session).await;
    let results = results(&fake, 0);
    assert_eq!(results[0]["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(results[2]["result"]["tools"][0]["name"], "list_threads");
    let text = json!([{"type": "text", "text": "One thread: Purple Giraffe, idle."}]);
    assert_eq!(results[3], json!({"jsonrpc": "2.0", "id": 2, "result": {"content": text, "isError": false}}));
}

#[tokio::test]
async fn a_failed_tool_call_tells_the_agent_why() {
    let (fake, mut session) = Fake::bot(&[&call("broken"), "> answer", "signed_out"]).await;
    say(&session, "hi");
    turn(&mut session).await;
    rest(session).await;
    let text = json!([{"type": "text", "text": "There are no threads."}]);
    assert_eq!(results(&fake, 3)[0]["result"], json!({"content": text, "isError": true}));
}

#[tokio::test]
async fn a_slow_tool_call_holds_nothing_up_and_is_still_answered_at_the_end() {
    let toolbox = Arc::new(Toolbox::default());
    let fake = Fake::new(&["hello", &call("slow"), "signed_out"]);
    let mut session = fake.open(Role::Bot(toolbox.clone())).await;
    say(&session, "hi");
    assert_eq!(turn(&mut session).await.len(), 3);
    let (all, ()) = tokio::join!(rest(session), async { toolbox.go.notify_one() });
    assert_eq!(all, [Happening::Gone(None)]);
    assert_eq!(results(&fake, 3)[0]["result"]["isError"], false);
}

// MARK: Ending

#[tokio::test]
async fn a_crash_in_a_turn_ends_the_session_with_the_reason() {
    let half = r#"< {"type": "system", "subtype": "init"}"#;
    let (_fake, mut session) = Fake::bot(&["> hi", half, "! echo 'Out of memory.' >&2; kill -9 $$"]).await;
    say(&session, "hi");
    assert_eq!(next(&mut session).await, Some(Happening::Began));
    let gone = Happening::Gone(Some("Claude Code stopped. It said: Out of memory.".into()));
    assert_eq!(next(&mut session).await, Some(gone));
    assert_eq!(next(&mut session).await, None);
}

#[tokio::test]
async fn an_open_approval_ends_with_the_program() {
    let ask = r#"< {"type": "control_request", "request_id": "a", "request": {"subtype": "can_use_tool", "tool_name": "Bash", "input": {}}}"#;
    let (_fake, mut session) = Fake::bot(&[ask, "! exit 1"]).await;
    assert_eq!(asks(next(&mut session).await).id, "a");
    assert_eq!(next(&mut session).await, Some(Happening::Gone(Some("Claude Code stopped unexpectedly.".into()))));
    assert!(session.commands.send(Command::Interrupt).is_err(), "nobody is there to take it");
}

#[tokio::test]
async fn closing_declines_what_is_open() {
    let (fake, mut session) = Fake::bot(&["allowed"]).await;
    say(&session, "Run touch allowed.txt");
    next(&mut session).await;
    let request = asks(next(&mut session).await).id;
    assert_eq!(answer(&fake.heard(session).await, &request)["response"]["behavior"], "deny");
}

#[tokio::test]
async fn letting_go_of_a_session_ends_the_program_at_once() {
    let (fake, session) = Fake::bot(&["! exec sleep 60"]).await;
    drop(session);
    assert!(!fake.is_running().await);
}

#[tokio::test]
async fn broken_lines_and_chatter_are_skipped() {
    let broken = "< not json\n< {\"type\": \n< \n< 7\n< []\n< {\"type\": \"new\"}\n! printf '\\377\\376\\n'";
    let chatter = "! yes 'a warning' | head -n 100000 >&2";
    let (_fake, mut session) = Fake::bot(&[broken, chatter, "signed_out"]).await;
    say(&session, "hi");
    assert_eq!(turn(&mut session).await.len(), 3);
}

// MARK: Live

/// With the real Claude Code and the user's own sign-in, on their account:
///
///     cargo test -p t3bot-core --features direct --test claude live -- --ignored --nocapture
#[tokio::test]
#[ignore = "uses the real Claude Code"]
async fn live() {
    let claude = Claude::new(None).unwrap();
    let found = claude.check().await.unwrap();
    println!("{}, {} models", found.name, found.models.len());
    let model = BrainModel::preferred(&found.models, None).unwrap();
    assert_eq!(model.slug, "claude-sonnet-5-5");
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().canonicalize().unwrap();
    let opening = |role: Role, conversation: &str, is_resuming| {
        let (conversation, model) = (conversation.into(), model.clone());
        Opening { conversation, is_resuming, folder: path.clone(), model, role }
    };
    let words = |all: &[Happening]| -> String {
        println!("{all:?}");
        assert_eq!(all.last(), Some(&DONE));
        all.iter()
            .filter_map(|it| if let Happening::Text { piece, .. } = it { Some(piece.to_lowercase()) } else { None })
            .collect()
    };
    let (work, talk) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
    let forget = Transcripts(vec![work.clone(), talk.clone()]);

    let mut session = claude.open(opening(Role::Work(Permission::Ask), &work, false)).await.unwrap();
    say(&session, "Say only: ready");
    assert!(words(&turn(&mut session).await).contains("ready"));

    for (answer, file) in [(Reply::Decline, "declined.txt"), (Reply::Allow, "allowed.txt")] {
        say(&session, &format!("Run exactly this with Bash, once: touch {file} . If it's refused, don't try again."));
        assert_eq!(next(&mut session).await, Some(Happening::Began));
        let request = until_asked(&mut session).await;
        println!("{request:?}");
        let is_allowed = answer == Reply::Allow;
        reply(&session, &request.id, answer);
        words(&turn(&mut session).await);
        assert_eq!(path.join(file).exists(), is_allowed, "{file}");
    }

    say(&session, "Use AskUserQuestion to ask me: tea or coffee? Then say what I chose in one word.");
    let request = until_asked(&mut session).await;
    assert!(matches!(request.ask, Ask::Questions(_)), "{request:?}");
    reply(&session, &request.id, Reply::Answers(BTreeMap::from([("1".into(), vec!["Coffee".into()])])));
    assert!(words(&turn(&mut session).await).contains("coffee"));

    say(&session, "Count from 1 to 300 in words.");
    while !matches!(next(&mut session).await, Some(Happening::Text { .. })) {}
    session.commands.send(Command::Interrupt).unwrap();
    assert_eq!(turn(&mut session).await.pop(), Some(Happening::Finished(Ending::Interrupted)));
    assert_eq!(rest(session).await.pop(), Some(Happening::Gone(None)));

    let mut session = claude.open(opening(Role::Work(Permission::Ask), &work, true)).await.unwrap();
    say(&session, "Which drink did I choose? One word.");
    assert!(words(&turn(&mut session).await).contains("coffee"));
    rest(session).await;

    let toolbox = Arc::new(Toolbox::default());
    let mut session = claude.open(opening(Role::Bot(toolbox.clone()), &talk, false)).await.unwrap();
    say(&session, "Call the list_threads tool and tell me the name of the thread.");
    assert!(words(&turn(&mut session).await).contains("giraffe"));
    assert_eq!(toolbox.called.lock().unwrap().len(), 1);
    rest(session).await;

    let missing = claude.open(opening(bot(), &Uuid::new_v4().to_string(), true)).await.map(drop);
    assert!(matches!(missing, Err(Error::MissingThread(_))), "{missing:?}");
    drop(forget);
}

async fn until_asked(session: &mut Session) -> Request {
    loop {
        match next(session).await.unwrap() {
            Happening::Asks(request) => return request,
            happening => assert!(!matches!(happening, Happening::Finished(_) | Happening::Gone(_)), "{happening:?}"),
        }
    }
}

/// Deletes the conversations of a live run, also when it fails.
struct Transcripts(Vec<String>);

impl Drop for Transcripts {
    fn drop(&mut self) {
        for project in fs::read_dir(place::home().join(".claude/projects")).into_iter().flatten().flatten() {
            for conversation in &self.0 {
                let file = project.path().join(conversation);
                if fs::remove_file(file.with_extension("jsonl")).is_ok() {
                    _ = fs::remove_dir_all(file);
                    // These only go when they're empty.
                    _ = fs::remove_dir(project.path().join("memory"));
                    _ = fs::remove_dir(project.path());
                }
            }
        }
    }
}
