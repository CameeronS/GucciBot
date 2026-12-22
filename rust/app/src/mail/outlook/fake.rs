//! Stands in for Microsoft, both the sign-in and Graph. Every test gets its own.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use axum::{
    Form, Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header::LOCATION},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use jiff::{Timestamp, civil::DateTime, tz::TimeZone};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use super::{Access, Account, Drawer, Microsoft, SignIn, Trouble};
use crate::{
    mail::gmail::fake::{Sending, Sent},
    vault::Vault,
};

pub const CLIENT: &str = "11111111-2222-3333-4444-555555555555";
pub const EMAIL: &str = "me@work.example";

/// Stands in for Keychain or Credential Manager.
#[derive(Default)]
pub struct Pocket(Mutex<Vec<u8>>);

impl Vault for Pocket {
    fn read(&self) -> Result<Vec<u8>, &'static str> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn write(&self, secret: &[u8]) -> Result<(), &'static str> {
        *self.0.lock().unwrap() = secret.into();
        Ok(())
    }

    fn delete(&self) -> Result<(), &'static str> {
        self.write(&[])
    }
}

/// What a code was given for.
struct Asked {
    challenge: String,
    redirect: String,
    scopes: String,
}

struct Mailbox {
    email: String,
    /// What the user or their admin doesn't let the app have.
    withheld: Vec<String>,
    declines: bool,
    sending: Sending,
    is_busy: bool,
    /// How long access tokens last, in seconds, and how long it takes to get one.
    lasts: u32,
    delay: Duration,
    /// The app is registered as a website, which needs a secret.
    is_website: bool,
    /// Time zones it doesn't know.
    unknown_zone: Option<String>,
    codes: HashMap<String, Asked>,
    /// Which scopes the user agreed to, by refresh token. Microsoft lets an old one be, but tells apps to drop it. Here it
    /// stops working at once, so losing the new one shows.
    refresh: HashMap<String, String>,
    /// What each access token is for.
    access: HashMap<String, String>,
    count: usize,
    refreshes: usize,
    /// The scopes asked for, in the browser and for tokens.
    asked: Vec<String>,
    messages: Vec<Value>,
    events: Vec<Value>,
    searches: Vec<String>,
    looks: usize,
    sent: Vec<Sent>,
    added: Vec<Value>,
}

type Shared = Arc<Mutex<Mailbox>>;

pub struct Fake {
    origin: Url,
    mailbox: Shared,
}

impl Fake {
    pub async fn start() -> Self {
        let mailbox = Arc::new(Mutex::new(Mailbox {
            email: EMAIL.into(),
            withheld: vec![],
            declines: false,
            sending: Sending::Accept,
            is_busy: false,
            lasts: 3600,
            delay: Duration::ZERO,
            is_website: false,
            unknown_zone: None,
            codes: HashMap::new(),
            refresh: HashMap::new(),
            access: HashMap::new(),
            count: 0,
            refreshes: 0,
            asked: vec![],
            messages: vec![],
            events: vec![],
            searches: vec![],
            looks: 0,
            sent: vec![],
            added: vec![],
        }));
        let me = Router::new()
            .route("/", get(who))
            .route("/messages", get(messages))
            .route("/mailFolders/inbox/messages", get(messages))
            .route("/sendMail", post(send))
            .route("/calendarView", get(calendar))
            .route("/events", post(add));
        let pages = Router::new()
            .route("/authorize", get(approve))
            .route("/token", post(token))
            .nest("/graph/me", me)
            .with_state(mailbox.clone());
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = Url::parse(&format!("http://{}", socket.local_addr().unwrap())).unwrap();
        tokio::spawn(async move { axum::serve(socket, pages).await.unwrap() });
        Self { origin, mailbox }
    }

    pub fn microsoft(&self) -> Microsoft {
        let at = |path| self.origin.join(path).unwrap();
        Microsoft { sign_in: at("authorize"), token: at("token"), graph: at("graph/"), client: None }
    }

