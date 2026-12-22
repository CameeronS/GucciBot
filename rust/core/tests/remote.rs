//! Integration tests for cross-machine environments, HMAC auth, RemoteClient, RemoteProvider, and SyncTransport.

use std::{
    collections::HashMap,
    net::SocketAddr,
    path::Path,
    sync::{Arc, Mutex, RwLock},
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, Method, StatusCode, Uri},
    response::{
        IntoResponse,
        sse::{Event, Sse},
    },
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{StreamExt, future::BoxFuture, stream};
use guccibot_core::{
    Error, Result,
    activity::{Status, Step as ActivityStep, Tool},
    brain_model::BrainModel,
    client::{Message, Question, Run, Snapshot, Started, ThreadState},
    connection::Mode,
    environments::{
        Auth, ConnectClient, Environment, EnvironmentSummary, HEADER_ENV, HEADER_NONCE, HEADER_SIG, HEADER_TS, HeartbeatRequest,
        PairRequest, PeerInfo, RemoteEvent, SignedHeaders, Trouble, constant_time_eq, hmac_sha256,
    },
    orders::ThreadRef,
    permissions::Computer,
    provider::{Before, Capabilities, NewThread, Provider},
    remote::{EnvInfo, RemoteClient, RemoteProvider},
    roster::{Profile, Roster},
    rounds::{Outcome, Round, Source},
    sync::{Ledger, Page, RemoteSyncTransport, Step, SyncTransport},
};
use serde_json::{Value, json};
use tokio::net::TcpListener;

fn test_model() -> BrainModel {
    BrainModel {
        provider: "claudeAgent".into(),
        provider_name: "Claude".into(),
        slug: "claude-sonnet-5-5".into(),
        name: "Claude Sonnet".into(),
        is_legacy: false,
        fast_option: Some("effort=low".into()),
    }
}

fn sample_snapshot_json() -> Value {
    json!({
        "thread": {
            "status": "idle",
            "latestRunId": "run-1",
            "title": "Remote chat",
            "archived": false,
            "createdAt": "2026-01-01T00:00:00Z",
            "createdBy": "user",
            "pendingRequestCount": 0
        },
        "messages": [
            {
                "createdAt": "2026-01-01T00:00:01Z",
                "role": "assistant",
                "runId": "run-1",
                "text": "Hello from remote",
                "position": 1
            }
        ],
        "runs": [
            { "runId": "run-1", "status": "completed" }
        ],
        "activity": [
            { "run": "run-1", "id": "step-1", "tool": "read", "status": "succeeded" }
        ]
    })
}

async fn spawn_router(app: Router) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind test server");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve test server");
    });
    addr
}

fn verify_headers(secret: &str, expected_env: &str, method: &Method, uri: &Uri, headers: &HeaderMap, body: &[u8]) -> Result<()> {
    let get_str = |name: &str| {
        headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string).ok_or_else(|| Error::new(format!("missing {name}")))
    };
    let env = get_str(HEADER_ENV)?;
    let ts: i64 = get_str(HEADER_TS)?.parse().map_err(|_| Error::new("invalid ts"))?;
    let nonce = get_str(HEADER_NONCE)?;
    let sig = get_str(HEADER_SIG)?;
    let auth = Auth::new(expected_env, secret);
    let path = uri.path_and_query().map(|pq| pq.as_str()).unwrap_or(uri.path());
    auth.verify(method.as_str(), path, body, &SignedHeaders { env, ts, nonce, sig })
}

// MARK: Environment & Auth tests

#[test]
fn environment_summary_hides_secret() {
    let env = Environment {
        id: "env-mac".into(),
        name: "Studio Mac".into(),
        url: "https://studio.example.test".into(),
        secret: "top-secret-key".into(),
        runners: vec!["claude".into(), "codex".into()],
        online: true,
        last_seen: 1_700_000_000,
        latency_ms: Some(18),
        trouble: Some(Trouble::Refused),
    };
    let summary: EnvironmentSummary = env.summary();
    let json = serde_json::to_value(&summary).unwrap();
    assert_eq!(json["id"], "env-mac");
    assert_eq!(json["lastSeen"], 1_700_000_000);
    assert_eq!(json["latencyMs"], 18);
    assert!(json.get("secret").is_none());

    assert_eq!(json["trouble"], "refused");

    let raw = serde_json::to_string(&summary).unwrap();
    assert!(!raw.contains("top-secret-key"));
    assert!(!format!("{env:?} {:?}", RemoteClient::new(env.clone())).contains("top-secret-key"));

    // What was saved by an earlier version still opens, and the trouble of the moment isn't saved.
    let mut saved = serde_json::to_value(&env).unwrap();
    assert!(saved.get("trouble").is_none());
    assert_eq!(serde_json::from_value::<Environment>(saved.clone()).unwrap(), Environment { trouble: None, ..env });
    saved["trouble"] = "unreachable".into();
    assert_eq!(serde_json::from_value::<Environment>(saved).unwrap().trouble, None);
}

