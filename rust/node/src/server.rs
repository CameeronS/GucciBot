//! Local HTTP/1.1 + SSE JSON-RPC server for `guccibot-node`.

use std::{
    convert::Infallible,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method, StatusCode, Uri},
    response::{
        IntoResponse, Response,
        sse::{Event, Sse},
    },
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{Stream, future::BoxFuture, stream};
use guccibot_core::{
    Error, Result,
    brain_model::BrainModel,
    chat_image::ChatImage,
    client::{Question, Snapshot, Started},
    connection::Mode,
    environments::{Auth, HEADER_ENV, HEADER_NONCE, HEADER_SIG, HEADER_TS, RemoteEvent, SignedHeaders},
    orders::ThreadRef,
    provider::{Before, MessagePage, NewThread, Provider},
    remote::EnvInfo,
    rounds::Outcome,
    sync::{Ledger, Page},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    net::TcpListener,
    sync::{broadcast, oneshot},
    task::JoinHandle,
    time::MissedTickBehavior,
};

use crate::config;

const DEFAULT_KEEPALIVE: Duration = Duration::from_secs(15);
const EVENT_CHANNEL_CAPACITY: usize = 256;

/// Callback invoked for `round.run` RPC calls.
pub type RoundHandler = Arc<dyn Fn(String, String, Value) -> BoxFuture<'static, Result<Outcome>> + Send + Sync>;
/// Callback invoked for `approval.reply` RPC calls.
pub type ApprovalHandler = Arc<dyn Fn(String, Value) -> BoxFuture<'static, Result<()>> + Send + Sync>;
/// Callback invoked for `secret.reply` RPC calls.
pub type SecretHandler = Arc<dyn Fn(String, Value) -> BoxFuture<'static, Result<()>> + Send + Sync>;

/// Shared state for the `guccibot-node` HTTP/SSE server.
#[derive(Clone)]
pub struct NodeState {
    inner: Arc<NodeStateInner>,
}

struct NodeStateInner {
    info: EnvInfo,
    auth: Auth,
    provider: Arc<dyn Provider>,
    ledger: Mutex<Ledger>,
    data_dir: Option<PathBuf>,
    events: broadcast::Sender<RemoteEvent>,
    keepalive: Duration,
    round_handler: Option<RoundHandler>,
    approval_handler: Option<ApprovalHandler>,
    secret_handler: Option<SecretHandler>,
}

/// Builder for constructing [`NodeState`].
pub struct NodeStateBuilder {
    info: EnvInfo,
    secret: String,
    provider: Arc<dyn Provider>,
    ledger: Ledger,
    data_dir: Option<PathBuf>,
    keepalive: Duration,
    round_handler: Option<RoundHandler>,
    approval_handler: Option<ApprovalHandler>,
    secret_handler: Option<SecretHandler>,
}

impl NodeStateBuilder {
    pub fn new(
        id: impl Into<String>, name: impl Into<String>, secret: impl Into<String>, provider: Arc<dyn Provider>, ledger: Ledger,
    ) -> Self {
        Self {
            info: EnvInfo {
                id: id.into(),
                name: name.into(),
                runners: Vec::new(),
                version: env!("CARGO_PKG_VERSION").to_string(),
            },
            secret: secret.into(),
            provider,
            ledger,
            data_dir: None,
            keepalive: DEFAULT_KEEPALIVE,
            round_handler: None,
            approval_handler: None,
            secret_handler: None,
        }
    }

    pub fn runners(mut self, runners: Vec<String>) -> Self {
        self.info.runners = runners;
        self
    }

    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.info.version = version.into();
        self
    }

    pub fn data_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.data_dir = Some(dir.into());
        self
    }

    pub fn keepalive(mut self, interval: Duration) -> Self {
        self.keepalive = interval;
        self
    }

    pub fn round_handler(mut self, handler: RoundHandler) -> Self {
        self.round_handler = Some(handler);
        self
    }

    pub fn approval_handler(mut self, handler: ApprovalHandler) -> Self {
        self.approval_handler = Some(handler);
        self
    }

    pub fn secret_handler(mut self, handler: SecretHandler) -> Self {
        self.secret_handler = Some(handler);
        self
    }

    pub fn build(self) -> NodeState {
        let (events, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let auth = Auth::new(self.info.id.clone(), self.secret);
        NodeState {
            inner: Arc::new(NodeStateInner {
                info: self.info,
                auth,
                provider: self.provider,
                ledger: Mutex::new(self.ledger),
                data_dir: self.data_dir,
                events,
                keepalive: self.keepalive,
                round_handler: self.round_handler,
                approval_handler: self.approval_handler,
                secret_handler: self.secret_handler,
            }),
        }
    }
}