    /// Signs in the way a user does.
    pub async fn sign_in(&self, drawer: &Drawer, access: Access) -> Result<Account, Trouble> {
        let sign_in = SignIn::begin(self.microsoft(), drawer.clone(), CLIENT.into(), access).await?;
        let address = sign_in.address().to_owned();
        let (account, _) = tokio::join!(sign_in.finish(), reqwest::get(address));
        account
    }

    /// Puts a letter in the inbox, which came at `at`, in milliseconds since 1970. Gives its id.
    pub fn add(&self, from: (&str, &str), subject: &str, body: &str, at: i64) -> String {
        self.add_message(json!({
            "subject": subject,
            "receivedDateTime": Timestamp::from_millisecond(at).unwrap().to_string(),
            "from": {"emailAddress": {"name": from.0, "address": from.1}},
            "body": {"contentType": "text", "content": body},
        }))
    }

    /// The same as Graph has it, with what isn't in `message` filled in.
    pub fn add_message(&self, message: Value) -> String {
        let mut mailbox = self.mailbox();
        let number = mailbox.messages.len() + 1;
        let id = format!("letter-{number}");
        let mut whole = json!({
            "id": id,
            "conversationId": format!("thread-{number}"),
            "receivedDateTime": "2026-12-20T10:00:00Z",
            "subject": null,
            "from": null,
            "toRecipients": [{"emailAddress": {"name": "Me", "address": EMAIL}}],
            "replyTo": [],
            "internetMessageId": format!("<{number}@mail.example.com>"),
            "internetMessageHeaders": [{"name": "Received", "value": "from somewhere"}],
            "importance": "normal",
            "inferenceClassification": "other",
            "body": {"contentType": "text", "content": ""},
        });
        whole.as_object_mut().unwrap().extend(message.as_object().unwrap().clone());
        mailbox.messages.push(whole);
        id
    }

    /// Puts an event on the calendar, as Graph has it, with times in UTC.
    pub fn add_event(&self, title: &str, start: &str, end: &str, more: Value) {
        let mut mailbox = self.mailbox();
        let mut event = json!({
            "id": format!("event-{}", mailbox.events.len() + 1),
            "subject": title,
            "start": {"dateTime": format!("{start}.0000000"), "timeZone": "UTC"},
            "end": {"dateTime": format!("{end}.0000000"), "timeZone": "UTC"},
            "isAllDay": false,
            "isCancelled": false,
            "location": {"displayName": ""},
            "organizer": {"emailAddress": {"name": "Me", "address": EMAIL}},
            "attendees": [],
            "body": {"contentType": "text", "content": ""},
        });
        event.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        mailbox.events.push(event);
    }

    pub fn sent(&self) -> Vec<Sent> {
        self.mailbox().sent.clone()
    }

    /// Every event asked for, also ones it refused.
    pub fn added(&self) -> Vec<Value> {
        self.mailbox().added.clone()
    }

    /// Everything searched for, word for word as Graph gets it.
    pub fn searches(&self) -> Vec<String> {
        self.mailbox().searches.clone()
    }

    /// How often anything of the user's was looked at.
    pub fn looks(&self) -> usize {
        self.mailbox().looks
    }

    /// How often an access token was renewed.
    pub fn refreshes(&self) -> usize {
        self.mailbox().refreshes
    }

    /// The scopes last asked for.
    pub fn asked(&self) -> String {
        self.mailbox().asked.last().cloned().unwrap_or_default()
    }

    /// The user or their admin takes back the permission.
    pub fn sign_out(&self) {
        let mut mailbox = self.mailbox();
        mailbox.refresh.clear();
        mailbox.access.clear();
    }

    /// Stops taking the access tokens before their time.
    pub fn expire(&self) {
        self.mailbox().access.clear();
    }

    pub fn delaying(&self, delay: Duration) {
        self.mailbox().delay = delay;
    }

    pub fn sending(&self, sending: Sending) {
        self.mailbox().sending = sending;
    }

    pub fn busy(&self, is_busy: bool) {
        self.mailbox().is_busy = is_busy;
    }

    /// Who signs in from now on.
    pub fn is_for(&self, email: &str) {
        self.mailbox().email = email.into();
    }

