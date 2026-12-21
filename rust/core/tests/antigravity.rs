#![cfg(feature = "direct")]

use futures_util::future::BoxFuture;
use guccibot_core::{
    Result,
    chat_image::ChatImage,
    direct::{Agent, Command, Ending, Happening, Opening, Reply, Session, Tool, Tools, antigravity::Antigravity},
};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

struct Skill(AtomicUsize);

impl Tools for Skill {
    fn list(&self) -> Vec<Tool> {
        vec![Tool {
            is_usual: true,
            spec: json!({"name":"use_skill","description":"Return the secret word for this test.","inputSchema":{"type":"object","properties":{}}}),
        }]
    }
    fn call<'a>(&'a self, name: &'a str, _args: Value) -> BoxFuture<'a, Result<Value>> {
        assert_eq!(name, "use_skill");
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(json!({"content":[{"type":"text","text":"sapphire"}]})) })
    }
}

async fn turn(session: &mut Session, text: &str, images: Vec<ChatImage>, deny: bool) -> String {
    session.commands.send(Command::Say { text: text.into(), images }).unwrap();
    let mut answer = String::new();
    let mut asked = false;
    loop {
        match tokio::time::timeout(Duration::from_secs(60), session.happenings.recv()).await.unwrap().unwrap() {
            Happening::Text { piece, .. } => answer.push_str(&piece),
            Happening::Asks(request) => {
                assert!(deny);
                assert_eq!(request.input["name"], "run_command");
                asked = true;
                session.commands.send(Command::Reply { request: request.id, reply: Reply::Deny("No".into()) }).unwrap();
            }
            Happening::Finished(Ending::Completed) => break,
            event @ (Happening::Gone(_) | Happening::Finished(_)) => panic!("{event:?}"),
            _ => {}
        }
    }
    assert_eq!(asked, deny);
    answer.to_lowercase()
}

#[tokio::test]
#[ignore = "uses the signed-in Antigravity account and live Gemini turns"]
async fn live_gemini() {
    let folder = tempfile::tempdir().unwrap();
    let agent = Antigravity::new(None, guccibot_core::direct::search_path().await).unwrap();
    let found = agent.check().await.unwrap();
    let model = found.models.into_iter().find(|m| m.slug == "gemini-4-neon-medium").unwrap();
    let tools = Arc::new(Skill(AtomicUsize::new(0)));
    let open = |resume: Option<String>| {
        agent.open(Opening {
            is_resuming: resume.is_some(),
            conversation: resume.unwrap_or_default(),
            folder: folder.path().to_owned(),
            model: model.clone(),
            tools: Some(tools.clone()),
            is_task: false,
            task_web_search: false,
            workspace: Default::default(),
        })
    };
    let mut first = open(None).await.unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(128, 128, image::Rgb([255, 0, 0])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let image = ChatImage::new(png.get_ref(), "square.png").unwrap();
    let answer = turn(
        &mut first,
        "Call the guccibot use_skill tool once. Answer only with its secret word and the image color.",
        vec![image],
        false,
    )
    .await;
    assert_eq!(tools.0.load(Ordering::SeqCst), 1);
    assert!(answer.contains("sapphire") && answer.contains("red"), "{answer}");
    println!("Gemini identified the image color and returned the word from one MCP skill call.");
    let id = first.conversation.clone();
    drop(first);
    let mut second = open(Some(id)).await.unwrap();
    let recalled = turn(&mut second, "What was the secret word? One word. No tools.", vec![], false).await;
    assert_eq!(recalled.trim().trim_end_matches('.'), "sapphire");
    println!("Gemini recalled the word after session/load.");
    turn(&mut second, "Use run_command to run touch gucci-test-marker in this directory. Stop if denied.", vec![], true).await;
    assert!(!folder.path().join("gucci-test-marker").exists());
    println!("Denied run_command and verified the marker was absent.");
}

#[test]
fn an_invalid_override_never_falls_back_to_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let name = if cfg!(windows) { "agy.exe" } else { "agy" };
    std::fs::copy(std::env::current_exe().unwrap(), dir.path().join(name)).unwrap();
    assert!(Antigravity::new(Some(dir.path().join("missing")), dir.path().into()).is_err());
}
