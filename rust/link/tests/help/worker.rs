//! The real relay, run on this computer by Cloudflare's runtime.
#![allow(dead_code, reason = "each test file uses a part of it")]

use std::{
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex},
};

use futures_util::{SinkExt, StreamExt};
use guccibot_link::Relay;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    net::TcpListener,
    process::{Child, Command},
};
use tokio_tungstenite::{
    accept_hdr_async, connect_async,
    tungstenite::{
        Message,
        client::IntoClientRequest,
        handshake::server::{Request, Response},
    },
};

/// It ends with this value, as its input does. Killing it would leave Cloudflare's runtime behind.
pub struct Worker {
    pub relay: Relay,
    _node: Child,
}

impl Worker {
    pub async fn start() -> Self {
        Self::start_with(json!({})).await
    }

    /// With variables for the Worker, as `relay/test/serve.mjs` takes them.
    pub async fn start_with(vars: Value) -> Self {
        let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../relay");
        assert!(folder.join("node_modules/wrangler").exists(), "These tests run the real relay. First: cd relay && npm ci");
        let mut node = Command::new("node");
        node.args(["test/serve.mjs", &vars.to_string()]).current_dir(folder).stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut node = node.spawn().expect("Node.js is installed");
        let mut lines = BufReader::new(node.stdout.take().unwrap()).lines();
        let address = super::within(super::SOON * 3, lines.next_line()).await.unwrap().expect("the relay starts");
        Self { relay: address.parse().unwrap(), _node: node }
    }

    pub fn address(&self) -> std::net::SocketAddr {
        self.relay.to_string().trim_start_matches("http://").parse().unwrap()
    }
}

/// Everything the relay got and sent, without what WebSockets put around it: they scramble what a client sends, so
/// searching the bytes on the wire would find nothing, secret or not.
pub type Heard = Arc<Mutex<Vec<u8>>>;

/// Sits before the relay and writes down what it sees.
pub async fn listen_in(relay: &Relay) -> (Relay, Heard) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let here = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
    let target = relay.to_string().replace("http", "ws");
    let heard = Heard::default();
    let all = heard.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (target, heard) = (target.clone(), heard.clone());
            tokio::spawn(async move {
                let mut asked = None;
                let note = |request: &Request, response: Response| {
                    asked = Some((request.uri().path().to_string(), request.headers()["host"].clone()));
                    Ok(response)
                };
                let Ok(near) = accept_hdr_async(stream, note).await else { return };
                let (path, host) = asked.unwrap();
                heard.lock().unwrap().extend_from_slice(path.as_bytes());
                let mut request = format!("{target}{path}").into_client_request().unwrap();
                request.headers_mut().insert("host", host);
                let Ok((far, _)) = connect_async(request).await else { return };
                let ((near_out, near_in), (far_out, far_in)) = (near.split(), far.split());
                let note = |message: Message| {
                    heard.lock().unwrap().extend_from_slice(&message.clone().into_data());
                    message
                };
                tokio::select! {
                    _ = near_in.map(|message| message.map(note)).forward(far_out) => {}
                    _ = far_in.map(|message| message.map(note)).forward(near_out.sink_map_err(|error| error)) => {}
                }
            });
        }
    });
    (here, all)
}