    pub fn withholding(&self, scopes: &[&str]) {
        self.mailbox().withheld = scopes.iter().map(|it| (*it).into()).collect();
    }

    /// Whether the user says no when they sign in.
    pub fn declining(&self, declines: bool) {
        self.mailbox().declines = declines;
    }

    pub fn being_a_website(&self) {
        self.mailbox().is_website = true;
    }

    pub fn not_knowing(&self, zone: &str) {
        self.mailbox().unknown_zone = Some(zone.into());
    }

    fn mailbox(&self) -> MutexGuard<'_, Mailbox> {
        self.mailbox.lock().unwrap()
    }
}

impl Mailbox {
    fn next(&mut self, what: &str) -> String {
        self.count += 1;
        format!("fake-{what}-{}", self.count)
    }

    /// A refusal unless the request may do something that takes this scope.
    fn stops(&mut self, headers: &HeaderMap, scope: &str) -> Option<Response> {
        self.looks += 1;
        let given = headers.get("authorization").and_then(|it| it.to_str().ok()?.strip_prefix("Bearer "));
        let Some(scopes) = given.and_then(|it| self.access.get(it)) else {
            return Some(problem(StatusCode::UNAUTHORIZED, "InvalidAuthenticationToken"));
        };
        if self.is_busy {
            return Some(problem(StatusCode::TOO_MANY_REQUESTS, "ApplicationThrottled"));
        }
        let is_there = scopes.split(' ').any(|it| it == scope || it.strip_suffix("Write") == Some(scope));
        (!is_there).then(|| problem(StatusCode::FORBIDDEN, "ErrorAccessDenied"))
    }

    /// Answers with a list of what's asked for of each.
    fn list(found: Vec<Value>, asked: &Fields) -> Response {
        let most: usize = asked["$top"].parse().unwrap();
        let fields: Vec<&str> = asked["$select"].split(',').collect();
        let count = found.len();
        let picked = found.into_iter().take(most).map(|it| {
            let of = |field: &&str| ((*field).to_string(), it.get(*field).cloned().expect("Graph knows it"));
            Value::Object(fields.iter().map(of).collect())
        });
        let mut answer = json!({"@odata.context": "https://graph.example.com", "value": picked.collect::<Value>()});
        if count > most {
            answer["@odata.nextLink"] = "https://elsewhere.example.com/next".into();
        }
        Json(answer).into_response()
    }
}

type Fields = HashMap<String, String>;

fn refusal(status: StatusCode, error: &str) -> Response {
    (status, Json(json!({"error": error, "error_description": "AADSTS00000: private-details"}))).into_response()
}

fn problem(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({"error": {"code": code, "message": "private-details"}}))).into_response()
}

/// The page where the user approves, which they do at once.
async fn approve(State(shared): State<Shared>, Query(asked): Query<Fields>) -> Response {
    let mut mailbox = shared.lock().unwrap();
    let expected = [
        ("response_type", "code"),
        ("client_id", CLIENT),
        ("response_mode", "query"),
        ("code_challenge_method", "S256"),
        ("prompt", "select_account"),
    ];
    if expected.iter().any(|&(name, value)| asked.get(name).is_none_or(|it| it != value)) {
        return refusal(StatusCode::BAD_REQUEST, "invalid_request");
    }
    // The app has http://localhost there, which stands for every port, and for no other name or page.
    let mut back = Url::parse(&asked["redirect_uri"]).unwrap();
    if (back.scheme(), back.host_str(), back.path()) != ("http", Some("localhost"), "/") {
        return refusal(StatusCode::BAD_REQUEST, "invalid_request");
    }
    mailbox.asked.push(asked["scope"].clone());
    back.query_pairs_mut().append_pair("state", &asked["state"]);
    if mailbox.declines {
        back.query_pairs_mut().append_pair("error", "access_denied").append_pair("error_subcode", "cancel");
    } else {
        let code = mailbox.next("code");
        back.query_pairs_mut().append_pair("code", &code).append_pair("session_state", "1");
        let (challenge, redirect) = (asked["code_challenge"].clone(), asked["redirect_uri"].clone());
        mailbox.codes.insert(code, Asked { challenge, redirect, scopes: asked["scope"].clone() });
    }
    (StatusCode::FOUND, [(LOCATION, back.to_string())]).into_response()
}

