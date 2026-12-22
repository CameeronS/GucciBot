//! The connections to T3 Code and to the user's other computers, as Plugins shows them.

use std::convert::Infallible;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, Uri},
    response::{
        IntoResponse, Response,
        sse::{Event, Sse},
    },
    routing::{get, post},
};
use futures_util::{StreamExt, stream};
use guccibot_core::environments::{
    Auth, EnvironmentSummary, HEADER_ENV, HEADER_NONCE, HEADER_SIG, HEADER_TS, SignedHeaders, Trouble,
};
use tokio::net::TcpListener;

use super::*;

// MARK: T3 Code

const SIGN_IN: &str = "support/t3-code-sign-in.json";

/// Opened with this as the saved sign-in.
async fn signed_in_with(saved: Option<Value>) -> World {
    let mut world = World::new(|_, _| done("Quick.")).await;
    let file = world.folder.path().join(SIGN_IN);
    match saved {
        Some(saved) => write(file, saved.to_string()),
        None => fs::remove_file(file).unwrap(),
    }
    world.open();
    world.wait("the start", View::can_submit).await;
    world
}

/// The pages the browser was asked to open, as the fields in their addresses.
fn pages(world: &World) -> Vec<HashMap<String, String>> {
    let changes = world.changes.lock().unwrap();
    let opened = changes.iter().filter_map(|change| if let Change::Open(page) = change { Some(page) } else { None });
    opened.map(|page| url::Url::parse(page).unwrap().query_pairs().into_owned().collect()).collect()
}

fn is_saved(world: &World) -> bool {
    world.folder.path().join(SIGN_IN).exists()
}

#[tokio::test]
async fn giving_up_on_the_browser_leaves_room_for_another_try() {
    let world = signed_in_with(None).await;
    world.act(Act::Connect);
    world.until("the page", || pages(&world).len() == 1).await;
    world.wait("the wait", |view| view.is_connecting).await;
    world.act(Act::CancelConnect);
    let view = world.wait("no more waiting", |view| !view.is_connecting).await;
    assert_eq!((view.is_connected, &view.connection_problem, &view.problem), (false, &None, &None));
    let answer = |page: &HashMap<String, String>, what: &str| format!("{}?{what}&state={}", page["redirect_uri"], page["state"]);
    // Nobody listens to that page any more.
    assert!(reqwest::get(answer(&pages(&world)[0], "code=yes")).await.is_err());

    world.act(Act::Connect);
    world.until("the next page", || pages(&world).len() == 2).await;
    reqwest::get(answer(&pages(&world)[1], "error=access_denied")).await.unwrap();
    let view = world.wait("the refusal", |view| view.connection_problem.is_some()).await;
    assert_eq!(view.connection_problem.as_deref(), Some("You didn't approve GucciBot."));
    assert!(!view.is_connecting && view.problem.is_none() && !is_saved(&world));

    world.act(Act::Connect);
    world.until("the last page", || pages(&world).len() == 3).await;
    assert_eq!(world.wait("the wait", |view| view.is_connecting).await.connection_problem, None);
    reqwest::get(answer(&pages(&world)[2], "code=yes")).await.unwrap();
    let view = world.wait("the connection", |view| view.is_connected && !view.is_connecting).await;
    assert!(view.connection_problem.is_none() && is_saved(&world));
}

#[tokio::test]
async fn without_t3_code_it_says_to_open_it() {
    let mut world = signed_in_with(None).await;
    fs::remove_file(world.folder.path().join("t3home/userdata/server-runtime.json")).unwrap();
    world.act(Act::Connect);
    let is_told = |view: &View| view.connection_problem.as_deref().is_some_and(|it| it.starts_with("T3 Code isn't running"));
    let view = world.wait("why not", is_told).await;
    assert!(!view.is_connecting && view.problem.is_none() && pages(&world).is_empty());

    // Also at the start, when the user connected before.
    write(world.folder.path().join(SIGN_IN), json!({"token": "test", "expires": 4e9}).to_string());
    world.open();
    assert!(is_told(&world.wait("the start", View::can_submit).await) && is_saved(&world));
}

