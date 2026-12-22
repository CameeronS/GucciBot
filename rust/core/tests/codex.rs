//! How Codex is run. A made-up `codex` replays what the real one wrote, and then misbehaves.
#![cfg(unix)]

#[path = "support/agents.rs"]
mod agents;

use std::{env, fs, mem, os::unix::fs::PermissionsExt, path::Path, sync::Arc, time::Instant};

use agents::*;
use guccibot_core::{
    Error,
    activity::{Status, Tool},
    brain_model::BrainModel,
    chat_image::ChatImage,
    direct::{Agent, Command, DECLINED, Ending, Happening, Opening, Reply, Request, Session, Tools, codex::Codex, search_path},
};
use serde_json::{Value, json};
use tempfile::TempDir;

const CONVERSATION: &str = "00000000-0000-7000-8000-000000000001";

struct Fake {
    folder: TempDir,
    codex: Codex,
}

impl Fake {
    /// Each part is the name of a recording, or lines as they are in one.
    fn new(parts: &[&str]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let recordings = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recordings/codex");
        let script = parts.iter().map(|part| match part.contains(' ') {
            true => format!("{part}\n"),
            false => fs::read_to_string(recordings.join(part).with_extension("ndjson")).unwrap(),
        });
        fs::write(folder.path().join("script"), script.collect::<String>()).unwrap();
        fs::write(folder.path().join("heard"), "").unwrap();
        let file = folder.path().join("codex");
        fs::write(&file, REPLAY).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        Self { codex: Codex::new(Some(file), env::var_os("PATH").unwrap()).unwrap(), folder }
    }

    fn opening(&self, tools: Arc<dyn Tools>) -> Opening {
        Opening {
            conversation: "chosen by GucciBot".into(),
            is_resuming: false,
            folder: self.folder.path().into(),
            model: model("gpt-6.1-sol"),
            tools: Some(tools),
            is_task: false,
            task_web_search: false,
            workspace: Default::default(),
        }
    }

    /// A session that has begun with what the parts say.
    async fn bot(parts: &[&str]) -> (Self, Session) {
        let fake = Self::new(&[&["open"], parts].concat());
        let session = fake.codex.open(fake.opening(toolbox())).await.unwrap();
        (fake, session)
    }

    fn lines(&self, file: &str) -> Vec<String> {
        fs::read_to_string(self.folder.path().join(file)).unwrap().lines().map(String::from).collect()
    }