#[test]
fn hmac_sha256_matches_rfc4231_vectors() {
    // RFC 4231 Test Case 2: key = "Jefe", data = "what do ya want for nothing?"
    let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
    let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");

    // RFC 4231 Test Case 6: key > 64 bytes (131 bytes of 0xaa)
    let long_key = [0xaau8; 131];
    let mac_long = hmac_sha256(&long_key, b"Test Using Larger Than Block-Size Key - Hash Key First");
    let hex_long: String = mac_long.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex_long, "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
}

#[test]
fn auth_sign_and_verify_enforces_integrity_and_clock_window() {
    let auth = Auth::new("env-1", "shared-secret");
    let body = br#"{"hello":"world"}"#;
    let signed = auth.sign_at("POST", "/v1/rpc", 1_700_000_000, "nonce-1", body);

    assert!(auth.verify_at("POST", "/v1/rpc", body, &signed, 1_700_000_120).is_ok());
    assert!(auth.verify_at("post", "/v1/rpc", body, &signed, 1_700_000_300).is_ok());
    assert!(auth.verify_at("POST", "/v1/rpc", body, &signed, 1_699_999_700).is_ok());

    // Outside ±300s window
    assert!(auth.verify_at("POST", "/v1/rpc", body, &signed, 1_700_000_301).is_err());
    assert!(auth.verify_at("POST", "/v1/rpc", body, &signed, 1_699_999_699).is_err());

    // Tampered method, path, body, env, or secret
    assert!(auth.verify_at("GET", "/v1/rpc", body, &signed, 1_700_000_000).is_err());
    assert!(auth.verify_at("POST", "/v1/info", body, &signed, 1_700_000_000).is_err());
    assert!(auth.verify_at("POST", "/v1/rpc", b"{}", &signed, 1_700_000_000).is_err());
    assert!(Auth::new("env-2", "shared-secret").verify_at("POST", "/v1/rpc", body, &signed, 1_700_000_000).is_err());
    assert!(Auth::new("env-1", "wrong-secret").verify_at("POST", "/v1/rpc", body, &signed, 1_700_000_000).is_err());

    // Base64 signature format is also accepted by verify
    let mac = hmac_sha256(
        b"shared-secret",
        format!("POST\n/v1/rpc\n1700000000\nnonce-1\n{}", guccibot_core::environments::sha256_hex(body)).as_bytes(),
    );
    let b64_headers = SignedHeaders { sig: STANDARD.encode(mac), ..signed.clone() };
    assert!(auth.verify_at("POST", "/v1/rpc", body, &b64_headers, 1_700_000_000).is_ok());

    assert!(constant_time_eq(b"abcdef", b"abcdef"));
    assert!(!constant_time_eq(b"abcdef", b"abcdeg"));
    assert!(!constant_time_eq(b"abc", b"abcd"));
}

#[test]
fn remote_event_json_roundtrip() {
    let events = vec![
        RemoteEvent::ProviderEvent { thread_id: "t-1".into(), snapshot: sample_snapshot_json() },
        RemoteEvent::SyncChanged { machine: "m-1".into(), clock: 99 },
        RemoteEvent::RoundEvent { bot_id: "b-1".into(), round_id: "r-1".into(), outcome: Outcome::Completed },
        RemoteEvent::ApprovalRequested {
            request_id: "req-1".into(),
            thread_id: "t-1".into(),
            summary: "Run cargo test".into(),
            detail: Some("in /repo".into()),
        },
        RemoteEvent::SecretRequested {
            request_id: "req-2".into(),
            bot_id: "b-1".into(),
            name: "GH_TOKEN".into(),
            why: "Read PR status".into(),
        },
        RemoteEvent::Ping,
    ];

    for event in &events {
        let encoded = serde_json::to_string(event).unwrap();
        let decoded: RemoteEvent = serde_json::from_str(&encoded).unwrap();
        assert_eq!(&decoded, event);
    }

    let snap = events[0].snapshot().unwrap().unwrap();
    assert_eq!(snap.thread.status, "idle");
    assert_eq!(snap.messages.len(), 1);
}