impl NodeState {
    pub fn info(&self) -> &EnvInfo {
        &self.inner.info
    }

    /// Broadcasts a [`RemoteEvent`] to all connected SSE clients.
    pub fn broadcast(&self, event: RemoteEvent) {
        let _ = self.inner.events.send(event);
    }

    /// Subscribes to the live [`RemoteEvent`] broadcast channel.
    pub fn subscribe(&self) -> broadcast::Receiver<RemoteEvent> {
        self.inner.events.subscribe()
    }

    /// Returns a snapshot of the node's current sync [`Page`].
    pub fn page(&self) -> Page {
        self.inner.ledger.lock().unwrap().page()
    }
}

/// Handle to a running `guccibot-node` HTTP/SSE server.
pub struct RunningServer {
    addr: SocketAddr,
    state: NodeState,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<std::io::Result<()>>>,
}

impl RunningServer {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn state(&self) -> &NodeState {
        &self.state
    }

    /// Triggers graceful shutdown and waits for the server task to finish.
    pub async fn shutdown(mut self) -> std::io::Result<()> {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            task.await.map_err(std::io::Error::other)??;
        }
        Ok(())
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// Builds the Axum [`Router`] for `guccibot-node`.
pub fn router(state: NodeState) -> Router {
    Router::new()
        .route("/health", get(handle_health))
        .route("/v1/info", get(handle_info))
        .route("/v1/rpc", post(handle_rpc))
        .route("/v1/events", get(handle_events))
        .with_state(state)
}

/// Binds a TCP listener on `addr` and starts serving the `guccibot-node` HTTP/SSE API.
pub async fn start_server(addr: SocketAddr, state: NodeState) -> std::io::Result<RunningServer> {
    let listener = TcpListener::bind(addr).await?;
    let local_addr = listener.local_addr()?;
    let app = router(state.clone());
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let task = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            })
            .await
    });
    Ok(RunningServer { addr: local_addr, state, shutdown_tx: Some(shutdown_tx), task: Some(task) })
}

// MARK: HTTP Handlers

async fn handle_health(State(state): State<NodeState>) -> impl IntoResponse {
    Json(json!({
        "ok": true,
        "id": state.inner.info.id,
        "name": state.inner.info.name,
        "version": state.inner.info.version,
    }))
}

async fn handle_info(State(state): State<NodeState>, method: Method, uri: Uri, headers: HeaderMap) -> Response {
    if let Err(err) = verify_request(&state.inner.auth, &method, &uri, &headers, b"") {
        return unauthorized(&err);
    }
    Json(state.inner.info.clone()).into_response()
}

async fn handle_events(State(state): State<NodeState>, method: Method, uri: Uri, headers: HeaderMap) -> Response {
    if let Err(err) = verify_request(&state.inner.auth, &method, &uri, &headers, b"") {
        return unauthorized(&err);
    }
    let rx = state.inner.events.subscribe();
    let stream = sse_event_stream(rx, state.inner.keepalive);
    Sse::new(stream).into_response()
}

fn sse_event_stream(
    rx: broadcast::Receiver<RemoteEvent>, keepalive: Duration,
) -> impl Stream<Item = std::result::Result<Event, Infallible>> + Send {
    let mut ticker = tokio::time::interval(keepalive);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    // Consume the immediate first tick so keepalive waits a full interval after the initial Ping.
    let state = SseStreamState { rx, ticker, first_ping: true, first_tick_consumed: false };

    stream::unfold(state, |mut state| async move {
        if state.first_ping {
            state.first_ping = false;
            return Some((encode_sse(&RemoteEvent::Ping), state));
        }
        if !state.first_tick_consumed {
            state.first_tick_consumed = true;
            state.ticker.tick().await;
        }
        loop {
            tokio::select! {
                recv = state.rx.recv() => {
                    match recv {
                        Ok(event) => return Some((encode_sse(&event), state)),
                        Err(broadcast::error::RecvError::Lagged(skipped)) => {
                            log::warn!("SSE subscriber lagged by {skipped} events");
                            continue;
                        }
                        Err(broadcast::error::RecvError::Closed) => return None,
                    }
                }
                _ = state.ticker.tick() => {
                    return Some((encode_sse(&RemoteEvent::Ping), state));
                }
            }
        }
    })
}

