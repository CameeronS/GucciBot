//! HTTP/SSE JSON-RPC client and [`Provider`] implementation for talking to remote GucciBot environments.

use std::{
    collections::HashMap,
    pin::Pin,
    sync::{Arc, RwLock},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{Stream, StreamExt, future::BoxFuture, stream};
use serde::{
    Deserialize, Serialize,
    de::{DeserializeOwned, IgnoredAny},
};
use serde_json::{Value, json};
use url::Url;
use uuid::Uuid;

use crate::{
    Error, Result,
    activity::Step,
    brain_model::BrainModel,
    chat_image::ChatImage,
    client::{Asked, Question, Snapshot, Started},
    connection::Mode,
    environments::{Auth, Environment, PATIENCE, RemoteEvent},
    orders::ThreadRef,
    provider::{Before, Capabilities, MessagePage, NewThread, Provider},
    sync::Page,
};

/// Basic metadata returned by a remote GucciBot instance on `GET /v1/info`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub runners: Vec<String>,
    #[serde(default)]
    pub version: String,
}

#[derive(Deserialize)]
struct RpcResponse {
    #[serde(default)]
    result: Option<Value>,
    #[serde(default)]
    error: Option<RpcError>,
}

#[derive(Deserialize)]
struct RpcError {
    #[serde(default)]
    code: i64,
    message: String,
    #[serde(default)]
    data: Option<Value>,
}

/// HTTP/SSE JSON-RPC client bound to one remote [`Environment`].
#[derive(Debug, Clone)]
pub struct RemoteClient {
    http: reqwest::Client,
    env: Environment,
    auth: Auth,
    base_url: String,
}

impl RemoteClient {
    pub fn new(env: Environment) -> Self {
        Self::with_client(env, reqwest::Client::new())
    }

    pub fn with_client(env: Environment, http: reqwest::Client) -> Self {
        let auth = Auth::new(env.id.clone(), env.secret.clone());
        let base_url = env.url.trim_end_matches('/').to_string();
        Self { http, env, auth, base_url }
    }

    pub fn environment(&self) -> &Environment {
        &self.env
    }

    pub fn id(&self) -> &str {
        &self.env.id
    }

    /// Queries unauthenticated `GET /health` on a remote node to discover its environment ID and name.
    pub async fn probe_health(url: &str) -> Result<EnvInfo> {
        let base = url.trim().trim_end_matches('/');
        // Someone may have pasted the secret here, so the messages only name the host.
        let is_web =
            |url: &Url| matches!(url.scheme(), "http" | "https") && url.username().is_empty() && url.password().is_none();
        let Some(host) = Url::parse(base).ok().filter(is_web).and_then(|url| Some(url.host_str()?.to_string())) else {
            return Err(Error::new("Enter the whole address of the other computer, such as https://studio.example.com."));
        };
        let request = reqwest::Client::new().get(format!("{base}/health")).timeout(PATIENCE);
        let response = request.send().await.map_err(|_| unreachable(&host))?;
        let status = response.status();
        // Cloudflare's own errors start at 520, for when nothing answers at the end of a tunnel.
        if matches!(status.as_u16(), 502..=504 | 520..=530) {
            return Err(unreachable(&host));
        }
        let info = response.json::<EnvInfo>().await.ok().filter(|info| status.is_success() && !info.id.is_empty());
        info.ok_or_else(|| Error::new(format!("I reached {host}, but GucciBot isn't running there. Check the address.")))
    }

    /// Queries `GET /v1/info` on the remote environment.
    pub async fn info(&self) -> Result<EnvInfo> {
        let path = "/v1/info";
        let url = format!("{}{path}", self.base_url);
        let request = self.auth.apply(self.http.get(&url).timeout(PATIENCE), "GET", path, b"");
        let response = request.send().await.map_err(|_| unreachable(&self.env.name))?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(|_| unreachable(&self.env.name))?;
        if !status.is_success() {
            return Err(remote_http_error(&self.env.name, status.as_u16(), &bytes));
        }
        serde_json::from_slice(&bytes)
            .map_err(|_| Error::new(format!("{} gave an answer I couldn't read. Update GucciBot there.", self.env.name)))
    }