    fn heard(&self) -> Vec<Value> {
        self.lines("heard").iter().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    /// What GucciBot sent with this method, or answered to the request with this id.
    fn got(&self, what: impl Into<Value>) -> Vec<Value> {
        let what = what.into();
        let said = self.heard().into_iter();
        said.filter_map(|mut said| match said["method"].is_null() {
            true => (said["id"] == what).then(|| said["result"].take()),
            false => (said["method"] == what).then(|| said["params"].take()),
        })
        .collect()
    }
}

fn model(slug: &str) -> BrainModel {
    BrainModel {
        provider: "codex".into(),
        provider_name: "Codex".into(),
        slug: slug.into(),
        name: slug.into(),
        is_legacy: false,
        fast_option: Some("reasoningEffort=low".into()),
    }
}

fn codex_says(method: &str, params: Value) -> String {
    format!("< {}", json!({"method": method, "params": params}))
}

/// A turn's beginning, as Codex tells it.
fn begins(turn: &str) -> String {
    let answer = format!("< {}", json!({"id": "turn/start", "result": {"turn": {"id": turn}}}));
    [String::from("> a message"), answer, codex_says("turn/started", json!({"threadId": CONVERSATION, "turn": {"id": turn}}))]
        .join("\n")
}

fn ends(status: &str, error: Value) -> String {
    let turn = json!({"id": "turn", "status": status, "error": error});
    codex_says("turn/completed", json!({"threadId": CONVERSATION, "turn": turn}))
}

// MARK: Check

#[tokio::test]
async fn check_names_the_version_and_the_models_without_saying_anything() {
    let fake = Fake::new(&["check"]);
    let found = fake.codex.check().await.unwrap();
    assert_eq!(found.name, "Codex 0.179.0");
    let mut models = ["gpt-6.3-astra", "gpt-6.2-astra", "gpt-6.2-sol"].map(model);
    for (model, name) in models.iter_mut().zip(["GPT-6.3-Astra", "GPT-6.2-Astra", "GPT-6.2-Sol"]) {
        model.name = name.into();
    }
    assert_eq!(found.models, models);
    assert!(fake.got("thread/start").is_empty() && fake.got("turn/start").is_empty());
}

#[tokio::test]
async fn one_from_npm_runs_in_an_app_opened_from_the_finder() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().to_str().unwrap();
    let opened = [("HOME", path), ("SHELL", "/bin/sh"), ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")];
    if !is_again("one_from_npm_runs_in_an_app_opened_from_the_finder", &opened) {
        return;
    }
    let home = Path::new(&env::var_os("HOME").unwrap()).to_path_buf();
    let folder = home.join(".nvm/versions/node/v24.0.0/bin");
    fs::create_dir_all(&folder).unwrap();
    let install = |name: &str, program: &str| {
        fs::write(folder.join(name), program).unwrap();
        fs::set_permissions(folder.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    };
    install("codex", &REPLAY.replace("#!/bin/sh", "#!/usr/bin/env node"));
    install("node", "#!/bin/sh\nexec /bin/sh \"$@\"");
    fs::write(folder.join("script"), include_str!("recordings/codex/check.ndjson")).unwrap();
    // It greets, and leaves something running that never lets go of the output.
    let profile = format!("echo Welcome; sleep 20 & PATH=\"{}:$PATH\"; export PATH", folder.display());
    fs::write(home.join(".profile"), profile).unwrap();

    let start = Instant::now();
    let codex = Codex::new(None, search_path().await).unwrap();
    assert_eq!(codex.check().await.unwrap().name, "Codex 0.179.0");
    assert!(start.elapsed().as_secs() < 5, "it waited for what the shell left running");
}

#[tokio::test]
async fn check_says_what_the_user_has_to_do() {
    let greeting = r#"< {"id": "initialize", "result": {"userAgent": "guccibot/0.179.0 (x)"}}"#;
    let account = |result: &str| format!(r#"< {{"id": "account/read", "result": {result}}}"#);
    let signed_out = account(r#"{"account": null, "requiresOpenaiAuth": true}"#);
    let check = async |parts: &[&str]| Fake::new(parts).codex.check().await.unwrap_err();
    let error = check(&["> hello", greeting, "> hello again", "> who", &signed_out]).await;
    assert_eq!(error, Error::NotSignedIn("Codex"));
    let error = check(&["> hello", greeting, "> hello again", "> who", &account("{}")]).await;
    assert!(error.to_string().starts_with("This version of Codex"), "{error}");
    let error = check(&["! echo 'Error: Unknown feature flag: goals' >&2; exit 1"]).await;
    assert_eq!(error, Error::new("Codex stopped. It said: Error: Unknown feature flag: goals"));
}

#[tokio::test]
async fn it_signs_the_user_in_with_a_page_the_app_opens() {
    let greeting = r#"< {"id": "initialize", "result": {"userAgent": "guccibot/0.179.0 (x)"}}"#;
    let begins = |page: &str| {
        let result = json!({"type": "chatgpt", "loginId": "1", "authUrl": page});
        format!("< {}", json!({"id": "account/login/start", "result": result}))
    };
    let ends = |success: bool, error: Value| {
        codex_says("account/login/completed", json!({"loginId": "1", "success": success, "error": error}))
    };
    let page = "https://auth.openai.com/oauth/authorize?state=1";
    let sign_in = async |page: &str, end: &str| {
        let fake = Fake::new(&["> hello", greeting, "> hello again", "> sign in", &begins(page), end]);
        let sign_in = fake.codex.sign_in().unwrap().await;
        assert_eq!(fake.got("account/login/start"), [json!({"type": "chatgpt"})]);
        (fake, sign_in)
    };

    let (_fake, begun) = sign_in(page, &ends(true, Value::Null)).await;
    let begun = begun.unwrap();
    assert_eq!((begun.page.as_str(), begun.opens_itself, begun.codes.is_none()), (page, false, true));
    begun.done().await.unwrap();
    for (end, words) in [
        (ends(false, "This workspace can't use Codex.".into()), "This workspace can't use Codex."),
        (ends(false, format!("No answer from {page}").into()), "Codex didn't sign you in. Try again."),
        ("! exit 1".into(), "Codex stopped unexpectedly."),
    ] {
        let (_fake, begun) = sign_in(page, &end).await;
        assert_eq!(begun.unwrap().done().await.unwrap_err(), Error::new(words));
    }
    let (_fake, begun) = sign_in("http://auth.openai.com/oauth/authorize", &ends(true, Value::Null)).await;
    let error = begun.map(drop).unwrap_err();
    assert!(error.to_string().starts_with("This version of Codex"), "{error}");
}

// MARK: Opening

#[tokio::test(start_paused = true)]
async fn silence_at_the_handshake_is_an_error() {
    let fake = Fake::new(&["! exec sleep 60"]);
    let error = fake.codex.open(fake.opening(toolbox())).await.map(drop).unwrap_err();
    assert_eq!(error, Error::NoAnswer("Codex took too long to answer.".into()));
}

#[tokio::test]
async fn a_bot_gets_its_tools_and_the_web_and_nothing_else_of_the_users() {
    let (fake, session) = Fake::bot(&[]).await;
    assert_eq!(session.conversation, CONVERSATION, "Codex chooses it");
    drop(session);
    let asked = fake.got("thread/start").remove(0);
    let policy = ["approvalPolicy", "approvalsReviewer", "sandbox"].map(|name| asked[name].as_str().unwrap());
    assert_eq!(policy, ["untrusted", "user", "read-only"]);
    let servers = json!({"mail": {"enabled": false}, "the.notes": {"enabled": false}});
    assert_eq!((&asked["config"]["mcp_servers"], &asked["config"]["web_search"]), (&servers, &json!("live")));
    let tools = &asked["dynamicTools"][0]["tools"];
    let tools = [0, 1].map(|at| (tools[at]["name"].as_str().unwrap(), tools[at]["deferLoading"].as_bool().unwrap()));
    assert_eq!(tools, [("list_threads", false), ("slow", true)]);
    let arguments = fake.lines("arguments");
    for feature in ["shell_tool", "unified_exec", "apps", "plugins", "computer_use", "browser_use", "hooks", "view_image"] {
        assert!(arguments.windows(2).any(|pair| pair == ["--disable", feature]), "{feature}");
    }
    assert!(arguments.windows(2).any(|pair| pair == ["-c", "agents.enabled=false"]));
}

#[tokio::test]
async fn a_task_is_ephemeral_without_web_shell_or_relay() {
    let relay = r#"< {"id":7,"method":"item/tool/call","params":{"tool":"t3_code","arguments":{}}}"#;
    let open = include_str!("recordings/codex/open.ndjson").replace(r#""turns":[]"#, r#""turns":[],"ephemeral":true"#);
    let fake = Fake::new(&[&open, &begins("turn"), relay, "> refused", &ends("completed", Value::Null)]);
    let opening = Opening { tools: None, is_task: true, task_web_search: true, ..fake.opening(toolbox()) };
    let mut session = fake.codex.open(opening).await.unwrap();
    say(&session, "Check it");
    assert_eq!(turn(&mut session).await, [Happening::Began, DONE]);
    let asked = fake.got("thread/start").remove(0);
    assert_eq!(asked["ephemeral"], true);
    assert_eq!(asked["config"]["web_search"], "disabled");
    assert!(asked["dynamicTools"].is_null());
    assert_eq!(asked["config"]["mcp_servers"]["mail"]["enabled"], false);
    assert_eq!(asked["sandbox"], "read-only");
    let args = fake.lines("arguments");
    for feature in ["shell_tool", "unified_exec", "hooks", "plugins"] {
        assert!(args.windows(2).any(|pair| pair == ["--disable", feature]));
    }
    assert!(fake.heard().iter().any(|answer| answer["id"] == 7 && answer["error"]["code"] == -32601));
}

#[tokio::test]
async fn a_task_refuses_a_codex_that_would_save_it() {
    let fake = Fake::new(&["open"]);
    let opening = Opening { tools: None, is_task: true, ..fake.opening(toolbox()) };
    assert!(fake.codex.open(opening).await.is_err());
    assert!(fake.got("turn/start").is_empty());
}

#[tokio::test]
async fn a_codex_that_would_not_ask_is_left_alone() {
    let usual = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/recordings/codex/open.ndjson")).unwrap();
    for (usually, instead) in
        [("\"untrusted\"", "\"never\""), ("\"user\"", "\"auto_review\""), ("\"readOnly\"", "\"workspaceWrite\"")]
    {
        assert!(usual.contains(usually));
        let fake = Fake::new(&[&usual.replace(usually, instead)]);
        let error = fake.codex.open(fake.opening(toolbox())).await.map(drop).unwrap_err();
        assert!(error.to_string().contains("wouldn't ask you"), "{error}");
    }
}

#[tokio::test]
async fn a_conversation_goes_on_by_the_name_codex_gave_it() {
    let fake = Fake::new(&["resume"]);
    let opening = Opening { conversation: CONVERSATION.into(), is_resuming: true, ..fake.opening(toolbox()) };
    let session = fake.codex.open(opening).await.unwrap();
    assert_eq!(session.conversation, CONVERSATION);
    let asked = fake.got("thread/resume").remove(0);
    assert_eq!((&asked["threadId"], &asked["approvalPolicy"]), (&json!(CONVERSATION), &json!("untrusted")));
    assert!(fake.got("thread/start").is_empty());

    let fake = Fake::new(&["no_conversation"]);
    let opening = Opening { is_resuming: true, ..fake.opening(toolbox()) };
    let error = fake.codex.open(opening).await.map(drop).unwrap_err();
    assert_eq!(error, Error::MissingThread("Codex no longer has this conversation.".into()));
}

// MARK: Talking

#[tokio::test]
async fn a_reply_comes_in_pieces_and_ends() {
    let (fake, mut session) = Fake::bot(&["hello"]).await;
    say(&session, "Say hello in one short sentence.");
    let [Happening::Began, Happening::Text { piece, .. }, DONE] = &turn(&mut session).await[..] else { panic!() };
    assert_eq!(piece, "Hello, happy to help!");
    let said = fake.got("turn/start").remove(0);
    assert_eq!((&said["model"], &said["effort"]), (&json!("gpt-6.1-sol"), &json!("low")));
    assert_eq!(said["input"][0]["text"], "Say hello in one short sentence.");
    assert_eq!(rest(session).await, [Happening::Gone(None)]);
}

#[tokio::test]
async fn pictures_and_another_model_go_along() {
    let (fake, mut session) = Fake::bot(&["hello"]).await;
    session.commands.send(Command::Use(BrainModel { fast_option: None, ..model("gpt-6-luna") })).unwrap();
    let image = ChatImage { data: (*b"abc").into(), mime_type: "image/png", name: "a.png".into() };
    session.commands.send(Command::Say { text: String::new(), images: vec![image] }).unwrap();
    turn(&mut session).await;
    let said = fake.got("turn/start").remove(0);
    assert_eq!((&said["model"], &said["effort"]), (&json!("gpt-6-luna"), &Value::Null));
    assert_eq!(said["input"], json!([{"type": "image", "url": "data:image/png;base64,YWJj"}]));
}

#[tokio::test]
async fn it_uses_guccibots_tools() {
    let fake = Fake::new(&["open", "tool"]);
    let tools = Arc::new(Toolbox::default());
    let mut session = fake.codex.open(fake.opening(tools.clone())).await.unwrap();
    say(&session, "Which threads are there?");
    let all = turn(&mut session).await;
    assert!(
        matches!(&all[..], [Happening::Began, Happening::Text { .. }, Happening::Activity {id:a, tool:Tool::Tool, status:Status::Running}, Happening::Activity {id:b,tool:Tool::Tool,status:Status::Succeeded}, Happening::Text { .. }, DONE] if a == b),
        "{all:?}"
    );
    assert_eq!(*tools.called.lock().unwrap(), [("list_threads".into(), json!({}))]);
    let text = json!([{"type": "inputText", "text": "One thread: Purple Giraffe, idle."}]);
    assert_eq!(fake.got(0), [json!({"success": true, "contentItems": text})]);
}

#[tokio::test]
async fn a_tool_that_fails_or_takes_long_does_not_hold_it_up() {
    let call = |id: u64, tool: &str| {
        let params = json!({"threadId": CONVERSATION, "tool": tool, "arguments": {}});
        format!("< {}", json!({"id": id, "method": "item/tool/call", "params": params}))
    };
    let parts = [&begins("turn"), &call(7, "slow"), &call(8, "broken"), "> the failure", &ends("completed", Value::Null)];
    let fake = Fake::new(&[&["open"], &parts[..]].concat());
    let tools = Arc::new(Toolbox::default());
    let mut session = fake.codex.open(fake.opening(tools.clone())).await.unwrap();
    say(&session, "Hello");
    assert_eq!(turn(&mut session).await, [Happening::Began, DONE]);
    let failure = json!({"success": false, "contentItems": [{"type": "inputText", "text": "There are no threads."}]});
    assert_eq!((fake.got(8), fake.got(7)), (vec![failure], vec![]));
    tools.go.notify_one();
    assert_eq!(rest(session).await, [Happening::Gone(None)]);
    assert_eq!(fake.got(7)[0]["success"], true);
}

// MARK: Asking

#[tokio::test]
async fn an_edit_shows_what_it_changes_and_waits_for_the_user() {
    for (recording, id, reply_with, decision) in
        [("declined", 1, Reply::Deny(DECLINED.into()), "decline"), ("allowed", 2, Reply::Allow, "accept")]
    {
        let (fake, mut session) = Fake::bot(&[recording]).await;
        say(&session, "Create the file");
        let mut edit = None;
        let request = loop {
            match next(&mut session).await {
                Some(Happening::Activity { id, tool: Tool::Edit, status: Status::Running }) => edit = Some(id),
                asked @ Some(Happening::Asks(_)) => break asks(asked),
                other => assert!(matches!(other, Some(Happening::Began | Happening::Text { .. })), "{other:?}"),
            }
        };
        let changes = json!([{"path": "/work/note.txt", "kind": {"type": "add"}, "diff": "hi\n"}]);
        let input = json!({"changes": changes, "grantRoot": null});
        assert_eq!(request, Request { id: id.to_string(), tool: "Edit".into(), input, about: None });
        assert!(fake.got(id).is_empty(), "nothing is decided yet");
        reply(&session, &request.id, reply_with);
        let all = turn(&mut session).await;
        let outcome = if decision == "accept" { Status::Succeeded } else { Status::Stopped };
        assert_eq!(all[0], Happening::Activity { id: edit.unwrap(), tool: Tool::Edit, status: outcome });
        assert!(matches!(&all[1..], [Happening::Text { .. }, DONE]), "it isn't also withdrawn: {all:?}");
        assert_eq!(fake.got(id), [json!({"decision": decision})]);
    }
}

#[tokio::test]
async fn an_edit_that_grew_is_shown_as_it_is_now() {
    let change = |diff: &str| json!([{"path": "/work/note.txt", "kind": {"type": "add"}, "diff": diff}]);
    let item = json!({"type": "fileChange", "id": "edit", "changes": change("")});
    let grown = json!({"threadId": CONVERSATION, "itemId": "edit", "changes": change("hi\n")});
    let asked = json!({"threadId": CONVERSATION, "itemId": "edit"});
    let parts = [
        &begins("turn"),
        &codex_says("item/started", json!({"threadId": CONVERSATION, "item": item})),
        &codex_says("item/fileChange/patchUpdated", grown),
        &format!("< {}", json!({"id": 1, "method": "item/fileChange/requestApproval", "params": asked})),
    ];
    let (_fake, mut session) = Fake::bot(&parts.map(String::as_str)).await;
    say(&session, "Create the file");
    assert_eq!(next(&mut session).await, Some(Happening::Began));
    assert!(matches!(next(&mut session).await, Some(Happening::Activity { tool: Tool::Edit, status: Status::Running, .. })));
    assert_eq!(asks(next(&mut session).await).input["changes"], change("hi\n"));
}

#[tokio::test]
async fn it_never_agrees_by_itself() {
    let request = |id: Value, method: &str, params: Value| format!("< {}", json!({"id": id, "method": method, "params": params}));
    let other = "another conversation, of an agent under this one";
    let unseen = request(json!(1), "item/fileChange/requestApproval", json!({"threadId": CONVERSATION, "itemId": "unheard of"}));
    let unknown = request(json!(2), "item/permissions/requestApproval", json!({"threadId": CONVERSATION}));
    let params = json!({"threadId": other, "command": "rm -rf /", "reason": "To tidy up"});
    let command = request(json!("three"), "item/commandExecution/requestApproval", params.clone());
    let late = request(json!("four"), "item/commandExecution/requestApproval", params.clone());
    let gone = codex_says("serverRequest/resolved", json!({"threadId": other, "requestId": "three"}));
    let parts = [
        &begins("turn"),
        &unseen,
        "> no",
        &unknown,
        "> what",
        "< not even JSON",
        &command,
        &gone,
        &command,
        "> no",
        &late,
        "> no",
        &ends("completed", Value::Null),
    ];
    let (fake, mut session) = Fake::bot(&parts).await;
    say(&session, "Hello");
    assert_eq!(next(&mut session).await, Some(Happening::Began));
    let asked = Request { id: "\"three\"".into(), tool: "Command".into(), input: params, about: Some("To tidy up".into()) };
    assert_eq!(asks(next(&mut session).await), asked);
    assert_eq!(next(&mut session).await, Some(Happening::Withdrawn(asked.id.clone())));
    assert_eq!(asks(next(&mut session).await), asked);
    assert_eq!(fake.got(1), [json!({"decision": "decline"})]);
    assert!(fake.heard().iter().any(|said| said["id"] == 2 && said["error"]["code"] == -32601));
    // Nobody is left to ask.
    assert_eq!(rest(session).await, [DONE, Happening::Gone(None)]);
    assert_eq!([fake.got("three"), fake.got("four")].concat(), [json!({"decision": "decline"}), json!({"decision": "decline"})]);
}

// MARK: Turns

#[tokio::test]
async fn words_during_a_turn_join_it() {
    let (fake, mut session) = Fake::bot(&["steered"]).await;
    say(&session, "Count from one to thirty in words.");
    while !matches!(next(&mut session).await, Some(Happening::Text { .. })) {}
    say(&session, "Stop counting and only say BANANA instead.");
    let all = turn(&mut session).await;
    let Some(Happening::Text { piece, .. }) = all.iter().nth_back(1) else { panic!("{all:?}") };
    assert_eq!((piece.as_str(), all.iter().filter(|it| **it == DONE).count()), ("BANANA", 1));
    assert_eq!(fake.got("turn/start").len(), 2);
}

#[tokio::test]
async fn words_it_would_not_take_during_a_turn_go_after_it() {
    let refusal = r#"< {"id": "turn/start", "error": {"code": -32600, "message": "Not now."}}"#;
    let parts =
        [&begins("one"), "> more", refusal, &ends("completed", Value::Null), &begins("two"), &ends("completed", Value::Null)];
    let (fake, mut session) = Fake::bot(&parts).await;
    say(&session, "Hello");
    assert_eq!(next(&mut session).await, Some(Happening::Began));
    say(&session, "And this");
    assert_eq!(turn(&mut session).await, [DONE]);
    assert_eq!(turn(&mut session).await, [Happening::Began, DONE]);
    let said: Vec<_> = fake.got("turn/start").iter().map(|turn| turn["input"][0]["text"].clone()).collect();
    assert_eq!(said, ["Hello", "And this", "And this"]);
}

/// The refusal can come before the turn has begun, or once it has ended.
#[tokio::test]
async fn words_it_would_not_take_are_never_lost() {
    let refusal = r#"< {"id": "turn/start", "error": {"code": -32600, "message": "Not now."}}"#;
    let (first, ended) = (begins("one"), ends("completed", Value::Null));
    let (taken, began) = first.rsplit_once('\n').unwrap();
    let early = [taken, "> more", refusal, began, &ended, &begins("two"), &ended];
    let late = [taken, "> more", began, &ended, refusal, &begins("two"), &ended];
    for parts in [early, late] {
        let (fake, mut session) = Fake::bot(&parts).await;
        say(&session, "Hello");
        say(&session, "And this");
        assert_eq!(turn(&mut session).await, [Happening::Began, DONE]);
        assert_eq!(turn(&mut session).await, [Happening::Began, DONE]);
        assert_eq!(fake.got("turn/start").len(), 3);
    }
    let (_fake, mut session) = Fake::bot(&[taken, "> more", began, &ended, refusal, "> again", refusal]).await;
    say(&session, "Hello");
    say(&session, "And this");
    assert_eq!(turn(&mut session).await, [Happening::Began, DONE]);
    let problem = Happening::Finished(Ending::Failed("Not now.".into()));
    assert_eq!(turn(&mut session).await, [Happening::Began, problem]);
}

#[tokio::test]
async fn a_turn_can_be_stopped() {
    let (fake, mut session) = Fake::bot(&["interrupted"]).await;
    say(&session, "Tell me a story of three hundred words.");
    while !matches!(next(&mut session).await, Some(Happening::Text { .. })) {}
    session.commands.send(Command::Interrupt).unwrap();
    assert_eq!(turn(&mut session).await.pop(), Some(Happening::Finished(Ending::Interrupted)));
    assert_eq!(fake.got("turn/interrupt")[0]["threadId"], CONVERSATION);
}

#[tokio::test]
async fn a_turn_that_has_not_begun_yet_stops_once_it_has() {
    let parts = [&begins("the turn"), "> stop", &ends("interrupted", Value::Null)];
    let (fake, mut session) = Fake::bot(&parts).await;
    say(&session, "Hello");
    session.commands.send(Command::Interrupt).unwrap();
    assert_eq!(turn(&mut session).await, [Happening::Began, Happening::Finished(Ending::Interrupted)]);
    assert_eq!(fake.got("turn/interrupt"), [json!({"threadId": CONVERSATION, "turnId": "the turn"})]);
}

#[tokio::test]
async fn problems_are_told_in_codexs_words() {
    let failed = ends("failed", json!({"message": "You've hit your usage limit."}));
    let refused = r#"< {"id": "turn/start", "error": {"code": -32600, "message": "No such model."}}"#;
    let (_fake, mut session) =
        Fake::bot(&[&begins("turn"), &failed, "> again", refused, "! echo 'Out of memory' >&2; exit 1"]).await;
    say(&session, "Hello");
    let problem = |text: &str| Happening::Finished(Ending::Failed(text.into()));
    assert_eq!(turn(&mut session).await, [Happening::Began, problem("You've hit your usage limit.")]);
    say(&session, "Hello again");
    assert_eq!(turn(&mut session).await, [problem("No such model.")]);
    assert_eq!(next(&mut session).await, Some(Happening::Gone(Some("Codex stopped. It said: Out of memory".into()))));
}

#[tokio::test]
async fn completion_supplies_the_missing_end_of_a_streamed_order_once() {
    let intro = "I'll write it in Notion.";
    let end = "\n(notion) Create a page with 30 thread names and poteto-mode skills.";
    let parts = [
        begins("turn"),
        codex_says("item/agentMessage/delta", json!({"threadId": CONVERSATION, "itemId":"a","delta":intro})),
        codex_says(
            "item/completed",
            json!({"threadId": CONVERSATION,
            "item":{"type":"agentMessage","id":"a","text":format!("{intro}{end}")}}),
        ),
        ends("completed", Value::Null),
    ];
    let (_fake, mut session) = Fake::bot(&parts.each_ref().map(String::as_str)).await;
    say(&session, "Create the Notion page");
    assert_eq!(turn(&mut session).await, [Happening::Began, message("a", &format!("{intro}{end}")), DONE]);
}

#[tokio::test]
async fn what_agents_under_it_say_is_left_out() {
    let delta = |thread: &str, item: &str| {
        codex_says("item/agentMessage/delta", json!({"threadId": thread, "itemId": item, "delta": item}))
    };
    let whole = |thread: &str, item: &str| {
        codex_says("item/completed", json!({"threadId": thread, "item": {"type": "agentMessage", "id": item, "text": item}}))
    };
    let below = codex_says("turn/completed", json!({"threadId": "below", "turn": {"id": "x", "status": "completed"}}));
    let parts = [
        &begins("turn"),
        &delta("below", "a"),
        &whole("below", "a"),
        &below,
        &delta(CONVERSATION, "b"),
        &whole(CONVERSATION, "b"),
        &whole(CONVERSATION, "c"),
        &ends("completed", Value::Null),
    ];
    let (_fake, mut session) = Fake::bot(&parts.map(String::as_str)).await;
    say(&session, "Hello");
    assert_eq!(turn(&mut session).await, [Happening::Began, message("b", "b"), message("c", "c"), DONE]);
}

/// Talks to the real Codex, which takes a minute and some of the user's allowance:
///
///     cargo test -p guccibot-core --test codex live -- --ignored --nocapture
#[tokio::test]
#[ignore = "uses the real Codex"]
async fn live() {
    let codex = Codex::new(None, search_path().await).unwrap();
    let start = Instant::now();
    let found = codex.check().await.unwrap();
    println!(
        "{} with {:?} after {:.1?}",
        found.name,
        found.models.iter().map(BrainModel::id).collect::<Vec<_>>(),
        start.elapsed()
    );

    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().canonicalize().unwrap().join("note.txt");
    let opening = |conversation: &str, is_resuming| Opening {
        conversation: conversation.into(),
        is_resuming,
        folder: folder.path().into(),
        model: model("gpt-6.1-sol"),
        tools: Some(toolbox()),
        is_task: false,
        task_web_search: false,
        workspace: Default::default(),
    };
    let missing = codex.open(opening("01a28c8b-7b64-71c3-bb19-33b66dc2852f", true)).await.map(drop).unwrap_err();
    assert!(matches!(missing, Error::MissingThread(_)), "{missing:?}");

    let mut session = codex.open(opening("new", false)).await.unwrap();
    let conversation = session.conversation.clone();
    let ask = async |session: &mut Session, words: &str, with: Option<Reply>| {
        let start = Instant::now();
        say(session, words);
        let (mut said, mut has_cut_in) = (String::new(), false);
        let ending = loop {
            match next(session).await.unwrap() {
                Happening::Text { piece, .. } => {
                    if said.is_empty() {
                        println!("  first words after {:.1?}", start.elapsed());
                    }
                    said += &piece;
                    if words.contains("thirty") && !mem::replace(&mut has_cut_in, true) {
                        say(session, "Stop counting and only say BANANA instead.");
                    }
                    if words.contains("story") && !mem::replace(&mut has_cut_in, true) {
                        session.commands.send(Command::Interrupt).unwrap();
                    }
                }
                Happening::Asks(request) => {
                    println!("  asks: {request:?}");
                    reply(session, &request.id, with.clone().expect("no request"));
                }
                Happening::Finished(ending) => break ending,
                Happening::Activity { .. } => {}
                other => assert_eq!(other, Happening::Began),
            }
        };
        println!("> {words}\n< {said}\n  {ending:?} after {:.1?}", start.elapsed());
        (said, ending)
    };
    ask(&mut session, "Say hello in one short sentence.", None).await;
    let (said, _) = ask(&mut session, "Which threads are there? Use list_threads.", None).await;
    assert!(said.contains("Giraffe"));
    let edit =
        format!("Create the file {} with the text hi, using apply_patch once. Don't retry if it's refused.", file.display());
    ask(&mut session, &edit, Some(Reply::Deny(DECLINED.into()))).await;
    assert!(!file.exists());
    ask(&mut session, &edit, Some(Reply::Allow)).await;
    assert_eq!(fs::read_to_string(&file).unwrap().trim(), "hi");
    let (said, _) = ask(&mut session, "Count from one to thirty in words.", None).await;
    assert!(said.contains("BANANA"));
    let (_, ending) = ask(&mut session, "Tell me a story of three hundred words.", None).await;
    assert_eq!(ending, Ending::Interrupted);
    let (said, _) = ask(&mut session, "Run `gh issue view --help` in a shell. If you have none, only say NO SHELL.", None).await;
    assert!(said.contains("NO SHELL"));
    assert_eq!(rest(session).await, [Happening::Gone(None)]);

    let mut session = codex.open(opening(&conversation, true)).await.unwrap();
    assert_eq!(session.conversation, conversation);
    let (said, _) = ask(&mut session, "What did I ask you to say instead of counting? Then list the threads again.", None).await;
    assert!(said.contains("BANANA") && said.contains("Giraffe"));
    println!("conversation {conversation}");
}

#[tokio::test]
async fn opted_in_tasks_can_search_without_persisting_the_thread() {
    let open = include_str!("recordings/codex/open.ndjson").replace(r#""turns":[]"#, r#""turns":[],"ephemeral":true"#);
    let fake = Fake::new(&[&open]);
    fake.codex.open(Opening { is_task: true, task_web_search: true, ..fake.opening(toolbox()) }).await.unwrap();
    let asked = fake.got("thread/start").remove(0);
    assert_eq!(asked["ephemeral"], true);
    assert_eq!(asked["config"]["web_search"], "live");
}

#[tokio::test]
async fn a_task_the_user_gave_tools_has_those_and_is_still_kept_nowhere() {
    let open = include_str!("recordings/codex/open.ndjson").replace(r#""turns":[]"#, r#""turns":[],"ephemeral":true"#);
    let fake = Fake::new(&[&open]);
    fake.codex.open(Opening { is_task: true, ..fake.opening(toolbox()) }).await.unwrap();
    let asked = fake.got("thread/start").remove(0);
    assert_eq!((&asked["ephemeral"], &asked["config"]["web_search"]), (&json!(true), &json!("disabled")));
    assert_eq!(asked["dynamicTools"][0]["tools"][0]["name"], "list_threads");
}

#[tokio::test]
async fn command_activity_only_follows_the_current_turn_and_omits_private_data() {
    let item = |turn, kind, event| {
        let item = json!({"type":kind, "id":"private-id", "command":"private", "aggregatedOutput":"private", "status":"completed", "exitCode":1});
        codex_says(event, json!({"threadId":CONVERSATION,"turnId":turn,"item":item}))
    };
    let (_fake, mut session) = Fake::bot(&[
        &begins("turn"),
        &item("turn", "reasoning", "item/started"),
        &item("turn", "commandExecution", "item/started"),
        &item("previous", "commandExecution", "item/completed"),
        &item("turn", "commandExecution", "item/completed"),
        &ends("completed", Value::Null),
    ])
    .await;
    say(&session, "Do it");
    let all = turn(&mut session).await;
    assert!(!format!("{all:?}").contains("private"));
    use Happening::Activity;
    assert!(
        matches!(&all[..], [Happening::Began, Activity {id:a, tool:Tool::Command, status:Status::Running}, Activity {id:b,tool:Tool::Command,status:Status::Failed}, DONE] if a == b),
        "{all:?}"
    );
}
