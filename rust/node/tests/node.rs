//! End-to-end integration tests for `guccibot-node` HTTP/SSE server, `RemoteClient`, `RemoteProvider`, and `tunnel`.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::Path,
    sync::{Arc, Mutex, RwLock},
    time::{Duration, Instant},
};

use futures_util::{StreamExt, future::BoxFuture};
use guccibot_core::{
    Error, Result,
    activity::{Status, Step as ActivityStep, Tool},
    brain_model::BrainModel,
    chat_image::ChatImage,
    client::{Asked, Choice, Message, Question, Run, Snapshot, Started, ThreadState},
    connection::Mode,
    environments::{Environment, RemoteEvent},
    orders::ThreadRef,
    provider::{Before, Capabilities, MessagePage, NewThread, Provider},
    remote::{RemoteClient, RemoteProvider},
    roster::{Profile, Roster},
    rounds::Outcome,
    sync::Ledger,
};
use guccibot_node::{
    config::{self, LEDGER_FILE},
    server::{NodeStateBuilder, RunningServer, start_server},
    tunnel::parse_quick_tunnel_url,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::time::timeout;

#[derive(Default)]
struct MockProvider {
    calls: Mutex<Vec<String>>,
    configured_models: Mutex<Vec<(String, String)>>,
    archived: Mutex<Vec<(String, bool)>>,
    sent_images: Mutex<Vec<usize>>,
}

impl MockProvider {
    fn record(&self, name: &str) {
        self.calls.lock().unwrap().push(name.to_string());
    }

    fn sample_snapshot(with_activity: bool) -> Snapshot {
        Snapshot {
            thread: ThreadState {
                status: "idle".into(),
                latest_run_id: Some("run-1".into()),
                title: Some("Node thread".into()),
                archived: Some(false),
                created_at: Some("2026-01-01T00:00:00Z".into()),
                created_by: Some("user".into()),
                pending_request_count: Some(0),
                pending_background_tasks: None,
            },
            messages: vec![Message {
                created_at: Some("2026-01-01T00:00:01Z".into()),
                role: "assistant".into(),
                run_id: Some("run-1".into()),
                text: "Hello from guccibot-node".into(),
                position: Some(1),
            }],
            runs: vec![Run { run_id: "run-1".into(), status: "completed".into() }],
            activity: if with_activity {
                vec![ActivityStep { run: "run-1".into(), id: "step-1".into(), tool: Tool::Command, status: Status::Succeeded }]
            } else {
                Vec::new()
            },
        }
    }
}

impl Provider for MockProvider {
    fn can(&self) -> Capabilities {
        Capabilities { archives: true, other_computers: false, is_quick: true, images: true, asks_here: true }
    }

    fn start<'a>(&'a self, new: NewThread<'a>) -> BoxFuture<'a, Result<Started>> {
        self.record("start");
        let title = new.title.to_string();
        Box::pin(async move { Ok(Started { thread_id: format!("thread-{title}"), run_id: Some("run-start".into()) }) })
    }

    fn send<'a>(
        &'a self, thread: &'a ThreadRef, _message: &'a str, _mode: Mode, images: &'a [ChatImage],
    ) -> BoxFuture<'a, Result<Started>> {
        self.record("send");
        self.sent_images.lock().unwrap().push(images.len());
        let id = thread.id.clone();
        Box::pin(async move { Ok(Started { thread_id: id, run_id: Some("run-send".into()) }) })
    }

    fn show<'a>(&'a self, thread: &'a ThreadRef, _messages: usize) -> BoxFuture<'a, Result<Snapshot>> {
        self.record("show");
        let id = thread.id.clone();
        Box::pin(async move {
            if id == "missing" {
                return Err(Error::MissingThread("Thread not found on node.".into()));
            }
            Ok(Self::sample_snapshot(false))
        })
    }

    fn show_with_activity<'a>(&'a self, thread: &'a ThreadRef, _limit: usize) -> BoxFuture<'a, Result<Snapshot>> {
        self.record("show_with_activity");
        let id = thread.id.clone();
        Box::pin(async move {
            if id == "missing" {
                return Err(Error::MissingThread("Thread not found on node.".into()));
            }
            Ok(Self::sample_snapshot(true))
        })
    }

    fn read<'a>(&'a self, _thread: &'a ThreadRef, _limit: usize, before: Option<Before>) -> BoxFuture<'a, Result<MessagePage>> {
        self.record("read");
        let earlier = match before {
            Some(Before::Position(pos)) => Some(Before::Position(pos - 10)),
            _ => Some(Before::Position(42)),
        };
        Box::pin(async move { Ok(MessagePage { snapshot: Self::sample_snapshot(false), earlier }) })
    }

    fn read_with_activity<'a>(
        &'a self, _thread: &'a ThreadRef, _limit: usize, before: Option<Before>,
    ) -> BoxFuture<'a, Result<MessagePage>> {
        self.record("read_with_activity");
        let earlier = match before {
            Some(Before::Position(pos)) => Some(Before::Position(pos - 5)),
            _ => Some(Before::Position(24)),
        };
        Box::pin(async move { Ok(MessagePage { snapshot: Self::sample_snapshot(true), earlier }) })
    }

    fn questions<'a>(&'a self, _thread: &'a ThreadRef) -> BoxFuture<'a, Result<Vec<Question>>> {
        self.record("questions");
        Box::pin(async {
            Ok(vec![Question {
                request: "req-q1".into(),
                asked: vec![Asked {
                    id: "q1".into(),
                    question: "Deploy to production?".into(),
                    options: vec![Choice { label: "Yes".into() }, Choice { label: "No".into() }],
                    multi_select: false,
                }],
            }])
        })
    }

    fn configure<'a>(&'a self, thread: &'a ThreadRef, model: &'a BrainModel) -> BoxFuture<'a, Result<()>> {
        self.record("configure");
        self.configured_models.lock().unwrap().push((thread.id.clone(), model.id()));
        Box::pin(async { Ok(()) })
    }

    fn archive<'a>(&'a self, thread: &'a ThreadRef, is_archived: bool) -> BoxFuture<'a, Result<()>> {
        self.record("archive");
        self.archived.lock().unwrap().push((thread.id.clone(), is_archived));
        Box::pin(async { Ok(()) })
    }
}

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