// MARK: ConnectClient tests

#[derive(Clone)]
struct ConnectState {
    secret: String,
    env_id: String,
    unlinked: Arc<Mutex<Vec<(String, String)>>>,
}

#[tokio::test]
async fn connect_client_pairing_heartbeat_list_and_unlink() {
    let state =
        ConnectState { secret: "connect-secret".into(), env_id: "env-a".into(), unlinked: Arc::new(Mutex::new(Vec::new())) };

    let app = Router::new()
        .route(
            "/pair/create",
            post(|Json(body): Json<Value>| async move {
                assert_eq!(body["environmentId"], "env-a");
                Json(json!({ "code": "ABCD-2345", "expiresAt": 1_700_000_300 }))
            }),
        )
        .route(
            "/pair/claim",
            post(|Json(body): Json<Value>| async move {
                if body["code"] == "EXPIRED" {
                    return (StatusCode::GONE, Json(json!({ "error": "Pairing code expired" }))).into_response();
                }
                Json(json!({
                    "peer": {
                        "environmentId": "env-b",
                        "name": "Linux Box",
                        "tunnelUrl": "https://linux.example.test",
                        "runners": ["codex"],
                        "online": true,
                        "lastSeen": 1_700_000_100
                    }
                }))
                .into_response()
            }),
        )
        .route(
            "/env/heartbeat",
            post(|State(st): State<ConnectState>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes| async move {
                if verify_headers(&st.secret, &st.env_id, &method, &uri, &headers, &body).is_err() {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" }))).into_response();
                }
                Json(json!({
                    "ok": true,
                    "peers": [{
                        "environmentId": "env-b",
                        "name": "Linux Box",
                        "tunnelUrl": "https://linux.example.test",
                        "runners": ["codex"],
                        "online": true,
                        "lastSeen": 1_700_000_200
                    }]
                }))
                .into_response()
            }),
        )
        .route(
            "/env/list",
            get(
                |State(st): State<ConnectState>,
                 Query(q): Query<HashMap<String, String>>,
                 method: Method,
                 uri: Uri,
                 headers: HeaderMap| async move {
                    if verify_headers(&st.secret, &st.env_id, &method, &uri, &headers, b"").is_err() {
                        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" }))).into_response();
                    }
                    assert_eq!(q.get("environmentId").map(String::as_str), Some("env-a"));
                    Json(json!({
                        "peers": [{
                            "environmentId": "env-b",
                            "name": "Linux Box",
                            "tunnelUrl": "https://linux.example.test",
                            "runners": ["codex"],
                            "online": false,
                            "lastSeen": 1_700_000_000
                        }]
                    }))
                    .into_response()
                },
            ),
        )
        .route(
            "/env/unlink",
            post(|State(st): State<ConnectState>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes| async move {
                if verify_headers(&st.secret, &st.env_id, &method, &uri, &headers, &body).is_err() {
                    return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" }))).into_response();
                }
                let json: Value = serde_json::from_slice(&body).unwrap();
                st.unlinked
                    .lock()
                    .unwrap()
                    .push((json["environmentId"].as_str().unwrap().into(), json["peerEnvironmentId"].as_str().unwrap().into()));
                Json(json!({ "ok": true })).into_response()
            }),
        )
        .with_state(state.clone());

    let addr = spawn_router(app).await;
    let client = ConnectClient::new(format!("http://{addr}"), Auth::new("env-a", "connect-secret"));

    let req = PairRequest {
        environment_id: "env-a".into(),
        name: "MacBook".into(),
        tunnel_url: "https://mac.example.test".into(),
        secret_hash: "hash-a".into(),
        secret: None,
        runners: vec!["claude".into()],
    };
    let pair = client.create_pair(&req).await.unwrap();
    assert_eq!(pair.code, "ABCD-2345");

    let peer: PeerInfo = client.claim_pair("ABCD-2345", &req).await.unwrap();
    assert_eq!(peer.environment_id, "env-b");
    assert!(peer.online);

    let expired = client.claim_pair("EXPIRED", &req).await.unwrap_err();
    assert_eq!(expired.to_string(), "That code is wrong or has run out. Get a new one on the other computer.");

    let peers = client
        .heartbeat(&HeartbeatRequest {
            environment_id: "env-a".into(),
            tunnel_url: "https://mac.example.test".into(),
            runners: vec!["claude".into()],
            name: Some("MacBook".into()),
        })
        .await
        .unwrap();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].environment_id, "env-b");

    let listed = client.list_peers("env-a").await.unwrap();
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].online);

    client.unlink("env-a", "env-b").await.unwrap();
    assert_eq!(state.unlinked.lock().unwrap().as_slice(), &[("env-a".into(), "env-b".into())]);
}