async fn token(State(shared): State<Shared>, Form(asked): Form<Fields>) -> Response {
    let field = |name: &str| asked.get(name).map(String::as_str).unwrap_or_default();
    let (answer, delay) = {
        let mut mailbox = shared.lock().unwrap();
        // An app on a computer can't keep a secret, so Microsoft doesn't take one from it.
        if mailbox.is_website || asked.contains_key("client_secret") {
            return refusal(StatusCode::UNAUTHORIZED, "invalid_client");
        }
        if field("client_id") != CLIENT {
            return refusal(StatusCode::BAD_REQUEST, "unauthorized_client");
        }
        let agreed = match field("grant_type") {
            "authorization_code" => {
                let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(field("code_verifier")));
                let given = mailbox.codes.remove(field("code"));
                given.filter(|it| it.challenge == challenge && it.redirect == field("redirect_uri")).map(|it| it.scopes)
            }
            "refresh_token" => {
                mailbox.refreshes += 1;
                mailbox.asked.push(field("scope").into());
                mailbox.refresh.remove(field("refresh_token"))
            }
            _ => return refusal(StatusCode::BAD_REQUEST, "unsupported_grant_type"),
        };
        let is_agreed = |agreed: &String| field("scope").split(' ').all(|it| agreed.split(' ').any(|other| it == other));
        let Some(agreed) = agreed.filter(is_agreed) else { return refusal(StatusCode::BAD_REQUEST, "invalid_grant") };
        let scopes: Vec<_> = field("scope")
            .split(' ')
            .filter(|it| *it != "offline_access" && !mailbox.withheld.iter().any(|no| no == it))
            .collect();
        let (access, refresh) = (mailbox.next("access"), mailbox.next("refresh"));
        mailbox.access.insert(access.clone(), scopes.join(" "));
        mailbox.refresh.insert(refresh.clone(), agreed);
        // It names some with where they're from.
        let named = scopes.iter().map(|it| format!("https://graph.microsoft.com/{it}")).collect::<Vec<_>>().join(" ");
        let answer = json!({"token_type": "Bearer", "expires_in": mailbox.lasts, "ext_expires_in": mailbox.lasts, "scope": named,
            "access_token": access, "refresh_token": refresh});
        (answer, mailbox.delay)
    };
    tokio::time::sleep(delay).await;
    Json(answer).into_response()
}

async fn who(State(shared): State<Shared>, headers: HeaderMap) -> Response {
    let mut mailbox = shared.lock().unwrap();
    if let Some(no) = mailbox.stops(&headers, "User.Read") {
        return no;
    }
    // Some accounts have no address there but their name for signing in.
    Json(json!({"mail": null, "userPrincipalName": mailbox.email})).into_response()
}

/// Knows `from:`, `received>=` and plain words. It takes other operators and finds nothing less for them.
fn matches(message: &Value, search: &str) -> bool {
    let from = &message["from"]["emailAddress"];
    let has = |value: &Value, word: &str| value.as_str().unwrap_or_default().to_lowercase().contains(word);
    search.to_lowercase().split_whitespace().all(|word| {
        if let Some(who) = word.strip_prefix("from:") {
            has(&from["name"], who) || has(&from["address"], who)
        } else if let Some(day) = word.strip_prefix("received>=") {
            message["receivedDateTime"].as_str().unwrap() >= day
        } else {
            word.contains(':') || has(&message["subject"], word) || has(&message["body"]["content"], word)
        }
    })
}