struct SseStreamState {
    rx: broadcast::Receiver<RemoteEvent>,
    ticker: tokio::time::Interval,
    first_ping: bool,
    first_tick_consumed: bool,
}

fn encode_sse(event: &RemoteEvent) -> std::result::Result<Event, Infallible> {
    let payload = serde_json::to_string(event).unwrap_or_else(|_| r#"{"type":"ping"}"#.to_string());
    Ok(Event::default().data(payload))
}

#[derive(Deserialize)]
struct RpcRequest {
    #[serde(default)]
    id: Value,
    method: String,
    #[serde(default)]
    params: Value,
}

async fn handle_rpc(State(state): State<NodeState>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    if let Err(err) = verify_request(&state.inner.auth, &method, &uri, &headers, &body) {
        return unauthorized(&err);
    }
    let req: RpcRequest = match serde_json::from_slice(&body) {
        Ok(req) => req,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Invalid JSON-RPC request: {err}") }
                })),
            )
                .into_response();
        }
    };

    let id = req.id;
    let outcome = dispatch_rpc(&state, &req.method, req.params).await;
    let body = match outcome {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(rpc_err) => json!({ "jsonrpc": "2.0", "id": id, "error": rpc_err }),
    };
    Json(body).into_response()
}

// MARK: Auth verification

fn verify_request(auth: &Auth, method: &Method, uri: &Uri, headers: &HeaderMap, body: &[u8]) -> Result<()> {
    let header_str = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .ok_or_else(|| Error::new(format!("Missing required header {name}.")))
    };
    let env = header_str(HEADER_ENV)?;
    let ts: i64 = header_str(HEADER_TS)?.parse().map_err(|_| Error::new("Invalid X-Gucci-Ts header."))?;
    let nonce = header_str(HEADER_NONCE)?;
    let sig = header_str(HEADER_SIG)?;
    let path = uri.path_and_query().map(|pq| pq.as_str()).unwrap_or(uri.path());
    auth.verify(method.as_str(), path, body, &SignedHeaders { env, ts, nonce, sig })
}

fn unauthorized(err: &Error) -> Response {
    (StatusCode::UNAUTHORIZED, Json(json!({ "error": err.to_string() }))).into_response()
}

// MARK: JSON-RPC Dispatch

#[derive(Serialize)]
struct RpcErrorBody {
    code: i64,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
}

impl RpcErrorBody {
    fn invalid_params(message: impl Into<String>) -> Self {
        Self { code: -32602, message: message.into(), data: None }
    }

    fn method_not_found(method: &str) -> Self {
        Self { code: -32601, message: format!("Unknown RPC method: {method}"), data: None }
    }

    fn from_core(err: Error) -> Self {
        match err {
            Error::MissingThread(message) => Self { code: -32004, message, data: Some(json!({ "kind": "missing_thread" })) },
            Error::Unreachable(message) => Self { code: -32005, message, data: Some(json!({ "kind": "unreachable" })) },
            Error::Closed(message) => Self { code: -32006, message, data: Some(json!({ "kind": "closed" })) },
            Error::NoAnswer(message) => Self { code: -32007, message, data: Some(json!({ "kind": "no_answer" })) },
            other => Self { code: -32000, message: other.to_string(), data: None },
        }
    }
}

async fn dispatch_rpc(state: &NodeState, method: &str, params: Value) -> std::result::Result<Value, RpcErrorBody> {
    match method {
        "sync.get" => {
            let page = state.page();
            serde_json::to_value(page).map_err(|err| RpcErrorBody::from_core(Error::new(err.to_string())))
        }
        "sync.push" => handle_sync_push(state, params),
        "provider.start" => handle_provider_start(state, params).await,
        "provider.send" => handle_provider_send(state, params).await,
        "provider.show" => handle_provider_show(state, params, false).await,
        "provider.showWithActivity" | "provider.show_with_activity" => handle_provider_show(state, params, true).await,
        "provider.read" => handle_provider_read(state, params, false).await,
        "provider.readWithActivity" | "provider.read_with_activity" => handle_provider_read(state, params, true).await,
        "provider.questions" => handle_provider_questions(state, params).await,
        "provider.configure" => handle_provider_configure(state, params).await,
        "provider.archive" => handle_provider_archive(state, params).await,
        "round.run" => handle_round_run(state, params).await,
        "approval.reply" => handle_approval_reply(state, params).await,
        "secret.reply" => handle_secret_reply(state, params).await,
        other => Err(RpcErrorBody::method_not_found(other)),
    }
}