    /// Calls a JSON-RPC 2.0 method on `POST /v1/rpc`.
    pub async fn rpc<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let path = "/v1/rpc";
        let url = format!("{}{path}", self.base_url);
        let request = json!({
            "jsonrpc": "2.0",
            "id": Uuid::new_v4().to_string(),
            "method": method,
            "params": params,
        });
        let body = serde_json::to_vec(&request).map_err(|err| Error::new(format!("Couldn't encode RPC request: {err}")))?;
        let response = self
            .auth
            .apply(self.http.post(&url).header("Content-Type", "application/json"), "POST", path, &body)
            .body(body)
            .send()
            .await
            .map_err(|_| unreachable(&self.env.name))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|_| Error::no_answer(format!("{} stopped before its answer was complete.", self.env.name)))?;
        if !status.is_success() {
            return Err(remote_http_error(&self.env.name, status.as_u16(), &bytes));
        }
        let envelope: RpcResponse =
            serde_json::from_slice(&bytes).map_err(|err| Error::no_answer(format!("Couldn't parse RPC reply: {err}")))?;
        if let Some(err) = envelope.error {
            return Err(map_rpc_error(err));
        }
        let result = envelope.result.unwrap_or(Value::Null);
        serde_json::from_value(result).map_err(|err| Error::no_answer(format!("Couldn't decode {method} result: {err}")))
    }

    /// Fetches the remote environment's current sync [`Page`].
    pub async fn sync_get(&self) -> Result<Page> {
        self.rpc("sync.get", json!({})).await
    }

    /// Pushes this computer's sync [`Page`] and returns the remote environment's merged [`Page`].
    pub async fn sync_push(&self, page: &Page) -> Result<Page> {
        self.rpc("sync.push", json!({ "page": page })).await
    }

    /// Opens the SSE event stream on `GET /v1/events` and yields parsed [`RemoteEvent`] items.
    pub async fn subscribe(&self) -> Result<Pin<Box<dyn Stream<Item = RemoteEvent> + Send>>> {
        let path = "/v1/events";
        let url = format!("{}{path}", self.base_url);
        let request = self.auth.apply(self.http.get(&url).header("Accept", "text/event-stream"), "GET", path, b"");
        // Only for the start of the answer, as the events go on and on.
        let response = tokio::time::timeout(PATIENCE, request.send()).await;
        let response = response.ok().and_then(reqwest::Result::ok).ok_or_else(|| unreachable(&self.env.name))?;
        let status = response.status();
        if !status.is_success() {
            let bytes = response.bytes().await.unwrap_or_default();
            return Err(remote_http_error(&self.env.name, status.as_u16(), &bytes));
        }

        let byte_stream = response.bytes_stream();
        let state = SseState { stream: Box::pin(byte_stream), buffer: String::new(), pending: Vec::new(), done: false };
        let events = stream::unfold(state, |mut state| async move {
            loop {
                if !state.pending.is_empty() {
                    let next = state.pending.remove(0);
                    return Some((next, state));
                }
                if state.done {
                    return None;
                }
                match state.stream.next().await {
                    Some(Ok(chunk)) => {
                        state.buffer.push_str(&String::from_utf8_lossy(&chunk));
                        drain_sse_events(&mut state.buffer, &mut state.pending, false);
                    }
                    Some(Err(_)) | None => {
                        state.done = true;
                        drain_sse_events(&mut state.buffer, &mut state.pending, true);
                    }
                }
            }
        });
        Ok(Box::pin(events))
    }
}

struct SseState<S> {
    stream: Pin<Box<S>>,
    buffer: String,
    pending: Vec<RemoteEvent>,
    done: bool,
}

/// Parses complete SSE frames separated by blank lines (`\n\n` or `\r\n\r\n`).
/// When `eof` is true, flushes any remaining buffered frame.
fn drain_sse_events(buffer: &mut String, out: &mut Vec<RemoteEvent>, eof: bool) {
    // Normalize CRLF to LF for clean frame splitting.
    if buffer.contains('\r') {
        *buffer = buffer.replace("\r\n", "\n");
    }
    while let Some(pos) = buffer.find("\n\n") {
        let frame = buffer[..pos].to_string();
        buffer.drain(..pos + 2);
        if let Some(event) = parse_sse_frame(&frame) {
            out.push(event);
        }
    }
    if eof && !buffer.trim().is_empty() {
        let frame = std::mem::take(buffer);
        if let Some(event) = parse_sse_frame(&frame) {
            out.push(event);
        }
    }
}