#[tokio::test]
async fn disconnecting_forgets_the_sign_in_and_bots_carry_on_through_the_command() {
    let mut world = signed_in_with(Some(json!({"token": "test", "expires": 4e9}))).await;
    assert!(world.say("First").await.is_connected);
    world.act(Act::DisconnectT3);
    let view = world.wait("no connection", |view| !view.is_connected).await;
    assert!(view.connection_problem.is_none() && view.problem.is_none() && !is_saved(&world));
    let view = world.say("Second").await;
    assert_eq!(texts(&view), ["First", "Quick.", "Second", "Got it the slower way."]);
    assert!(world.sent_to("main").iter().all(|message| !message.contains("Second")));
    assert!(view.connection_problem.is_none(), "it's what the user wanted");
    world.open();
    let view = world.wait("the next start", View::can_submit).await;
    assert!(!view.is_connected && view.connection_problem.is_none());
}

#[tokio::test]
async fn a_sign_in_that_expired_since_says_so_at_the_start() {
    let world = signed_in_with(Some(json!({"token": "test", "expires": 1.0}))).await;
    let view = world.view();
    assert_eq!((view.is_connected, view.connection_problem.as_deref()), (false, Some(crate::bot::RAN_OUT)));
    assert!(view.problem.is_none());
    world.act(Act::DisconnectT3);
    world.wait("nothing to say", |view| view.connection_problem.is_none()).await;
    assert!(!is_saved(&world));
}

// MARK: Other computers

const SECRET: &str = "top-secret-key";

/// Another computer with guccibot-node.
#[derive(Clone)]
struct Studio {
    address: String,
    is_off: Arc<AtomicBool>,
}

impl Studio {
    async fn start() -> Self {
        async fn answer(State(is_off): State<Arc<AtomicBool>>, uri: Uri, headers: HeaderMap) -> Response {
            if is_off.load(SeqCst) {
                return (StatusCode::BAD_GATEWAY, "<html>private</html>").into_response();
            }
            let who = json!({"id": "studio", "name": "Studio", "runners": ["codex"], "version": "1"});
            if uri.path() == "/health" {
                return Json(who).into_response();
            }
            let header = |name: &str| headers[name].to_str().unwrap().to_string();
            let (env, ts) = (header(HEADER_ENV), header(HEADER_TS).parse().unwrap());
            let signed = SignedHeaders { env, ts, nonce: header(HEADER_NONCE), sig: header(HEADER_SIG) };
            if Auth::new("studio", SECRET).verify("GET", uri.path(), b"", &signed).is_err() {
                return StatusCode::UNAUTHORIZED.into_response();
            }
            if uri.path() == "/v1/info" {
                return Json(who).into_response();
            }
            let ping = Event::default().data(json!({"type": "ping"}).to_string());
            Sse::new(stream::iter([Ok::<_, Infallible>(ping)]).chain(stream::pending())).into_response()
        }
        let is_off = Arc::new(AtomicBool::new(false));
        let answer = get(answer).with_state(is_off.clone());
        let router = Router::new()
            .route("/health", answer.clone())
            .route("/v1/info", answer.clone())
            .route("/v1/events", answer)
            .route("/v1/rpc", post(async || Json(json!({"error": {"code": -32000, "message": "Not now."}}))));
        Self { address: serve(router).await, is_off }
    }

    /// As it's saved once it's linked with this secret.
    fn saved(&self, secret: &str) -> Value {
        json!({"id": "studio", "name": "Studio", "url": self.address, "secret": secret, "runners": [], "online": true, "lastSeen": 1})
    }
}

async fn serve(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    address
}

async fn linked(environments: Value) -> World {
    let mut world = World::new(|_, _| done("Okay.")).await;
    let mut settings: Value = serde_json::from_str(&world.read("support/settings.json")).unwrap();
    settings["environments"] = environments;
    write(world.folder.path().join("support/settings.json"), settings.to_string());
    world.open();
    world.wait("the start", View::can_submit).await;
    world
}

async fn link(world: &World, name: &str, url: &str, secret: &str, code: &str) -> std::result::Result<String, String> {
    let linked = world.bot().link_environment(name.into(), url.into(), secret.into(), code.into()).await;
    if let Err(why) = &linked {
        assert!([SECRET, "http://", "private", "<"].iter().all(|it| !why.contains(it)), "{why}");
    }
    linked
}

fn studio(view: &View) -> Option<&EnvironmentSummary> {
    view.environments.iter().find(|it| it.id == "studio")
}