#[derive(Deserialize)]
struct SyncPushParams {
    page: Page,
}

fn handle_sync_push(state: &NodeState, params: Value) -> std::result::Result<Value, RpcErrorBody> {
    let parsed: SyncPushParams =
        serde_json::from_value(params).map_err(|err| RpcErrorBody::invalid_params(format!("Invalid sync.push params: {err}")))?;

    let (merged_page, machine, clock) = {
        let mut ledger = state.inner.ledger.lock().unwrap();
        let _changed = ledger.merge(&parsed.page);
        if let Some(dir) = &state.inner.data_dir
            && let Err(err) = config::save_ledger(dir, &ledger)
        {
            return Err(RpcErrorBody::from_core(Error::new(format!("Couldn't persist ledger: {err}"))));
        }
        (ledger.page(), ledger.machine.clone(), ledger.clock)
    };

    state.broadcast(RemoteEvent::SyncChanged { machine, clock });
    serde_json::to_value(merged_page).map_err(|err| RpcErrorBody::from_core(Error::new(err.to_string())))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireModel {
    provider: String,
    #[serde(default)]
    provider_name: String,
    slug: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    is_legacy: bool,
    #[serde(default)]
    fast_option: Option<String>,
}

impl From<WireModel> for BrainModel {
    fn from(m: WireModel) -> Self {
        let provider_name = if m.provider_name.is_empty() { m.provider.clone() } else { m.provider_name };
        let name = if m.name.is_empty() { m.slug.clone() } else { m.name };
        Self { provider: m.provider, provider_name, slug: m.slug, name, is_legacy: m.is_legacy, fast_option: m.fast_option }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartParams {
    folder: String,
    title: String,
    model: WireModel,
    message: String,
}

async fn handle_provider_start(state: &NodeState, params: Value) -> std::result::Result<Value, RpcErrorBody> {
    let parsed: StartParams = serde_json::from_value(params)
        .map_err(|err| RpcErrorBody::invalid_params(format!("Invalid provider.start params: {err}")))?;
    let model: BrainModel = parsed.model.into();
    let started = state
        .inner
        .provider
        .start(NewThread { folder: Path::new(&parsed.folder), title: &parsed.title, model: &model, message: &parsed.message })
        .await
        .map_err(RpcErrorBody::from_core)?;
    Ok(serialize_started(&started))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireImage {
    name: String,
    #[serde(default)]
    mime_type: String,
    data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendParams {
    thread_id: String,
    message: String,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    images: Vec<WireImage>,
}

async fn handle_provider_send(state: &NodeState, params: Value) -> std::result::Result<Value, RpcErrorBody> {
    let parsed: SendParams = serde_json::from_value(params)
        .map_err(|err| RpcErrorBody::invalid_params(format!("Invalid provider.send params: {err}")))?;
    let mode = parse_mode(parsed.mode.as_deref())?;
    let mut images = Vec::with_capacity(parsed.images.len());
    for img in parsed.images {
        let bytes = STANDARD
            .decode(&img.data)
            .map_err(|err| RpcErrorBody::invalid_params(format!("Invalid base64 image {}: {err}", img.name)))?;
        let image = match img.mime_type.as_str() {
            "image/png" => ChatImage { name: img.name, mime_type: "image/png", data: bytes.into() },
            "image/jpeg" => ChatImage { name: img.name, mime_type: "image/jpeg", data: bytes.into() },
            "image/gif" => ChatImage { name: img.name, mime_type: "image/gif", data: bytes.into() },
            "image/webp" => ChatImage { name: img.name, mime_type: "image/webp", data: bytes.into() },
            _ => ChatImage::new(&bytes, &img.name).map_err(RpcErrorBody::from_core)?,
        };
        images.push(image);
    }
    let thread = ThreadRef { id: parsed.thread_id, environment: None };
    let started = state.inner.provider.send(&thread, &parsed.message, mode, &images).await.map_err(RpcErrorBody::from_core)?;
    Ok(serialize_started(&started))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShowParams {
    thread_id: String,
    #[serde(default)]
    messages: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
}

async fn handle_provider_show(state: &NodeState, params: Value, with_activity: bool) -> std::result::Result<Value, RpcErrorBody> {
    let parsed: ShowParams = serde_json::from_value(params)
        .map_err(|err| RpcErrorBody::invalid_params(format!("Invalid provider.show params: {err}")))?;
    let limit = parsed.limit.or(parsed.messages).unwrap_or(50);
    let thread = ThreadRef { id: parsed.thread_id, environment: None };
    let snapshot = if with_activity {
        state.inner.provider.show_with_activity(&thread, limit).await
    } else {
        state.inner.provider.show(&thread, limit).await
    }
    .map_err(RpcErrorBody::from_core)?;
    Ok(serialize_snapshot(&snapshot))
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
enum WireBefore {
    Position(i64),
    Saved(usize),
}

impl From<WireBefore> for Before {
    fn from(before: WireBefore) -> Self {
        match before {
            WireBefore::Position(pos) => Self::Position(pos),
            WireBefore::Saved(idx) => Self::Saved(idx),
        }
    }
}

impl From<Before> for WireBefore {
    fn from(before: Before) -> Self {
        match before {
            Before::Position(pos) => Self::Position(pos),
            Before::Saved(idx) => Self::Saved(idx),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadParams {
    thread_id: String,
    #[serde(default = "default_read_limit")]
    limit: usize,
    #[serde(default)]
    before: Option<WireBefore>,
}

fn default_read_limit() -> usize {
    50
}

async fn handle_provider_read(state: &NodeState, params: Value, with_activity: bool) -> std::result::Result<Value, RpcErrorBody> {
    let parsed: ReadParams = serde_json::from_value(params)
        .map_err(|err| RpcErrorBody::invalid_params(format!("Invalid provider.read params: {err}")))?;
    let thread = ThreadRef { id: parsed.thread_id, environment: None };
    let before = parsed.before.map(Into::into);
    let page = if with_activity {
        state.inner.provider.read_with_activity(&thread, parsed.limit, before).await
    } else {
        state.inner.provider.read(&thread, parsed.limit, before).await
    }
    .map_err(RpcErrorBody::from_core)?;
    Ok(serialize_message_page(&page))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadIdParams {
    thread_id: String,
}

async fn handle_provider_questions(state: &NodeState, params: Value) -> std::result::Result<Value, RpcErrorBody> {
    let parsed: ThreadIdParams = serde_json::from_value(params)
        .map_err(|err| RpcErrorBody::invalid_params(format!("Invalid provider.questions params: {err}")))?;
    let thread = ThreadRef { id: parsed.thread_id, environment: None };
    let questions = state.inner.provider.questions(&thread).await.map_err(RpcErrorBody::from_core)?;
    Ok(serialize_questions(&questions))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigureParams {
    thread_id: String,
    model: WireModel,
}

async fn handle_provider_configure(state: &NodeState, params: Value) -> std::result::Result<Value, RpcErrorBody> {
    let parsed: ConfigureParams = serde_json::from_value(params)
        .map_err(|err| RpcErrorBody::invalid_params(format!("Invalid provider.configure params: {err}")))?;
    let thread = ThreadRef { id: parsed.thread_id, environment: None };
    let model: BrainModel = parsed.model.into();
    state.inner.provider.configure(&thread, &model).await.map_err(RpcErrorBody::from_core)?;
    Ok(Value::Bool(true))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArchiveParams {
    thread_id: String,
    #[serde(alias = "isArchived")]
    archived: bool,
}

async fn handle_provider_archive(state: &NodeState, params: Value) -> std::result::Result<Value, RpcErrorBody> {
    let parsed: ArchiveParams = serde_json::from_value(params)
        .map_err(|err| RpcErrorBody::invalid_params(format!("Invalid provider.archive params: {err}")))?;
    let thread = ThreadRef { id: parsed.thread_id, environment: None };
    state.inner.provider.archive(&thread, parsed.archived).await.map_err(RpcErrorBody::from_core)?;
    Ok(Value::Bool(true))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoundRunParams {
    bot_id: String,
    round_id: String,
}

async fn handle_round_run(state: &NodeState, params: Value) -> std::result::Result<Value, RpcErrorBody> {
    let parsed: RoundRunParams = serde_json::from_value(params.clone())
        .map_err(|err| RpcErrorBody::invalid_params(format!("Invalid round.run params: {err}")))?;
    let outcome = if let Some(handler) = &state.inner.round_handler {
        handler(parsed.bot_id.clone(), parsed.round_id.clone(), params).await.map_err(RpcErrorBody::from_core)?
    } else {
        Outcome::Completed
    };
    state.broadcast(RemoteEvent::RoundEvent { bot_id: parsed.bot_id.clone(), round_id: parsed.round_id.clone(), outcome });
    Ok(json!({
        "ok": true,
        "botId": parsed.bot_id,
        "roundId": parsed.round_id,
        "outcome": outcome,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestIdParams {
    request_id: String,
}

async fn handle_approval_reply(state: &NodeState, params: Value) -> std::result::Result<Value, RpcErrorBody> {
    let parsed: RequestIdParams = serde_json::from_value(params.clone())
        .map_err(|err| RpcErrorBody::invalid_params(format!("Invalid approval.reply params: {err}")))?;
    if let Some(handler) = &state.inner.approval_handler {
        handler(parsed.request_id.clone(), params).await.map_err(RpcErrorBody::from_core)?;
    }
    Ok(json!({ "ok": true, "requestId": parsed.request_id }))
}

async fn handle_secret_reply(state: &NodeState, params: Value) -> std::result::Result<Value, RpcErrorBody> {
    let parsed: RequestIdParams = serde_json::from_value(params.clone())
        .map_err(|err| RpcErrorBody::invalid_params(format!("Invalid secret.reply params: {err}")))?;
    if let Some(handler) = &state.inner.secret_handler {
        handler(parsed.request_id.clone(), params).await.map_err(RpcErrorBody::from_core)?;
    }
    Ok(json!({ "ok": true, "requestId": parsed.request_id }))
}

// MARK: Wire serialization helpers matching `guccibot_core::remote`

fn parse_mode(raw: Option<&str>) -> std::result::Result<Mode, RpcErrorBody> {
    match raw.unwrap_or("queue").to_ascii_lowercase().as_str() {
        "queue" => Ok(Mode::Queue),
        "restart" => Ok(Mode::Restart),
        "auto" => Ok(Mode::Auto),
        other => Err(RpcErrorBody::invalid_params(format!("Unknown send mode: {other}"))),
    }
}

fn serialize_started(started: &Started) -> Value {
    json!({
        "threadId": started.thread_id,
        "runId": started.run_id,
    })
}

fn serialize_snapshot(snapshot: &Snapshot) -> Value {
    let runs: Vec<Value> = snapshot.runs.iter().map(|r| json!({ "runId": r.run_id, "status": r.status })).collect();
    json!({
        "thread": {
            "status": snapshot.thread.status,
            "latestRunId": snapshot.thread.latest_run_id,
            "title": snapshot.thread.title,
            "archived": snapshot.thread.archived,
            "createdAt": snapshot.thread.created_at,
            "createdBy": snapshot.thread.created_by,
            "pendingRequestCount": snapshot.thread.pending_request_count,
        },
        "messages": snapshot.messages,
        "runs": runs,
        "activity": snapshot.activity,
    })
}

fn serialize_message_page(page: &MessagePage) -> Value {
    json!({
        "snapshot": serialize_snapshot(&page.snapshot),
        "earlier": page.earlier.map(WireBefore::from),
    })
}

fn serialize_questions(questions: &[Question]) -> Value {
    let items: Vec<Value> = questions
        .iter()
        .map(|q| {
            let asked: Vec<Value> = q
                .asked
                .iter()
                .map(|a| {
                    let options: Vec<Value> = a.options.iter().map(|o| json!({ "label": o.label })).collect();
                    json!({
                        "id": a.id,
                        "question": a.question,
                        "options": options,
                        "multiSelect": a.multi_select,
                    })
                })
                .collect();
            json!({
                "request": q.request,
                "asked": asked,
            })
        })
        .collect();
    Value::Array(items)
}