// MARK: RemoteClient, RemoteProvider & RemoteSyncTransport tests

#[derive(Clone)]
struct RemoteServerState {
    env_id: String,
    name: String,
    secret: String,
    page: Arc<Mutex<Page>>,
    recorded_methods: Arc<Mutex<Vec<String>>>,
}

async fn spawn_remote_server(env_id: &str, name: &str, secret: &str, initial_page: Page) -> (Environment, RemoteServerState) {
    let state = RemoteServerState {
        env_id: env_id.into(),
        name: name.into(),
        secret: secret.into(),
        page: Arc::new(Mutex::new(initial_page)),
        recorded_methods: Arc::new(Mutex::new(Vec::new())),
    };

    let app = Router::new()
        .route(
            "/v1/info",
            get(|State(st): State<RemoteServerState>, method: Method, uri: Uri, headers: HeaderMap| async move {
                if verify_headers(&st.secret, &st.env_id, &method, &uri, &headers, b"").is_err() {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                Json(EnvInfo {
                    id: st.env_id.clone(),
                    name: st.name.clone(),
                    runners: vec!["claude".into(), "codex".into()],
                    version: "0.9.0".into(),
                })
                .into_response()
            }),
        )
        .route(
            "/v1/rpc",
            post(|State(st): State<RemoteServerState>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes| async move {
                if verify_headers(&st.secret, &st.env_id, &method, &uri, &headers, &body).is_err() {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                let req: Value = serde_json::from_slice(&body).unwrap();
                let rpc_method = req["method"].as_str().unwrap().to_string();
                let params = req["params"].clone();
                st.recorded_methods.lock().unwrap().push(rpc_method.clone());

                let result = match rpc_method.as_str() {
                    "sync.get" => {
                        let page = st.page.lock().unwrap().clone();
                        json!({ "jsonrpc": "2.0", "id": req["id"], "result": page })
                    }
                    "sync.push" => {
                        let incoming: Page = serde_json::from_value(params["page"].clone()).unwrap();
                        let mut stored = st.page.lock().unwrap();
                        *stored = incoming.clone();
                        json!({ "jsonrpc": "2.0", "id": req["id"], "result": incoming })
                    }
                    "provider.start" => json!({
                        "jsonrpc": "2.0",
                        "id": req["id"],
                        "result": { "threadId": "remote-thread-1", "runId": "run-start" }
                    }),
                    "provider.send" => json!({
                        "jsonrpc": "2.0",
                        "id": req["id"],
                        "result": { "threadId": params["threadId"], "runId": "run-send" }
                    }),
                    "provider.show" | "provider.showWithActivity" => {
                        if params["threadId"] == "missing" {
                            json!({
                                "jsonrpc": "2.0",
                                "id": req["id"],
                                "error": { "code": -32004, "message": "Thread not found." }
                            })
                        } else {
                            json!({ "jsonrpc": "2.0", "id": req["id"], "result": sample_snapshot_json() })
                        }
                    }
                    "provider.read" | "provider.readWithActivity" => json!({
                        "jsonrpc": "2.0",
                        "id": req["id"],
                        "result": {
                            "snapshot": sample_snapshot_json(),
                            "earlier": { "kind": "position", "value": 42 }
                        }
                    }),
                    "provider.questions" => json!({
                        "jsonrpc": "2.0",
                        "id": req["id"],
                        "result": [{
                            "request": "req-q1",
                            "asked": [{
                                "id": "q1",
                                "question": "Proceed?",
                                "options": [{ "label": "Yes" }, { "label": "No" }],
                                "multiSelect": false
                            }]
                        }]
                    }),
                    "provider.configure" | "provider.archive" => json!({
                        "jsonrpc": "2.0",
                        "id": req["id"],
                        "result": true
                    }),
                    other => json!({
                        "jsonrpc": "2.0",
                        "id": req["id"],
                        "error": { "code": -32601, "message": format!("unknown method {other}") }
                    }),
                };
                Json(result).into_response()
            }),
        )
        .route(
            "/v1/events",
            get(|State(st): State<RemoteServerState>, method: Method, uri: Uri, headers: HeaderMap| async move {
                if verify_headers(&st.secret, &st.env_id, &method, &uri, &headers, b"").is_err() {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                let events = vec![
                    RemoteEvent::Ping,
                    RemoteEvent::SyncChanged { machine: st.env_id.clone(), clock: 12 },
                    RemoteEvent::ProviderEvent { thread_id: "remote-thread-1".into(), snapshot: sample_snapshot_json() },
                    RemoteEvent::RoundEvent { bot_id: "first".into(), round_id: "round-1".into(), outcome: Outcome::Completed },
                ];
                let sse_stream = stream::iter(events.into_iter().map(|ev| {
                    let payload = serde_json::to_string(&ev).unwrap();
                    Ok::<Event, std::convert::Infallible>(Event::default().data(payload))
                }));
                Sse::new(sse_stream).into_response()
            }),
        )
        .with_state(state.clone());

    let addr = spawn_router(app).await;
    let env = Environment {
        id: env_id.into(),
        name: name.into(),
        url: format!("http://{addr}"),
        secret: secret.into(),
        runners: vec!["claude".into(), "codex".into()],
        online: true,
        last_seen: 1_700_000_000,
        latency_ms: Some(5),
        trouble: None,
    };
    (env, state)
}

struct DummyLocalProvider;

impl Provider for DummyLocalProvider {
    fn can(&self) -> Capabilities {
        Capabilities { archives: false, other_computers: false, is_quick: true, images: false, asks_here: false }
    }

    fn start<'a>(&'a self, _new: NewThread<'a>) -> BoxFuture<'a, Result<Started>> {
        Box::pin(async { Ok(Started { thread_id: "local-thread".into(), run_id: Some("local-run".into()) }) })
    }

    fn send<'a>(
        &'a self, thread: &'a ThreadRef, _message: &'a str, _mode: Mode, _images: &'a [guccibot_core::chat_image::ChatImage],
    ) -> BoxFuture<'a, Result<Started>> {
        Box::pin(async move { Ok(Started { thread_id: thread.id.clone(), run_id: Some("local-send".into()) }) })
    }

    fn show<'a>(&'a self, _thread: &'a ThreadRef, _messages: usize) -> BoxFuture<'a, Result<Snapshot>> {
        Box::pin(async {
            Ok(Snapshot {
                thread: ThreadState {
                    status: "idle".into(),
                    latest_run_id: None,
                    title: Some("Local".into()),
                    archived: Some(false),
                    created_at: None,
                    created_by: None,
                    pending_request_count: None,
                    pending_background_tasks: None,
                },
                messages: vec![Message {
                    created_at: None,
                    role: "assistant".into(),
                    run_id: None,
                    text: "local reply".into(),
                    position: None,
                }],
                runs: vec![Run { run_id: "r".into(), status: "completed".into() }],
                activity: vec![],
            })
        })
    }

    fn questions<'a>(&'a self, _thread: &'a ThreadRef) -> BoxFuture<'a, Result<Vec<Question>>> {
        Box::pin(async { Ok(vec![]) })
    }

    fn configure<'a>(&'a self, _thread: &'a ThreadRef, _model: &'a BrainModel) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn archive<'a>(&'a self, _thread: &'a ThreadRef, _is_archived: bool) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn remote_client_info_rpc_and_sse_stream() {
    let initial = Page { machine: "env-remote".into(), version: 1, ..Page::default() };
    let (env, _) = spawn_remote_server("env-remote", "Build Server", "s3cr3t", initial).await;
    let client = RemoteClient::new(env);

    let info = client.info().await.unwrap();
    assert_eq!(info.id, "env-remote");
    assert_eq!(info.name, "Build Server");
    assert_eq!(info.runners, vec!["claude", "codex"]);

    let mut stream = client.subscribe().await.unwrap();
    let mut received = Vec::new();
    while let Some(event) = stream.next().await {
        received.push(event);
    }
    assert_eq!(received.len(), 4);
    assert_eq!(received[0], RemoteEvent::Ping);
    assert_eq!(received[1], RemoteEvent::SyncChanged { machine: "env-remote".into(), clock: 12 });
    assert!(matches!(received[2], RemoteEvent::ProviderEvent { ref thread_id, .. } if thread_id == "remote-thread-1"));
    assert_eq!(
        received[3],
        RemoteEvent::RoundEvent { bot_id: "first".into(), round_id: "round-1".into(), outcome: Outcome::Completed }
    );
}