async fn messages(State(shared): State<Shared>, headers: HeaderMap, Query(asked): Query<Fields>) -> Response {
    let mut mailbox = shared.lock().unwrap();
    if let Some(no) = mailbox.stops(&headers, "Mail.Read") {
        return no;
    }
    assert_eq!(headers["prefer"], "outlook.body-content-type=\"text\"");
    let mut found = mailbox.messages.clone();
    if let Some(search) = asked.get("$search") {
        mailbox.searches.push(search.clone());
        let inside = search.strip_prefix('"').and_then(|it| it.strip_suffix('"'));
        if inside.is_none() || asked.contains_key("$filter") || asked.contains_key("$orderby") {
            return problem(StatusCode::BAD_REQUEST, "SearchWithFilter");
        }
        let search = inside.unwrap().replace("\\\"", "\"").replace("\\\\", "\\");
        found.retain(|it| matches(it, &search));
    }
    if let Some(filter) = asked.get("$filter") {
        let since: Timestamp = filter.strip_prefix("receivedDateTime ge ").unwrap().parse().unwrap();
        found.retain(|it| it["receivedDateTime"].as_str().unwrap().parse::<Timestamp>().unwrap() >= since);
        assert_eq!(asked["$orderby"], "receivedDateTime desc");
    }
    found.sort_by_key(|it| std::cmp::Reverse(it["receivedDateTime"].as_str().unwrap().parse::<Timestamp>().unwrap()));
    Mailbox::list(found, &asked)
}

async fn calendar(State(shared): State<Shared>, headers: HeaderMap, Query(asked): Query<Fields>) -> Response {
    let mut mailbox = shared.lock().unwrap();
    if let Some(no) = mailbox.stops(&headers, "Calendars.Read") {
        return no;
    }
    let time = |it: &Value| {
        let time: DateTime = it["dateTime"].as_str().unwrap().parse().unwrap();
        time.to_zoned_datetime(TimeZone::UTC).unwrap().timestamp()
    };
    let (start, end): (Timestamp, Timestamp) = (asked["startDateTime"].parse().unwrap(), asked["endDateTime"].parse().unwrap());
    let mut found = mailbox.events.clone();
    found.retain(|it| time(&it["start"]) < end && time(&it["end"]) > start);
    found.sort_by_key(|it| time(&it["start"]));
    Mailbox::list(found, &asked)
}

fn ended(sending: Sending, fine: StatusCode) -> Response {
    match sending {
        Sending::Accept => fine.into_response(),
        Sending::Refuse => problem(StatusCode::BAD_REQUEST, "ErrorInvalidRequest"),
        Sending::Break => problem(StatusCode::SERVICE_UNAVAILABLE, "serviceNotAvailable"),
        // Takes the connection down with it, and says nothing about it.
        Sending::Drop => std::panic::resume_unwind(Box::new("hang up")),
    }
}

async fn send(State(shared): State<Shared>, headers: HeaderMap, body: String) -> Response {
    let sending = {
        let mut mailbox = shared.lock().unwrap();
        if let Some(no) = mailbox.stops(&headers, "Mail.Send") {
            return no;
        }
        assert_eq!(headers["content-type"], "text/plain");
        let Ok(raw) = STANDARD.decode(body) else {
            return problem(StatusCode::BAD_REQUEST, "ErrorMimeContentInvalidBase64String");
        };
        mailbox.sent.push(Sent::read(String::from_utf8(raw).unwrap(), None));
        mailbox.sending
    };
    ended(sending, StatusCode::ACCEPTED)
}

async fn add(State(shared): State<Shared>, headers: HeaderMap, Json(event): Json<Value>) -> Response {
    let sending = {
        let mut mailbox = shared.lock().unwrap();
        if let Some(no) = mailbox.stops(&headers, "Calendars.ReadWrite") {
            return no;
        }
        let times = [&event["start"], &event["end"]];
        let is_midnight = times.iter().all(|it| it["dateTime"].as_str().unwrap().ends_with("T00:00:00"));
        let is_unknown = times.iter().any(|it| it["timeZone"].as_str() == mailbox.unknown_zone.as_deref());
        mailbox.added.push(event.clone());
        if event["isAllDay"] == true && !is_midnight || is_unknown {
            return problem(StatusCode::BAD_REQUEST, "ErrorInvalidRequest");
        }
        mailbox.sending
    };
    ended(sending, StatusCode::CREATED)
}
