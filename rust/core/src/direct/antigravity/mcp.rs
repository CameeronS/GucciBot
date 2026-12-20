use std::{convert::Infallible, sync::Arc};

use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Bytes, Incoming},
    header::{AUTHORIZATION, CONTENT_TYPE, ORIGIN},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::{
    net::TcpListener,
    task::{JoinHandle, JoinSet},
};
use uuid::Uuid;

use super::super::Tools;
use crate::{Error, Result};

pub(super) struct Guard(JoinHandle<()>);

impl Drop for Guard {
    fn drop(&mut self) {
        // Dropping the listener task's JoinSet also cancels open connections and outstanding calls.
        self.0.abort();
    }
}

pub(super) async fn serve(tools: Arc<dyn Tools>) -> Result<(Value, Guard)> {
    let failed = |error| Error::new(format!("Couldn't start GucciBot's tool server: {error}"));
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(failed)?;
    let address = listener.local_addr().map_err(failed)?;
    let credential = format!("Bearer {}", Uuid::new_v4());
    let server = json!({
        "name": "guccibot", "type": "http", "url": format!("http://{address}/mcp"),
        "headers": [{"name": "Authorization", "value": credential}],
    });
    let task = tokio::spawn(async move {
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                _ = connections.join_next(), if !connections.is_empty() => {}
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else { break };
                    let tools = tools.clone();
                    let credential = credential.clone();
                    connections.spawn(async move {
                        let service = service_fn(|request| async {
                            Ok::<_, Infallible>(respond(request, &credential, &*tools).await)
                        });
                        _ = http1::Builder::new().serve_connection(TokioIo::new(stream), service).await;
                    });
                }
            }
        }
    });
    Ok((server, Guard(task)))
}

async fn respond(request: Request<Incoming>, credential: &str, tools: &dyn Tools) -> Response<Full<Bytes>> {
    let empty = |status| Response::builder().status(status).body(Full::default()).unwrap();
    if request.uri().path() != "/mcp" {
        return empty(StatusCode::NOT_FOUND);
    }
    let headers = request.headers();
    if headers.contains_key(ORIGIN) || !headers.get(AUTHORIZATION).is_some_and(|value| value == credential) {
        return empty(StatusCode::FORBIDDEN);
    }
    if request.method() != Method::POST {
        return Response::builder().status(StatusCode::METHOD_NOT_ALLOWED).header("allow", "POST").body(Full::default()).unwrap();
    }
    let Ok(body) = Limited::new(request.into_body(), 16 * 1024 * 1024).collect().await else {
        return empty(StatusCode::PAYLOAD_TOO_LARGE);
    };
    let Ok(message) = serde_json::from_slice::<Value>(&body.to_bytes()) else {
        return empty(StatusCode::BAD_REQUEST);
    };
    if message["jsonrpc"] != "2.0" || !message["method"].is_string() {
        return empty(StatusCode::BAD_REQUEST);
    }
    if message["id"].is_null() {
        return empty(StatusCode::ACCEPTED);
    }
    let reply =
        if message["method"] == "tools/call" && !tools.list().iter().any(|tool| tool.spec["name"] == message["params"]["name"]) {
            json!({"jsonrpc": "2.0", "id": message["id"], "error": {"code": -32602, "message": "Unknown tool"}})
        } else {
            super::super::serve(tools, message, |t| t.spec).await
        };
    Response::builder().header(CONTENT_TYPE, "application/json").body(Full::new(Bytes::from(reply.to_string()))).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::Tool;
    use futures_util::future::BoxFuture;

    struct Echo;

    impl Tools for Echo {
        fn list(&self) -> Vec<Tool> {
            vec![Tool { spec: json!({"name": "echo", "inputSchema": {"type": "object"}}), is_usual: false }]
        }

        fn call<'a>(&'a self, name: &'a str, args: Value) -> BoxFuture<'a, Result<Value>> {
            assert_eq!(name, "echo");
            Box::pin(async move { Ok(json!({"content": [{"type": "text", "text": args["text"]}]})) })
        }
    }

    #[tokio::test]
    async fn only_this_session_can_use_its_tools() {
        let tools = Arc::new(Echo);
        let (server, guard) = serve(tools.clone()).await.unwrap();
        let (other, _other_guard) = serve(Arc::new(Echo)).await.unwrap();
        let url = server["url"].as_str().unwrap();
        assert!(url.starts_with("http://127.0.0.1:"));
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let post = |entry: &Value| client.post(url).header("Authorization", entry["headers"][0]["value"].as_str().unwrap());
        let call =
            json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "echo", "arguments": {"text": "Hi"}}});
        assert_eq!(post(&other).json(&call).send().await.unwrap().status(), 403);
        assert_eq!(post(&server).header("Origin", "https://example.com").json(&call).send().await.unwrap().status(), 403);
        let rpc = async |message: Value| post(&server).json(&message).send().await.unwrap().json::<Value>().await.unwrap();
        let init =
            rpc(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}})).await;
        assert_eq!(init["result"]["capabilities"]["tools"], json!({}));
        let initialized = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        assert_eq!(post(&server).json(&initialized).send().await.unwrap().status(), 202);
        let listed = rpc(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await;
        assert_eq!(listed["result"]["tools"][0]["name"], "echo");
        let reply = rpc(call.clone()).await;
        assert_eq!(reply["id"], 5);
        assert_eq!(reply["result"]["content"][0]["text"], "Hi");
        let mut unknown = call;
        unknown["params"]["name"] = "other".into();
        assert_eq!(rpc(unknown).await["error"]["code"], -32602);

        drop(guard);
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while Arc::strong_count(&tools) > 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(post(&server).json(&initialized).send().await.is_err());
    }
}