#[tokio::test]
async fn remote_provider_routes_methods_and_handles_offline_or_unknown() {
    let (online_env, server_state) = spawn_remote_server("env-online", "Studio", "secret-1", Page::default()).await;
    let offline_env = Environment { online: false, id: "env-offline".into(), name: "Asleep Mac".into(), ..online_env.clone() };

    let mut map = HashMap::new();
    map.insert(online_env.id.clone(), RemoteClient::new(online_env));
    map.insert(offline_env.id.clone(), RemoteClient::new(offline_env));
    let provider = RemoteProvider::new(Arc::new(RwLock::new(map)), Some(Arc::new(DummyLocalProvider)));

    assert_eq!(
        provider.can(),
        Capabilities { archives: true, other_computers: true, is_quick: true, images: true, asks_here: true }
    );

    let model = test_model();
    // start falls back to local when default_environment is not set
    let local_started =
        provider.start(NewThread { folder: Path::new("/tmp"), title: "Local", model: &model, message: "hi" }).await.unwrap();
    assert_eq!(local_started.thread_id, "local-thread");

    // start_on explicitly routes to remote
    let remote_started = provider
        .start_on("env-online", NewThread { folder: Path::new("/repo"), title: "Remote", model: &model, message: "hello" })
        .await
        .unwrap();
    assert_eq!(remote_started.thread_id, "remote-thread-1");

    let remote_thread = ThreadRef { id: "remote-thread-1".into(), environment: Some("env-online".into()) };
    let sent = provider.send(&remote_thread, "ping", Mode::Queue, &[]).await.unwrap();
    assert_eq!(sent.run_id.as_deref(), Some("run-send"));

    let shown = provider.show_with_activity(&remote_thread, 20).await.unwrap();
    assert_eq!(shown.messages[0].text, "Hello from remote");
    assert_eq!(
        shown.activity,
        vec![ActivityStep { run: "run-1".into(), id: "step-1".into(), tool: Tool::Read, status: Status::Succeeded }]
    );

    let page = provider.read_with_activity(&remote_thread, 10, Some(Before::Position(50))).await.unwrap();
    assert!(matches!(page.earlier, Some(Before::Position(42))));
    assert_eq!(page.snapshot.activity.len(), 1);

    let questions = provider.questions(&remote_thread).await.unwrap();
    assert_eq!(questions.len(), 1);
    assert_eq!(questions[0].request, "req-q1");
    assert_eq!(questions[0].asked[0].question, "Proceed?");

    provider.configure(&remote_thread, &model).await.unwrap();
    provider.archive(&remote_thread, true).await.unwrap();

    // Local thread routes to local fallback
    let local_thread = ThreadRef { id: "local-thread".into(), environment: None };
    let local_snap = provider.show(&local_thread, 5).await.unwrap();
    assert_eq!(local_snap.messages[0].text, "local reply");

    // Missing remote thread maps to Error::MissingThread
    let missing_thread = ThreadRef { id: "missing".into(), environment: Some("env-online".into()) };
    assert!(matches!(provider.show(&missing_thread, 5).await, Err(Error::MissingThread(_))));

    // Unknown environment returns clear plain-word Unreachable error
    let unknown_thread = ThreadRef { id: "t1".into(), environment: Some("env-missing".into()) };
    let err = provider.show(&unknown_thread, 5).await.unwrap_err();
    assert!(matches!(err, Error::Unreachable(_)));
    assert!(err.to_string().contains("env-missing"));

    // Offline environment returns clear plain-word Unreachable error
    let offline_thread = ThreadRef { id: "t1".into(), environment: Some("env-offline".into()) };
    let err = provider.show(&offline_thread, 5).await.unwrap_err();
    assert!(matches!(err, Error::Unreachable(_)));
    assert!(err.to_string().contains("Asleep Mac"));

    let methods = server_state.recorded_methods.lock().unwrap().clone();
    assert!(methods.contains(&"provider.start".to_string()));
    assert!(methods.contains(&"provider.send".to_string()));
    assert!(methods.contains(&"provider.showWithActivity".to_string()));
    assert!(methods.contains(&"provider.readWithActivity".to_string()));
    assert!(methods.contains(&"provider.questions".to_string()));
    assert!(methods.contains(&"provider.configure".to_string()));
    assert!(methods.contains(&"provider.archive".to_string()));
}