struct TestNode {
    server: RunningServer,
    env: Environment,
    provider: Arc<MockProvider>,
    dir: TempDir,
    approvals: Arc<Mutex<Vec<String>>>,
    secrets: Arc<Mutex<Vec<String>>>,
}

async fn boot_test_node() -> TestNode {
    let dir = TempDir::new().unwrap();
    let env_id = "node-linux-vm";
    let secret = "super-secret-node-key";
    let provider = Arc::new(MockProvider::default());
    let ledger = config::load_or_create_ledger(dir.path(), env_id).unwrap();

    let approvals = Arc::new(Mutex::new(Vec::new()));
    let approvals_cb = Arc::clone(&approvals);
    let secrets = Arc::new(Mutex::new(Vec::new()));
    let secrets_cb = Arc::clone(&secrets);

    let state = NodeStateBuilder::new(env_id, "Linux VM", secret, provider.clone(), ledger)
        .runners(vec!["claude".into(), "codex".into()])
        .data_dir(dir.path())
        .keepalive(Duration::from_secs(30))
        .round_handler(Arc::new(|_bot_id, _round_id, _params| Box::pin(async { Ok(Outcome::Completed) })))
        .approval_handler(Arc::new(move |req_id, _params| {
            approvals_cb.lock().unwrap().push(req_id);
            Box::pin(async { Ok(()) })
        }))
        .secret_handler(Arc::new(move |req_id, _params| {
            secrets_cb.lock().unwrap().push(req_id);
            Box::pin(async { Ok(()) })
        }))
        .build();

    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let server = start_server(addr, state).await.unwrap();
    let env = Environment {
        id: env_id.into(),
        name: "Linux VM".into(),
        url: server.url(),
        secret: secret.into(),
        runners: vec!["claude".into(), "codex".into()],
        online: true,
        last_seen: 1_700_000_000,
        latency_ms: Some(2),
        trouble: None,
    };
    TestNode { server, env, provider, dir, approvals, secrets }
}