#[tokio::test]
async fn a_computer_is_linked_once_it_accepts_the_secret() {
    let (world, there) = (linked(json!([])).await, Studio::start().await);
    let refused = |linked: std::result::Result<String, String>, why: &str| {
        let words = linked.unwrap_err();
        assert!(words.contains(why), "{words}");
    };
    refused(link(&world, "", &there.address, "", "").await, "Enter both");
    refused(link(&world, "", "studio.local", SECRET, "").await, "whole address");
    refused(link(&world, "", &there.address, "old one", "").await, "Studio doesn't accept this secret");
    there.is_off.store(true, SeqCst);
    refused(link(&world, "", &there.address, SECRET, "").await, "I couldn't reach 127.0.0.1");
    there.is_off.store(false, SeqCst);
    assert!(world.view().environments.is_empty() && world.view().problem.is_none());

    assert_eq!(link(&world, "", &format!(" {}/ ", there.address), SECRET, "").await.as_deref(), Ok("Studio"));
    let view = world.wait("the link", |view| studio(view).is_some_and(|it| it.online)).await;
    assert_eq!((studio(&view).unwrap().trouble, &*studio(&view).unwrap().runners), (None, &["codex".to_string()][..]));
    world.act(Act::SetBotHome { bot: "z".into(), environment: Some("studio".into()) });

    // Linking it again replaces it, and its bots stay there.
    assert_eq!(link(&world, "Office", &there.address, SECRET, "").await.as_deref(), Ok("Office"));
    let view = world.wait("the new name", |view| studio(view).is_some_and(|it| it.name == "Office")).await;
    assert_eq!((view.environments.len(), view.roster.get("z").unwrap().home.as_deref()), (1, Some("studio")));
    let saved = world.read("support/settings.json");
    assert!(saved.contains(SECRET) && !saved.contains("trouble") && !json!(view).to_string().contains(SECRET));
}

#[tokio::test]
async fn a_linked_computer_says_what_is_wrong_with_it() {
    let there = Studio::start().await;
    let world = linked(json!([there.saved("old one")])).await;
    let trouble = |what| move |view: &View| studio(view).is_some_and(|it| !it.online && it.trouble == Some(what));
    world.wait("the refusal", trouble(Trouble::Refused)).await;
    assert_eq!(link(&world, "", &there.address, SECRET, "").await.as_deref(), Ok("Studio"));
    world.wait("it to work", |view| studio(view).is_some_and(|it| it.online && it.trouble.is_none())).await;

    there.is_off.store(true, SeqCst);
    let world = linked(json!([there.saved(SECRET)])).await;
    world.wait("no answer", trouble(Trouble::Unreachable)).await;
    there.is_off.store(false, SeqCst);
    world.act(Act::RetryEnvironment { id: "studio".into() });
    world.wait("it to be back", |view| studio(view).is_some_and(|it| it.online && it.trouble.is_none())).await;
}

#[tokio::test]
async fn codes_need_a_connect_server_and_a_way_to_the_other_computer() {
    let (world, there) = (linked(json!([])).await, Studio::start().await);
    world.act(Act::CreatePairingCode);
    let view = world.wait("why not", |view| view.problem.is_some()).await;
    assert!(view.problem.unwrap().contains("Connect server") && view.pairing.is_none());
    assert!(link(&world, "", "", "", "ABC234").await.unwrap_err().contains("Connect server"));

    let peer = json!({"environmentId": "studio", "name": "Studio", "tunnelUrl": there.address, "secret": SECRET});
    let claim = post(move |Json(asked): Json<Value>| async move {
        let mut peer = peer.clone();
        match asked["code"].as_str() {
            Some("GOOD23") => {}
            // As the app itself does, which other computers can't reach.
            Some("APP234") => (peer["tunnelUrl"], peer["secret"]) = ("".into(), Value::Null),
            _ => return (StatusCode::NOT_FOUND, Json(json!({"error": "Pairing code not found"}))),
        }
        (StatusCode::OK, Json(json!({"peer": peer})))
    });
    let create = post(async || Json(json!({"code": "NEW234", "expiresAt": 1})));
    let server = serve(Router::new().route("/pair/claim", claim).route("/pair/create", create)).await;
    world.act(Act::SetConnectUrl { url: Some(server) });
    world.wait("the server", |view| view.connect_url.is_some()).await;
    world.act(Act::CreatePairingCode);
    assert_eq!(world.wait("a code", |view| view.pairing.is_some()).await.pairing.unwrap().code, "NEW234");
    assert!(link(&world, "", "", "", "BAD234").await.unwrap_err().contains("wrong or has run out"));
    assert!(link(&world, "", "", "", "APP234").await.unwrap_err().contains("how to reach Studio"));
    assert!(world.view().environments.is_empty());
    assert_eq!(link(&world, "", "", "", " GOOD23 ").await.as_deref(), Ok("Studio"));
    world.wait("the link", |view| studio(view).is_some_and(|it| it.online)).await;
}