fn parse_sse_frame(frame: &str) -> Option<RemoteEvent> {
    let mut data_lines = Vec::new();
    for line in frame.lines() {
        if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.strip_prefix(' ').unwrap_or(rest));
        }
    }
    if data_lines.is_empty() {
        return None;
    }
    let payload = data_lines.join("\n");
    serde_json::from_str::<RemoteEvent>(&payload).ok()
}

fn unreachable(name: &str) -> Error {
    Error::Unreachable(format!("I couldn't reach {name}. Check that it's on and that GucciBot is running there."))
}

fn remote_http_error(name: &str, status: u16, body: &[u8]) -> Error {
    let text = String::from_utf8_lossy(body).trim().to_string();
    match status {
        401 | 403 => Error::Refused(format!(
            "{name} doesn't accept this secret. Check the secret there, and that the clocks of both computers are right."
        )),
        404 => Error::MissingThread(if text.is_empty() { format!("{name} couldn't find that resource.") } else { text }),
        502..=504 | 520..=530 => unreachable(name),
        _ => Error::new(format!("{name} couldn't do that (error {status}). Try again in a moment.")),
    }
}

fn map_rpc_error(err: RpcError) -> Error {
    let kind = err.data.as_ref().and_then(|d| d.get("kind")).and_then(|k| k.as_str());
    match (err.code, kind) {
        (-32004, _) | (_, Some("missing_thread")) => Error::MissingThread(err.message),
        (-32005, _) | (_, Some("unreachable")) => Error::Unreachable(err.message),
        (-32006, _) | (_, Some("closed")) => Error::Closed(err.message),
        (-32007, _) | (_, Some("no_answer")) => Error::no_answer(err.message),
        _ => Error::new(err.message),
    }
}

/// Wire helper for deserializing a [`Snapshot`] while preserving `activity` (which skips deserialization on `Snapshot`).
#[derive(Deserialize)]
struct WireSnapshot {
    #[serde(flatten)]
    snapshot: Snapshot,
    #[serde(default)]
    activity: Vec<Step>,
}