const SECRET: &str = "top-secret-key";

/// It's in plain words, and safe to show.
fn plain(error: &Error) -> String {
    let words = error.to_string();
    let technical = [SECRET, "http://", "HTTP", "error sending", "directory", "{", "<"];
    assert!(technical.iter().all(|it| !words.contains(it)), "{words}");
    words
}

/// Where nothing listens.
async fn nowhere() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    format!("http://{}", listener.local_addr().unwrap())
}

#[tokio::test]
async fn a_computer_that_refuses_is_not_one_that_is_off() {
    let (env, _) = spawn_remote_server("env-a", "Studio", SECRET, Ledger { machine: "a".into(), ..Ledger::new() }.page()).await;
    let changed = RemoteClient::new(Environment { secret: format!("{SECRET}-old"), ..env.clone() });
    for error in [
        changed.info().await.unwrap_err(),
        changed.sync_get().await.unwrap_err(),
        changed.subscribe().await.err().expect("it's refused"),
    ] {
        assert_eq!(Trouble::from(&error), Trouble::Refused, "{error:?}");
        assert!(plain(&error).starts_with("Studio doesn't accept this secret."));
    }
    let off = RemoteClient::new(Environment { url: nowhere().await, ..env.clone() });
    for error in [off.info().await.unwrap_err(), off.sync_get().await.unwrap_err(), off.subscribe().await.err().unwrap()] {
        assert_eq!(Trouble::from(&error), Trouble::Unreachable, "{error:?}");
        assert!(plain(&error).starts_with("I couldn't reach Studio."));
    }
    // A tunnel whose computer is off answers with a page of its own.
    let page = || async { (StatusCode::from_u16(530).unwrap(), "<html>error 1033</html>").into_response() };
    let tunnel = spawn_router(Router::new().fallback(page)).await;
    let error = RemoteClient::new(Environment { url: format!("http://{tunnel}"), ..env }).info().await.unwrap_err();
    assert_eq!(Trouble::from(&error), Trouble::Unreachable);
    plain(&error);
}

