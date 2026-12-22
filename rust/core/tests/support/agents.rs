//! What the tests of every command-line agent share.

use std::{
    env,
    process::Command as Program,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::future::{BoxFuture, FutureExt};
use guccibot_core::{
    Error, Result,
    direct::{Command, Ending, Happening, Reply, Request, Session, Tool, Tools},
};
use serde_json::{Value, json};
use tokio::{sync::Notify, time::timeout};

/// Replays recordings. In them, `> ` is what GucciBot says, which it waits for, and `< ` what the agent does.
/// `! ` runs a command, for what can't be recorded.
pub const REPLAY: &str = r#"#!/bin/sh
cd "$(dirname "$0")"
if [ "$2" = login ]; then echo $$ > pid; . ./login; exit; fi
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

/// Variables can't be changed safely in here, so the test runs itself again with them. True the second time.
pub fn is_again(test: &str, variables: &[(&str, &str)]) -> bool {
    if env::var_os("GUCCIBOT_TEST_AGAIN").is_some() {
        return true;
    }
    let mut again = Program::new(env::current_exe().unwrap());
    let output = again.args(["--exact", test]).env("GUCCIBOT_TEST_AGAIN", "1").envs(variables.iter().copied()).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    false
}

/// Has one tool that answers, one that fails and one that waits.
#[derive(Default)]
pub struct Toolbox {
    pub called: Mutex<Vec<(String, Value)>>,
    pub go: Notify,
}

impl Tools for Toolbox {
    fn list(&self) -> Vec<Tool> {
        let tool = |name: &str, is_usual| Tool {
            spec: json!({"name": name, "description": "Lists threads", "inputSchema": {"type": "object"}}),
            is_usual,
        };
        vec![tool("list_threads", true), tool("slow", false)]
    }

    fn call<'a>(&'a self, name: &'a str, arguments: Value) -> BoxFuture<'a, Result<Value>> {
        self.called.lock().unwrap().push((name.into(), arguments));
        async move {
            match name {
                "slow" => self.go.notified().await,
                "broken" => return Err(Error::new("There are no threads.")),
                _ => {}
            }
            Ok(json!({"content": [{"type": "text", "text": "One thread: Purple Giraffe, idle."}], "isError": false}))
        }
        .boxed()
    }
}

pub fn toolbox() -> Arc<dyn Tools> {
    Arc::new(Toolbox::default())
}

pub fn say(session: &Session, text: &str) {
    session.commands.send(Command::Say { text: text.into(), images: vec![] }).unwrap();
}

pub fn reply(session: &Session, request: &str, reply: Reply) {
    session.commands.send(Command::Reply { request: request.into(), reply }).unwrap();
}

pub async fn next(session: &mut Session) -> Option<Happening> {
    timeout(Duration::from_secs(60), session.happenings.recv()).await.expect("something to happen")
}

/// Ends the session, and returns what still happened.
pub async fn rest(session: Session) -> Vec<Happening> {
    let mut session = session;
    session.commands = tokio::sync::mpsc::unbounded_channel().0;
    let mut all = vec![];
    while let Some(happening) = next(&mut session).await {
        all.push(happening);
    }
    all
}

/// What happens up to the end of the turn, with the pieces of a message put together.
pub async fn turn(session: &mut Session) -> Vec<Happening> {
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

pub fn message(id: &str, piece: &str) -> Happening {
    Happening::Text { message: id.into(), piece: piece.into() }
}

pub fn asks(happening: Option<Happening>) -> Request {
    let Some(Happening::Asks(request)) = happening else { panic!("{happening:?} instead of a request") };
    request
}

pub const DONE: Happening = Happening::Finished(Ending::Completed);