#[tokio::test]
async fn health_is_unauthenticated_and_v1_rejects_unauthorized_requests() {
    let node = boot_test_node().await;
    let http = reqwest::Client::new();

    // GET /health succeeds without auth headers
    let health = http.get(format!("{}/health", node.server.url())).send().await.unwrap();
    assert_eq!(health.status(), 200);
    let body: Value = health.json().await.unwrap();
    assert_eq!(body["ok"], true);
    assert_eq!(body["id"], "node-linux-vm");

    // Unauthenticated /v1/* endpoints return 401
    let resp_info = http.get(format!("{}/v1/info", node.server.url())).send().await.unwrap();
    assert_eq!(resp_info.status(), 401);

    let resp_rpc = http
        .post(format!("{}/v1/rpc", node.server.url()))
        .json(&json!({ "jsonrpc": "2.0", "id": "1", "method": "sync.get", "params": {} }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp_rpc.status(), 401);

    let resp_events = http.get(format!("{}/v1/events", node.server.url())).send().await.unwrap();
    assert_eq!(resp_events.status(), 401);

    // Wrong secret rejected via RemoteClient
    let wrong_secret_client = RemoteClient::new(Environment { secret: "wrong-secret".into(), ..node.env.clone() });
    assert!(wrong_secret_client.info().await.is_err());
    assert!(wrong_secret_client.sync_get().await.is_err());
    assert!(wrong_secret_client.subscribe().await.is_err());

    // Wrong environment ID rejected via RemoteClient
    let wrong_env_client = RemoteClient::new(Environment { id: "other-env".into(), ..node.env.clone() });
    assert!(wrong_env_client.info().await.is_err());

    node.server.shutdown().await.unwrap();
}

#[tokio::test]
async fn remote_client_info_sync_and_live_sse_events() {
    let node = boot_test_node().await;
    let client = RemoteClient::new(node.env.clone());

    // 1. GET /v1/info
    let info = client.info().await.unwrap();
    assert_eq!(info.id, "node-linux-vm");
    assert_eq!(info.name, "Linux VM");
    assert_eq!(info.runners, vec!["claude", "codex"]);
    assert!(!info.version.is_empty());

    // 2. Initial sync.get
    let initial = client.sync_get().await.unwrap();
    assert_eq!(initial.machine, "node-linux-vm");
    assert!(initial.cards.is_empty());

    // 3. Subscribe to SSE stream (receives immediate initial Ping)
    let mut events = client.subscribe().await.unwrap();
    let first = timeout(Duration::from_millis(500), events.next()).await.expect("initial SSE ping").unwrap();
    assert_eq!(first, RemoteEvent::Ping);

    // 4. Push a peer Page with a bot card and verify live SyncChanged arrives in <500ms
    let mut peer_bot = Profile::new("DeployBot", "Harper");
    peer_bot.id = "bot-deploy".into();
    peer_bot.job = "Deploy releases".into();
    let roster = Roster::new(peer_bot);
    let mut peer_ledger = Ledger { machine: "macbook-pro".into(), clock: 1, ..Ledger::new() };
    assert!(peer_ledger.observe(&roster, &HashMap::new(), 1_700_000_500));
    let peer_page = peer_ledger.page();

    let started = Instant::now();
    let merged = client.sync_push(&peer_page).await.unwrap();
    assert_eq!(merged.machine, "node-linux-vm");
    assert_eq!(merged.cards.len(), 1);
    assert_eq!(merged.cards[0].id, "bot-deploy");
    assert_eq!(merged.cards[0].name.value, "DeployBot");

    let sse_event = timeout(Duration::from_millis(500), events.next())
        .await
        .expect("SyncChanged should arrive within 500ms")
        .expect("SSE stream should stay open");
    assert!(started.elapsed() < Duration::from_millis(500));
    assert_eq!(sse_event, RemoteEvent::SyncChanged { machine: "node-linux-vm".into(), clock: 1_700_000_500 });

    // 5. Verify ledger was persisted to disk in data_dir
    let persisted_bytes = std::fs::read(node.dir.path().join(LEDGER_FILE)).unwrap();
    let persisted: Ledger = serde_json::from_slice(&persisted_bytes).unwrap();
    assert_eq!(persisted.cards.len(), 1);
    assert_eq!(persisted.cards[0].id, "bot-deploy");

    // 6. Verify round.run broadcasts RemoteEvent::RoundEvent + approval.reply & secret.reply hit handlers
    let round_resp: Value = client.rpc("round.run", json!({ "botId": "bot-deploy", "roundId": "round-42" })).await.unwrap();
    assert_eq!(round_resp["ok"], true);
    let round_ev = timeout(Duration::from_millis(500), events.next()).await.expect("RoundEvent within 500ms").unwrap();
    assert_eq!(
        round_ev,
        RemoteEvent::RoundEvent { bot_id: "bot-deploy".into(), round_id: "round-42".into(), outcome: Outcome::Completed }
    );

    let approval_resp: Value = client.rpc("approval.reply", json!({ "requestId": "appr-1", "decision": "allow" })).await.unwrap();
    assert_eq!(approval_resp["ok"], true);
    assert_eq!(node.approvals.lock().unwrap().as_slice(), &["appr-1"]);

    let secret_resp: Value = client.rpc("secret.reply", json!({ "requestId": "sec-1", "value": "tok_123" })).await.unwrap();
    assert_eq!(secret_resp["ok"], true);
    assert_eq!(node.secrets.lock().unwrap().as_slice(), &["sec-1"]);

    drop(events);
    node.server.shutdown().await.unwrap();
}

#[tokio::test]
async fn remote_provider_exercises_all_provider_rpc_methods() {
    let node = boot_test_node().await;

    let mut clients = HashMap::new();
    clients.insert(node.env.id.clone(), RemoteClient::new(node.env.clone()));
    let remote = RemoteProvider::new(Arc::new(RwLock::new(clients)), None).with_default_environment(node.env.id.clone());

    let model = test_model();

    // provider.start
    let started = remote
        .start_on(&node.env.id, NewThread { folder: Path::new("/srv/app"), title: "alpha", model: &model, message: "hello" })
        .await
        .unwrap();
    assert_eq!(started.thread_id, "thread-alpha");
    assert_eq!(started.run_id.as_deref(), Some("run-start"));

    let thread = ThreadRef { id: started.thread_id.clone(), environment: Some(node.env.id.clone()) };

    // provider.send (with image attachment)
    let png = ChatImage { name: "shot.png".into(), mime_type: "image/png", data: Arc::from([0x89u8, b'P', b'N', b'G']) };
    let sent = remote.send(&thread, "check this", Mode::Restart, &[png]).await.unwrap();
    assert_eq!(sent.thread_id, "thread-alpha");
    assert_eq!(sent.run_id.as_deref(), Some("run-send"));
    assert_eq!(node.provider.sent_images.lock().unwrap().as_slice(), &[1]);

    // provider.show
    let shown = remote.show(&thread, 20).await.unwrap();
    assert_eq!(shown.messages[0].text, "Hello from guccibot-node");
    assert!(shown.activity.is_empty());

    // provider.show_with_activity
    let shown_act = remote.show_with_activity(&thread, 20).await.unwrap();
    assert_eq!(shown_act.activity.len(), 1);
    assert_eq!(shown_act.activity[0].tool, Tool::Command);

    // provider.read
    let page = remote.read(&thread, 15, Some(Before::Position(50))).await.unwrap();
    assert!(matches!(page.earlier, Some(Before::Position(40))));
    assert!(page.snapshot.activity.is_empty());

    // provider.read_with_activity
    let page_act = remote.read_with_activity(&thread, 15, Some(Before::Position(50))).await.unwrap();
    assert!(matches!(page_act.earlier, Some(Before::Position(45))));
    assert_eq!(page_act.snapshot.activity.len(), 1);

    // provider.questions
    let questions = remote.questions(&thread).await.unwrap();
    assert_eq!(questions.len(), 1);
    assert_eq!(questions[0].request, "req-q1");
    assert_eq!(questions[0].asked[0].question, "Deploy to production?");
    assert_eq!(questions[0].asked[0].options.len(), 2);

    // provider.configure
    remote.configure(&thread, &model).await.unwrap();
    assert_eq!(node.provider.configured_models.lock().unwrap().as_slice(), &[("thread-alpha".into(), model.id())]);

    // provider.archive
    remote.archive(&thread, true).await.unwrap();
    assert_eq!(node.provider.archived.lock().unwrap().as_slice(), &[("thread-alpha".into(), true)]);

    // Missing thread maps to Error::MissingThread
    let missing = ThreadRef { id: "missing".into(), environment: Some(node.env.id.clone()) };
    assert!(matches!(remote.show(&missing, 10).await, Err(Error::MissingThread(_))));

    let calls = node.provider.calls.lock().unwrap().clone();
    for expected in
        ["start", "send", "show", "show_with_activity", "read", "read_with_activity", "questions", "configure", "archive"]
    {
        assert!(calls.iter().any(|c| c == expected), "expected provider call `{expected}` in {calls:?}");
    }

    node.server.shutdown().await.unwrap();
}

#[test]
fn parse_quick_tunnel_url_extracts_trycloudflare_urls() {
    let banner_line = "2026-04-01T12:00:00Z INF |  https://copper-falcon-42.trycloudflare.com                            |";
    assert_eq!(parse_quick_tunnel_url(banner_line).as_deref(), Some("https://copper-falcon-42.trycloudflare.com"));

    let trailing_punct = "Your quick Tunnel has been created! Visit it at: https://warm-breeze.trycloudflare.com/ (ready)";
    assert_eq!(parse_quick_tunnel_url(trailing_punct).as_deref(), Some("https://warm-breeze.trycloudflare.com"));

    assert_eq!(parse_quick_tunnel_url("2026-04-01T12:00:00Z INF Registered tunnel connection"), None);
    assert_eq!(parse_quick_tunnel_url("https://trycloudflare.com"), None);
    assert_eq!(parse_quick_tunnel_url("https://.trycloudflare.com"), None);
    assert_eq!(parse_quick_tunnel_url("https://-bad.trycloudflare.com"), None);
    assert_eq!(parse_quick_tunnel_url("https://example.com/fake.trycloudflare.com"), None);
}
