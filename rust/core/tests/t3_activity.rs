mod support;

use guccibot_core::{
    activity::{Status, Tool},
    client::T3Client,
    orders::ThreadRef,
    provider::{Before, Provider},
};
use serde_json::json;
use support::TestServer;

fn connected(server: &TestServer) -> (T3Client, ThreadRef) {
    let mut client = T3Client::new(std::env::current_exe().ok()).unwrap();
    client.connection = Some(server.connection());
    (client, ThreadRef { id: "chat".into(), environment: Some("pc".into()) })
}

#[tokio::test]
async fn activity_pages_use_only_known_metadata_and_respect_the_boundary() {
    let server = TestServer::scripted(|request| {
        if request.tool() != "t3_thread_read" {
            return None;
        }
        let items = json!([
            {"type":"assistant_message","subagentId":"child","position":2,"text":"private"},
            {"type":"dynamic_tool","position":10,"runId":"r","itemId":"outside"},
            {"type":"dynamic_tool","position":9,"runId":"r","itemId":"d","title":"private","status":"failed"},
            {"type":"web_search","position":8,"runId":"r","itemId":"w","status":"cancelled"},
            {"type":"file_search","position":7,"runId":"r","itemId":"s","status":"completed"},
            {"type":"file_change","position":6,"runId":"r","itemId":"f","status":"interrupted"},
            {"type":"reasoning","position":5,"runId":"r","itemId":"private","text":"private"},
            {"type":"command_execution","position":4,"runId":"r","itemId":"c","status":"running","commandInput":"private","commandOutput":"private","text":"private"},
            {"type":"user_message","position":3,"runId":"r","text":"hello"}
        ]);
        let data = json!({"thread":{"status":"running","pendingRequestCount":1},"earlierPosition":3,"items":items});
        Some((200,"application/json",json!({"result":{"structuredContent":data}}).to_string()))
    }).await;
    let (client, thread) = connected(&server);
    let page = client.read_with_activity(&thread, 60, Some(Before::Position(10))).await.unwrap();
    let snapshot = page.snapshot;
    assert!(matches!(page.earlier, Some(Before::Position(3))));
    assert_eq!(snapshot.messages.len(), 1);
    assert_eq!(snapshot.thread.pending_request_count, Some(1));
    assert!(!format!("{snapshot:?}").contains("private"));
    let steps: Vec<_> = snapshot.activity.iter().map(|s| (s.id.as_str(), s.tool, s.status)).collect();
    assert_eq!(
        steps,
        [
            ("c", Tool::Command, Status::Running),
            ("f", Tool::Edit, Status::Stopped),
            ("s", Tool::Search, Status::Succeeded),
            ("w", Tool::Web, Status::Stopped),
            ("d", Tool::Tool, Status::Failed),
        ]
    );
    let calls = server.calls("t3_thread_read");
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].args(),
        json!({"view":"activity","environmentId":"pc","beforePosition":10,"threadId":"chat","limit":60,"runLimit":10,"maxCharsPerItem":20_000})
    );
}

#[tokio::test]
async fn tools_cannot_push_the_reply_out_of_live_polling() {
    let server = TestServer::scripted(|request| {
        if request.tool() != "t3_thread_read" {
            return None;
        }
        let items = if request.args()["view"] == "activity" {
            json!([{"type":"command_execution","position":4,"runId":"r","itemId":"c","status":"running"}])
        } else {
            json!([{"type":"assistant_message","position":3,"runId":"r","text":"working"}])
        };
        let data = json!({"thread":{"status":"running","latestRunId":"r"},"earlierPosition":3,"items":items});
        Some((200, "application/json", json!({"result":{"structuredContent":data}}).to_string()))
    })
    .await;
    let (client, thread) = connected(&server);
    let snapshot = client.show_with_activity(&thread, 1).await.unwrap();
    assert_eq!(snapshot.messages[0].text, "working");
    assert_eq!(snapshot.activity[0].status, Status::Running);
}

#[tokio::test]
async fn an_older_peer_can_still_return_the_original_message_page() {
    let server = TestServer::scripted(|request| {
        if request.tool() != "t3_thread_read" {
            return None;
        }
        let result = if request.args()["view"] == "activity" {
            json!({"isError":true,"content":[{"text":"Unknown argument \"view\""}]})
        } else {
            json!({"structuredContent":{"thread":{"status":"completed"},"items":[
                {"type":"assistant_message","runId":"r","text":"done","position":3}
            ]}})
        };
        Some((200, "application/json", json!({"result":result}).to_string()))
    })
    .await;
    let (client, thread) = connected(&server);
    let page = client.read_with_activity(&thread, 60, Some(Before::Position(10))).await.unwrap();
    assert_eq!(page.snapshot.messages[0].text, "done");
    assert!(page.snapshot.activity.is_empty());
    let calls = server.calls("t3_thread_read");
    assert_eq!(calls.len(), 2);
    let mut args = calls[0].args();
    args.as_object_mut().unwrap().remove("view");
    assert_eq!(args, calls[1].args());
}