impl From<WireSnapshot> for Snapshot {
    fn from(wire: WireSnapshot) -> Self {
        let mut snapshot = wire.snapshot;
        snapshot.activity = wire.activity;
        snapshot
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireMessagePage {
    snapshot: WireSnapshot,
    #[serde(default)]
    earlier: Option<WireBefore>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
enum WireBefore {
    Position(i64),
    #[cfg(feature = "direct")]
    Saved(usize),
}

impl From<Before> for WireBefore {
    fn from(before: Before) -> Self {
        match before {
            Before::Position(pos) => Self::Position(pos),
            #[cfg(feature = "direct")]
            Before::Saved(idx) => Self::Saved(idx),
        }
    }
}

impl From<WireBefore> for Before {
    fn from(before: WireBefore) -> Self {
        match before {
            WireBefore::Position(pos) => Self::Position(pos),
            #[cfg(feature = "direct")]
            WireBefore::Saved(idx) => Self::Saved(idx),
        }
    }
}

impl From<WireMessagePage> for MessagePage {
    fn from(page: WireMessagePage) -> Self {
        Self { snapshot: page.snapshot.into(), earlier: page.earlier.map(Into::into) }
    }
}

#[derive(Deserialize)]
struct WireQuestion {
    request: String,
    #[serde(default)]
    asked: Vec<Asked>,
}

impl From<WireQuestion> for Question {
    fn from(q: WireQuestion) -> Self {
        Self { request: q.request, asked: q.asked }
    }
}

fn serialize_model(model: &BrainModel) -> Value {
    json!({
        "provider": model.provider,
        "providerName": model.provider_name,
        "slug": model.slug,
        "name": model.name,
        "isLegacy": model.is_legacy,
        "fastOption": model.fast_option,
    })
}

fn serialize_images(images: &[ChatImage]) -> Vec<Value> {
    images
        .iter()
        .map(|img| {
            json!({
                "name": img.name,
                "mimeType": img.mime_type,
                "data": STANDARD.encode(&img.data),
            })
        })
        .collect()
}

/// Routes [`Provider`] operations to remote environments by `environment_id`, with an optional local fallback.
#[derive(Clone)]
pub struct RemoteProvider {
    clients: Arc<RwLock<HashMap<String, RemoteClient>>>,
    local: Option<Arc<dyn Provider>>,
    default_environment: Option<String>,
}

impl RemoteProvider {
    pub fn new(clients: Arc<RwLock<HashMap<String, RemoteClient>>>, local: Option<Arc<dyn Provider>>) -> Self {
        Self { clients, local, default_environment: None }
    }

    /// Sets a default remote environment used when `start` is called or `thread.environment` is `None` without a local provider.
    pub fn with_default_environment(mut self, environment_id: impl Into<String>) -> Self {
        self.default_environment = Some(environment_id.into());
        self
    }

    /// Inserts or replaces a [`RemoteClient`] keyed by its environment id.
    pub fn upsert(&self, client: RemoteClient) {
        if let Ok(mut guard) = self.clients.write() {
            guard.insert(client.id().to_string(), client);
        }
    }

    /// Removes a [`RemoteClient`] by environment id.
    pub fn remove(&self, environment_id: &str) {
        if let Ok(mut guard) = self.clients.write() {
            guard.remove(environment_id);
        }
    }

    /// Starts a new thread explicitly on a specific remote environment.
    pub async fn start_on(&self, environment_id: &str, new: NewThread<'_>) -> Result<Started> {
        let client = self.resolve_remote(environment_id)?;
        client
            .rpc(
                "provider.start",
                json!({
                    "folder": new.folder.to_string_lossy(),
                    "title": new.title,
                    "model": serialize_model(new.model),
                    "message": new.message,
                }),
            )
            .await
    }

    fn resolve_remote(&self, environment_id: &str) -> Result<RemoteClient> {
        let guard = self.clients.read().map_err(|_| Error::new("Environment registry is unavailable."))?;
        let Some(client) = guard.get(environment_id) else {
            return Err(Error::Unreachable(format!("The computer \"{environment_id}\" is not connected.")));
        };
        if !client.environment().online {
            return Err(Error::Unreachable(format!("{} is offline right now.", client.environment().name)));
        }
        Ok(client.clone())
    }

    fn route(&self, thread: &ThreadRef) -> Result<RouteTarget> {
        if let Some(env_id) = &thread.environment {
            return Ok(RouteTarget::Remote(Box::new(self.resolve_remote(env_id)?)));
        }
        if let Some(local) = &self.local {
            return Ok(RouteTarget::Local(Arc::clone(local)));
        }
        if let Some(env_id) = &self.default_environment {
            return Ok(RouteTarget::Remote(Box::new(self.resolve_remote(env_id)?)));
        }
        Err(Error::Unreachable("No environment or local provider is available for this thread.".into()))
    }
}

enum RouteTarget {
    Remote(Box<RemoteClient>),
    Local(Arc<dyn Provider>),
}

impl Provider for RemoteProvider {
    fn can(&self) -> Capabilities {
        Capabilities { archives: true, other_computers: true, is_quick: true, images: true, asks_here: true }
    }

    fn start<'a>(&'a self, new: NewThread<'a>) -> BoxFuture<'a, Result<Started>> {
        Box::pin(async move {
            if let Some(env_id) = &self.default_environment {
                return self.start_on(env_id, new).await;
            }
            if let Some(local) = &self.local {
                return local.start(new).await;
            }
            Err(Error::Unreachable("No environment is selected for starting a new thread.".into()))
        })
    }

    fn send<'a>(
        &'a self, thread: &'a ThreadRef, message: &'a str, mode: Mode, images: &'a [ChatImage],
    ) -> BoxFuture<'a, Result<Started>> {
        Box::pin(async move {
            match self.route(thread)? {
                RouteTarget::Local(local) => local.send(thread, message, mode, images).await,
                RouteTarget::Remote(client) => {
                    client
                        .rpc(
                            "provider.send",
                            json!({
                                "threadId": thread.id,
                                "message": message,
                                "mode": mode,
                                "images": serialize_images(images),
                            }),
                        )
                        .await
                }
            }
        })
    }

    fn show<'a>(&'a self, thread: &'a ThreadRef, messages: usize) -> BoxFuture<'a, Result<Snapshot>> {
        Box::pin(async move {
            match self.route(thread)? {
                RouteTarget::Local(local) => local.show(thread, messages).await,
                RouteTarget::Remote(client) => {
                    let wire: WireSnapshot =
                        client.rpc("provider.show", json!({ "threadId": thread.id, "messages": messages })).await?;
                    Ok(wire.into())
                }
            }
        })
    }

    fn show_with_activity<'a>(&'a self, thread: &'a ThreadRef, limit: usize) -> BoxFuture<'a, Result<Snapshot>> {
        Box::pin(async move {
            match self.route(thread)? {
                RouteTarget::Local(local) => local.show_with_activity(thread, limit).await,
                RouteTarget::Remote(client) => {
                    let wire: WireSnapshot =
                        client.rpc("provider.showWithActivity", json!({ "threadId": thread.id, "limit": limit })).await?;
                    Ok(wire.into())
                }
            }
        })
    }

    fn read<'a>(&'a self, thread: &'a ThreadRef, limit: usize, before: Option<Before>) -> BoxFuture<'a, Result<MessagePage>> {
        Box::pin(async move {
            match self.route(thread)? {
                RouteTarget::Local(local) => local.read(thread, limit, before).await,
                RouteTarget::Remote(client) => {
                    let wire: WireMessagePage = client
                        .rpc(
                            "provider.read",
                            json!({ "threadId": thread.id, "limit": limit, "before": before.map(WireBefore::from) }),
                        )
                        .await?;
                    Ok(wire.into())
                }
            }
        })
    }

    fn read_with_activity<'a>(
        &'a self, thread: &'a ThreadRef, limit: usize, before: Option<Before>,
    ) -> BoxFuture<'a, Result<MessagePage>> {
        Box::pin(async move {
            match self.route(thread)? {
                RouteTarget::Local(local) => local.read_with_activity(thread, limit, before).await,
                RouteTarget::Remote(client) => {
                    let wire: WireMessagePage = client
                        .rpc(
                            "provider.readWithActivity",
                            json!({ "threadId": thread.id, "limit": limit, "before": before.map(WireBefore::from) }),
                        )
                        .await?;
                    Ok(wire.into())
                }
            }
        })
    }

    fn questions<'a>(&'a self, thread: &'a ThreadRef) -> BoxFuture<'a, Result<Vec<Question>>> {
        Box::pin(async move {
            match self.route(thread)? {
                RouteTarget::Local(local) => local.questions(thread).await,
                RouteTarget::Remote(client) => {
                    let wire: Vec<WireQuestion> = client.rpc("provider.questions", json!({ "threadId": thread.id })).await?;
                    Ok(wire.into_iter().map(Into::into).collect())
                }
            }
        })
    }

    fn configure<'a>(&'a self, thread: &'a ThreadRef, model: &'a BrainModel) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            match self.route(thread)? {
                RouteTarget::Local(local) => local.configure(thread, model).await,
                RouteTarget::Remote(client) => {
                    let _: IgnoredAny = client
                        .rpc("provider.configure", json!({ "threadId": thread.id, "model": serialize_model(model) }))
                        .await?;
                    Ok(())
                }
            }
        })
    }

    fn archive<'a>(&'a self, thread: &'a ThreadRef, is_archived: bool) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            match self.route(thread)? {
                RouteTarget::Local(local) => local.archive(thread, is_archived).await,
                RouteTarget::Remote(client) => {
                    let _: IgnoredAny =
                        client.rpc("provider.archive", json!({ "threadId": thread.id, "archived": is_archived })).await?;
                    Ok(())
                }
            }
        })
    }
}