#[tokio::test]
async fn a_wrong_address_says_what_to_check() {
    let probe = async |url: &str| plain(&RemoteClient::probe_health(url).await.unwrap_err());
    for typed in [SECRET, "studio.local:3789", "ftp://studio.local", "http://", &format!("http://me:{SECRET}@studio.local")] {
        assert!(probe(typed).await.starts_with("Enter the whole address"), "{typed}");
    }
    assert!(probe(&format!("{}/{SECRET}", nowhere().await)).await.starts_with("I couldn't reach 127.0.0.1."));
    // A Connect server also answers there.
    let other = spawn_router(Router::new().route("/health", get(|| async { Json(json!({"ok": true})) }))).await;
    for place in ["", "/nothing/here"] {
        assert!(probe(&format!("http://{other}{place}")).await.contains("GucciBot isn't running there"));
    }
}

#[tokio::test]
async fn a_connect_server_never_speaks_for_itself() {
    let request = PairRequest {
        environment_id: "env-a".into(),
        name: "Studio".into(),
        tunnel_url: String::new(),
        secret_hash: "hash".into(),
        secret: None,
        runners: vec![],
    };
    let claim = async |url: String| {
        let client = ConnectClient::new(url, Auth::new("env-a", SECRET));
        plain(&client.claim_pair("ABC234", &request).await.unwrap_err())
    };
    for (status, body, words) in [
        (404, json!({"error": "Pairing code not found"}), "That code is wrong or has run out."),
        (404, json!({"error": "Not found"}), "That address isn't a Connect server."),
        (400, json!({"error": "Cannot pair an environment with itself"}), "That code is from this computer."),
        (500, json!({"error": format!("{{\"secret\": \"{SECRET}\"}}")}), "The Connect server couldn't do that (error 500)."),
        (503, json!(null), "The Connect server isn't available right now."),
        (200, json!({"ok": true}), "That address isn't a Connect server."),
    ] {
        let answer = move || async move { (StatusCode::from_u16(status).unwrap(), Json(body)) };
        let server = spawn_router(Router::new().route("/pair/claim", post(answer))).await;
        assert!(claim(format!("http://{server}")).await.starts_with(words), "{status}");
    }
    assert!(claim(nowhere().await).await.starts_with("I couldn't reach the Connect server."));
    assert!(claim("connect.example.com".into()).await.starts_with("That address isn't a Connect server."));
}

// MARK: Expanded Ledger sync & RemoteSyncTransport tests

