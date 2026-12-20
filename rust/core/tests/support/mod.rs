//! Stands in for T3 Code, including the signed upload step. Every test gets its own.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use guccibot_core::{chat_image::ChatImage, connection::T3Connection};
use serde_json::{Value, json};
use url::Url;

#[derive(Debug, Clone)]
pub struct Request {
    /// Path and query.
    pub target: String,
    pub body: Bytes,
    pub token: Option<String>,
    pub content_type: Option<String>,
    pub session: Option<String>,
}

impl Request {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }
    /// The MCP method, such as `initialize`.
    pub fn method(&self) -> String {
        self.json()["method"].as_str().unwrap_or_default().into()
    }
    /// The tool called, or nothing for any other request.
    pub fn tool(&self) -> String {
        self.json()["params"]["name"].as_str().unwrap_or_default().into()
    }
    pub fn args(&self) -> Value {
        self.json()["params"]["arguments"].clone()
    }
}

/// Answers a tool call in place of the usual answer: HTTP status, content type and body.
type Script = Box<dyn Fn(&Request) -> Option<(u16, &'static str, String)> + Send + Sync>;

struct Shared {
    log: Mutex<Vec<Request>>,
    script: Option<Script>,
}

pub struct TestServer {
    pub origin: Url,
    shared: Arc<Shared>,
}

impl TestServer {
    pub async fn start() -> Self {
        Self::build(None).await
    }

    /// `script` sees every request first, and may answer it.
    pub async fn scripted(script: impl Fn(&Request) -> Option<(u16, &'static str, String)> + Send + Sync + 'static) -> Self {
        Self::build(Some(Box::new(script))).await
    }

    async fn build(script: Option<Script>) -> Self {
        let shared = Arc::new(Shared { log: Mutex::default(), script });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let app = Router::new().fallback(answer).with_state(shared.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { origin, shared }
    }

    pub fn connection(&self) -> T3Connection {
        T3Connection::new(&self.origin, "test")
    }

    pub fn requests(&self) -> Vec<Request> {
        self.shared.log.lock().unwrap().clone()
    }

    pub fn calls(&self, tool: &str) -> Vec<Request> {
        self.requests().into_iter().filter(|call| call.tool() == tool).collect()
    }

    /// Every message sent to a thread, with or without images.
    pub fn sends(&self) -> Vec<Request> {
        self.requests().into_iter().filter(|call| call.tool().starts_with("t3_thread_send")).collect()
    }
}

async fn answer(State(shared): State<Arc<Shared>>, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let text = |name: &str| headers.get(name).and_then(|value| value.to_str().ok()).map(String::from);
    let call = Request {
        target: uri.to_string(),
        body,
        token: text("authorization"),
        content_type: text("content-type"),
        session: text("mcp-session-id"),
    };
    shared.log.lock().unwrap().push(call.clone());
    let reply = |status: u16, kind: &'static str, body: String| {
        let headers = [(header::CONTENT_TYPE.as_str(), kind), ("mcp-session-id", "test")];
        (StatusCode::from_u16(status).unwrap(), headers, body).into_response()
    };
    if let Some((status, kind, body)) = shared.script.as_ref().and_then(|script| script(&call)) {
        return reply(status, kind, body);
    }

    let (tool, args) = (call.tool(), call.args());
    let mut status = 200;
    let output = match tool.as_str() {
        "t3_attachment_prepare_upload" => {
            let id = args["upload"]["name"].as_str().unwrap_or("unknown");
            json!({"attachmentId": id, "relativeUrl": format!("/upload/{id}?signed=true")})
        }
        "t3_thread_send" | "t3_thread_send_attachments" => json!({"threadId": "chat", "runId": "turn"}),
        "t3_thread_read" => {
            let log = shared.log.lock().unwrap();
            let last = log.iter().rev().find(|call| call.tool().starts_with("t3_thread_send"));
            let said = last.map(|call| json!({"type": "user_message", "runId": "turn", "text": call.args()["message"]}));
            let mut items: Vec<Value> = said.into_iter().collect();
            items.push(json!({"type": "assistant_message", "runId": "turn", "text": "Received."}));
            json!({"thread": {"status": "completed", "latestRunId": "turn"}, "items": items})
        }
        _ => {
            if uri.path() == "/upload/fail.png" {
                status = 400;
            }
            json!({})
        }
    };
    let result = match args["threadId"].as_str() {
        Some("unavailable") => json!({
            "structuredContent": {"code": "unavailable"}, "isError": true,
            "content": [{"text": "The thread is unavailable."}],
        }),
        Some(id) if id.starts_with("gone") => {
            // What T3 Code really answers for a thread id it doesn't know.
            let failure = json!({
                "_tag": "OrchestratorMcpFailure", "code": "thread_not_found",
                "message": format!("Thread {id} is no longer available."),
            });
            json!({"content": [{"type": "text", "text": failure.to_string()}], "isError": true})
        }
        Some("offline") => {
            status = 503;
            json!({})
        }
        Some("signed-out") => {
            status = 401;
            json!({})
        }
        _ => json!({"structuredContent": output}),
    };
    reply(status, "application/json", json!({"result": result}).to_string())
}

/// A picture of one pixel.
pub fn image(name: &str) -> ChatImage {
    use base64::Engine;
    let data = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    ChatImage::new(&base64::engine::general_purpose::STANDARD.decode(data).unwrap(), name).unwrap()
}