#[test]
fn ledger_backward_compat_and_reasoning_rounds_sync() {
    // 1. Deserialize an older Page JSON that predates `reasoning` and `rounds` on Card.
    let legacy_page_json = json!({
        "version": 1,
        "machine": "legacy-mac",
        "cards": [{
            "id": "first",
            "name": { "value": "GucciBot", "stamp": { "at": 10, "by": "legacy-mac" } },
            "job": { "value": "Helper", "stamp": { "at": 10, "by": "legacy-mac" } },
            "voice": { "value": "Harper", "stamp": { "at": 10, "by": "legacy-mac" } },
            "color": { "value": 1, "stamp": { "at": 10, "by": "legacy-mac" } },
            "icon": { "value": null, "stamp": { "at": 10, "by": "legacy-mac" } },
            "made": { "at": 10, "by": "legacy-mac" }
        }]
    });
    let legacy_page: Page = serde_json::from_value(legacy_page_json).expect("legacy page deserializes");
    assert_eq!(legacy_page.cards[0].reasoning.value, None);
    assert!(legacy_page.cards[0].rounds.value.is_empty());

    // 2. Sync reasoning & rounds between Machine A and Machine B while preserving local-only folders & computer.
    let mut bot_a = Profile::new("GucciBot", "Harper");
    bot_a.id = "first".into();
    bot_a.reasoning = Some("high".into());
    bot_a.rounds = vec![Round::new("PR check", Source::PullRequests, 30, 1_000).unwrap()];
    bot_a.folders = vec!["/Users/alice/repo-a".into()];
    bot_a.computer = Some(Computer::FullAccess);

    let roster_a = Roster::new(bot_a);
    let mut ledger_a = Ledger { machine: "mac-a".into(), ..Ledger::new() };
    assert!(ledger_a.observe(&roster_a, &HashMap::new(), 1_000));
    let page_a = ledger_a.page();

    let mut bot_b = Profile::new("GucciBot", "Harper");
    bot_b.id = "first".into();
    bot_b.folders = vec!["/home/bob/local-only".into()];
    bot_b.computer = Some(Computer::WorkspaceOnly);
    let mut roster_b = Roster::new(bot_b);
    let mut ledger_b = Ledger { machine: "linux-b".into(), ..Ledger::new() };
    assert!(ledger_b.observe(&roster_b, &HashMap::new(), 500));

    assert!(ledger_b.merge(&page_a));
    let steps = ledger_b.plan(&roster_b);
    let changed = steps.into_iter().find_map(|step| match step {
        Step::Change(bot) => Some(bot),
        _ => None,
    });
    let updated = changed.expect("should emit Step::Change for reasoning + rounds");
    assert_eq!(updated.reasoning.as_deref(), Some("high"));
    assert_eq!(updated.rounds.len(), 1);
    assert_eq!(updated.rounds[0].name, "PR check");
    // Local-only fields remain untouched!
    assert_eq!(updated.folders, vec!["/home/bob/local-only".to_string()]);
    assert_eq!(updated.computer, Some(Computer::WorkspaceOnly));

    // Apply update to roster_b and confirm no further change is observed.
    *roster_b.get_mut("first").unwrap() = updated;
    assert!(!ledger_b.observe(&roster_b, &HashMap::new(), 2_000));
}

#[tokio::test]
async fn remote_sync_transport_gathers_and_publishes() {
    let mut bot = Profile::new("GucciBot", "Harper");
    bot.id = "first".into();
    bot.reasoning = Some("medium".into());
    let roster = Roster::new(bot);
    let mut ledger = Ledger { machine: "peer-1".into(), ..Ledger::new() };
    ledger.observe(&roster, &HashMap::new(), 1_000);
    let peer_page = ledger.page();

    let (online_env, server_state) = spawn_remote_server("peer-1", "Peer One", "sync-secret", peer_page.clone()).await;
    let offline_env = Environment { id: "peer-2".into(), name: "Peer Two".into(), online: false, ..online_env.clone() };

    let transport = RemoteSyncTransport::new(vec![RemoteClient::new(online_env), RemoteClient::new(offline_env)]);

    let gathered = transport.gather().await.unwrap();
    assert_eq!(gathered.len(), 1);
    assert_eq!(gathered[0].0.environment, "peer-1");
    assert_eq!(gathered[0].0.label, "Peer One");
    assert_eq!(gathered[0].1.cards[0].reasoning.value.as_deref(), Some("medium"));

    let mut local_page = peer_page;
    local_page.machine = "local-machine".into();
    transport.publish(&local_page).await.unwrap();
    assert_eq!(server_state.page.lock().unwrap().machine, "local-machine");
}
