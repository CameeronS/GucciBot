//! Stands in for Google. Every test gets its own.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
};

use axum::{
    Form, Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header::LOCATION},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD},
};
use jiff::civil::Date;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use super::{Account, Client, Google, SignIn, Trouble};

const CLIENT: &str = "fake-client.apps.example.com";
const SECRET: &str = "fake-client-secret";
pub const EMAIL: &str = "me@example.com";
pub const READ: &str = "https://www.googleapis.com/auth/gmail.readonly";
pub const SEND: &str = "https://www.googleapis.com/auth/gmail.send";

/// A letter in the mailbox.
#[derive(Clone, Default)]
pub struct Mail {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub body: String,
    /// In milliseconds since 1970.
    pub at: i64,
    pub html: Option<String>,
}

/// A letter that was sent, with its headers unfolded but not decoded.
#[derive(Debug, Clone)]
pub struct Sent {
    pub raw: String,
    pub headers: HashMap<String, String>,
    pub to: Vec<String>,
    pub subject: String,
    /// With lines that end in `\n`.
    pub body: String,
    pub thread: Option<String>,
}

/// What happens to a letter that goes out. Every one of them gets into [`Fake::sent`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sending {
    Accept,
    Refuse,
    /// Answers with a server error.
    Break,
    /// Hangs up without an answer.
    Drop,
}

struct Mailbox {
    /// What the user leaves ticked.
    scopes: String,
    declines: bool,
    signed_out: bool,
    sending: Sending,
    /// How long access tokens last, in seconds.
    lasts: u32,
    /// What a code was given for: the challenge and where it was sent.
    codes: HashMap<String, (String, String)>,
    refresh: Option<String>,
    access: Option<String>,
    /// How many tokens and codes there were so far.
    count: usize,
    refreshes: usize,
    revoked: Vec<String>,
    messages: Vec<Value>,
    searches: Vec<String>,
    sent: Vec<Sent>,
}

type Shared = Arc<Mutex<Mailbox>>;

pub struct Fake {
    origin: Url,
    mailbox: Shared,
}

impl Fake {
    pub async fn start() -> Self {
        let mailbox = Arc::new(Mutex::new(Mailbox {
            scopes: format!("{READ} {SEND}"),
            declines: false,
            signed_out: false,
            sending: Sending::Accept,
            lasts: 3600,
            codes: HashMap::new(),
            refresh: None,
            access: None,
            count: 0,
            refreshes: 0,
            revoked: vec![],
            messages: vec![],
            searches: vec![],
            sent: vec![],
        }));
        let mail = Router::new()
            .route("/profile", get(profile))
            .route("/messages", get(list))
            .route("/messages/send", post(send))
            .route("/messages/{id}", get(message));
        let pages = Router::new()
            .route("/auth", get(approve))
            .route("/token", post(token))
            .route("/revoke", post(revoke))
            .nest("/me", mail)
            .with_state(mailbox.clone());
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = Url::parse(&format!("http://{}", socket.local_addr().unwrap())).unwrap();
        tokio::spawn(async move { axum::serve(socket, pages).await.unwrap() });
        Self { origin, mailbox }
    }

    pub fn google(&self) -> Google {
        let at = |path| self.origin.join(path).unwrap();
        Google { sign_in: at("auth"), token: at("token"), revoke: at("revoke"), mail: at("me/") }
    }

    /// The file this Google gives for its client.
    pub fn client(&self) -> Vec<u8> {
        let evil = "https://elsewhere.example.com";
        json!({"installed": {"client_id": CLIENT, "client_secret": SECRET, "auth_uri": evil, "token_uri": evil}})
            .to_string()
            .into()
    }

    /// Signs in the way a user does.
    pub async fn sign_in(&self) -> Result<Account, Trouble> {
        let sign_in = SignIn::begin(self.google(), Client::read(&self.client()).unwrap()).await?;
        let address = sign_in.address().to_owned();
        let (account, _) = tokio::join!(sign_in.finish(), reqwest::get(address));
        account
    }

    /// Already signed in.
    pub async fn account(&self) -> Account {
        self.sign_in().await.unwrap()
    }

    /// Puts a letter in the mailbox and gives its id.
    pub fn add(&self, mail: Mail) -> String {
        let part = |kind: &str, text: &str| json!({"mimeType": kind, "body": {"data": URL_SAFE.encode(text)}});
        let mut payload = part("text/plain", &mail.body);
        if let Some(html) = &mail.html {
            let parts = if mail.body.is_empty() { vec![] } else { vec![payload] };
            payload = json!({"mimeType": "multipart/alternative", "parts": parts});
            payload["parts"].as_array_mut().unwrap().push(part("text/html", html));
        }
        let number = self.mailbox().messages.len() + 1;
        payload["headers"] = json!([
            {"name": "From", "value": mail.from},
            {"name": "To", "value": mail.to},
            {"name": "Subject", "value": mail.subject},
            {"name": "Message-ID", "value": format!("<{number}@mail.example.com>")},
        ]);
        self.add_payload(mail.at, payload)
    }

    /// The same with a `payload` as Gmail's API has them.
    pub fn add_payload(&self, at: i64, payload: Value) -> String {
        let mut mailbox = self.mailbox();
        let number = mailbox.messages.len() + 1;
        let id = format!("letter-{number}");
        let message =
            json!({"id": id, "threadId": format!("thread-{number}"), "internalDate": at.to_string(), "payload": payload});
        mailbox.messages.push(message);
        id
    }

    pub fn sent(&self) -> Vec<Sent> {
        self.mailbox().sent.clone()
    }

    /// Everything searched for, word for word.
    pub fn searches(&self) -> Vec<String> {
        self.mailbox().searches.clone()
    }

    /// Every token given back.
    pub fn revoked(&self) -> Vec<String> {
        self.mailbox().revoked.clone()
    }

    /// How often an access token was renewed.
    pub fn refreshes(&self) -> usize {
        self.mailbox().refreshes
    }

    /// Takes back the permission, as a user can at Google.
    pub fn sign_out(&self) {
        let mut mailbox = self.mailbox();
        mailbox.signed_out = true;
        mailbox.access = None;
    }

    /// Lets the user sign in after that.
    #[cfg(unix)]
    pub fn sign_in_again(&self) {
        self.mailbox().signed_out = false;
    }

    /// Stops taking the access token before its time.
    pub fn expire(&self) {
        self.mailbox().access = None;
    }

    /// How many seconds access tokens last from now on.
    pub fn lasting(&self, seconds: u32) {
        self.mailbox().lasts = seconds;
    }

    pub fn sending(&self, sending: Sending) {
        self.mailbox().sending = sending;
    }

    /// What the user leaves ticked when they sign in.
    pub fn granting(&self, scopes: &str) {
        self.mailbox().scopes = scopes.into();
    }

    /// The user says no when they sign in.
    pub fn declining(&self) {
        self.mailbox().declines = true;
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

    fn knows(&self, headers: &HeaderMap) -> bool {
        let given = headers.get("authorization").and_then(|it| it.to_str().ok()?.strip_prefix("Bearer "));
        given.is_some() && given == self.access.as_deref()
    }
}

type Fields = HashMap<String, String>;

fn refusal(status: StatusCode, error: &str) -> Response {
    (status, Json(json!({"error": error, "error_description": "Bad."}))).into_response()
}

/// The page where the user approves, which they do at once.
async fn approve(State(shared): State<Shared>, Query(asked): Query<Fields>) -> Response {
    let mut mailbox = shared.lock().unwrap();
    let both = format!("{READ} {SEND}");
    let expected = [
        ("response_type", "code"),
        ("client_id", CLIENT),
        ("scope", &both),
        ("code_challenge_method", "S256"),
        ("access_type", "offline"),
        ("prompt", "consent"),
    ];
    if expected.iter().any(|&(name, value)| asked.get(name).is_none_or(|it| it != value)) {
        return refusal(StatusCode::BAD_REQUEST, "invalid_request");
    }
    let mut back = Url::parse(&asked["redirect_uri"]).unwrap();
    assert_eq!(back.host_str(), Some("127.0.0.1"));
    back.query_pairs_mut().append_pair("state", &asked["state"]);
    if mailbox.declines {
        back.query_pairs_mut().append_pair("error", "access_denied");
    } else {
        let code = mailbox.next("code");
        back.query_pairs_mut().append_pair("code", &code).append_pair("scope", &mailbox.scopes);
        mailbox.codes.insert(code, (asked["code_challenge"].clone(), asked["redirect_uri"].clone()));
    }
    (StatusCode::FOUND, [(LOCATION, back.to_string())]).into_response()
}

async fn token(State(shared): State<Shared>, Form(asked): Form<Fields>) -> Response {
    let mut mailbox = shared.lock().unwrap();
    let field = |name: &str| asked.get(name).map(String::as_str).unwrap_or_default();
    if field("client_id") != CLIENT || field("client_secret") != SECRET {
        return refusal(StatusCode::UNAUTHORIZED, "invalid_client");
    }
    let mut answer = json!({"token_type": "Bearer", "expires_in": mailbox.lasts, "scope": mailbox.scopes});
    let is_fine = match field("grant_type") {
        "authorization_code" => {
            let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(field("code_verifier")));
            let given = mailbox.codes.remove(field("code"));
            let refresh = mailbox.next("refresh");
            answer["refresh_token"] = json!(refresh);
            mailbox.refresh = Some(refresh);
            given == Some((challenge, field("redirect_uri").into()))
        }
        "refresh_token" => {
            mailbox.refreshes += 1;
            !mailbox.signed_out && mailbox.refresh.as_deref() == Some(field("refresh_token"))
        }
        _ => return refusal(StatusCode::BAD_REQUEST, "unsupported_grant_type"),
    };
    if !is_fine {
        return refusal(StatusCode::BAD_REQUEST, "invalid_grant");
    }
    let access = mailbox.next("access");
    answer["access_token"] = json!(access);
    mailbox.access = Some(access);
    Json(answer).into_response()
}

async fn revoke(State(shared): State<Shared>, Form(asked): Form<Fields>) {
    let mut mailbox = shared.lock().unwrap();
    mailbox.revoked.push(asked["token"].clone());
    (mailbox.access, mailbox.refresh) = (None, None);
}

async fn profile(State(shared): State<Shared>, headers: HeaderMap) -> Response {
    if !shared.lock().unwrap().knows(&headers) {
        return refusal(StatusCode::UNAUTHORIZED, "UNAUTHENTICATED");
    }
    Json(json!({"emailAddress": EMAIL, "messagesTotal": 1})).into_response()
}

/// Knows `from:`, `after:` and plain words. It takes other operators and finds nothing less for them.
fn matches(message: &Value, search: &str) -> bool {
    let header = |name: &str| {
        let mut headers = message["payload"]["headers"].as_array().unwrap().iter();
        headers.find(|it| it["name"] == name).map(|it| it["value"].as_str().unwrap().to_lowercase()).unwrap_or_default()
    };
    let at: i64 = message["internalDate"].as_str().unwrap().parse().unwrap();
    search.to_lowercase().split_whitespace().all(|word| match word.split_once(':') {
        Some(("from", who)) => header("From").contains(who.trim_matches(['(', ')', '"'])),
        Some(("after", when)) => {
            let day = || when.replace('/', "-").parse::<Date>().unwrap().in_tz("UTC").unwrap().timestamp().as_second();
            at >= when.parse().unwrap_or_else(|_| day()) * 1000
        }
        Some(_) => true,
        None => header("Subject").contains(word) || header("From").contains(word),
    })
}

async fn list(State(shared): State<Shared>, headers: HeaderMap, Query(asked): Query<Fields>) -> Response {
    let mut mailbox = shared.lock().unwrap();
    if !mailbox.knows(&headers) {
        return refusal(StatusCode::UNAUTHORIZED, "UNAUTHENTICATED");
    }
    let search = asked.get("q").cloned().unwrap_or_default();
    let most: usize = asked["maxResults"].parse().unwrap();
    let mut found: Vec<&Value> = mailbox.messages.iter().filter(|it| matches(it, &search)).collect();
    found.reverse();
    let mut answer = json!({"resultSizeEstimate": found.len()});
    // Gmail leaves the list out when it's empty.
    if !found.is_empty() {
        let found = found.iter().take(most).map(|it| json!({"id": it["id"], "threadId": it["threadId"]}));
        answer["messages"] = found.collect();
    }
    mailbox.searches.push(search);
    Json(answer).into_response()
}

async fn message(
    State(shared): State<Shared>, headers: HeaderMap, Path(id): Path<String>, Query(asked): Query<Fields>,
) -> Response {
    let mailbox = shared.lock().unwrap();
    if !mailbox.knows(&headers) {
        return refusal(StatusCode::UNAUTHORIZED, "UNAUTHENTICATED");
    }
    let Some(mut message) = mailbox.messages.iter().find(|it| it["id"] == *id).cloned() else {
        return refusal(StatusCode::NOT_FOUND, "NOT_FOUND");
    };
    if asked["format"] == "metadata" {
        message["payload"] = json!({"headers": message["payload"]["headers"]});
    }
    Json(message).into_response()
}

async fn send(State(shared): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let sending = {
        let mut mailbox = shared.lock().unwrap();
        if !mailbox.knows(&headers) {
            return refusal(StatusCode::UNAUTHORIZED, "UNAUTHENTICATED");
        }
        mailbox.sent.push(opened(&serde_json::from_slice(&body).unwrap()));
        mailbox.sending
    };
    match sending {
        Sending::Accept => Json(json!({"id": "sent", "threadId": "thread"})).into_response(),
        Sending::Refuse => refusal(StatusCode::BAD_REQUEST, "INVALID_ARGUMENT"),
        Sending::Break => refusal(StatusCode::SERVICE_UNAVAILABLE, "UNAVAILABLE"),
        // Takes the connection down with it, and says nothing about it.
        Sending::Drop => std::panic::resume_unwind(Box::new("hang up")),
    }
}

fn opened(message: &Value) -> Sent {
    let raw = String::from_utf8(URL_SAFE.decode(message["raw"].as_str().unwrap()).unwrap()).unwrap();
    Sent::read(raw, message["threadId"].as_str().map(String::from))
}

impl Sent {
    /// Reads a letter the way a mail program does.
    pub fn read(raw: String, thread: Option<String>) -> Self {
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        let headers: HashMap<String, String> = head
            .replace("\r\n ", " ")
            .split("\r\n")
            .map(|line| line.split_once(": ").unwrap())
            .map(|(name, value)| (name.into(), value.into()))
            .collect();
        let word = |word: &str| match word.strip_prefix("=?UTF-8?B?").and_then(|it| it.strip_suffix("?=")) {
            Some(coded) => (true, String::from_utf8(STANDARD.decode(coded).unwrap()).unwrap()),
            None => (false, word.to_owned()),
        };
        let words: Vec<_> = headers["Subject"].split(' ').map(word).collect();
        let subject = words.iter().map(|(_, text)| &**text).collect::<Vec<_>>().join(if words[0].0 { "" } else { " " });
        Self {
            to: headers["To"].split(", ").map(String::from).collect(),
            subject,
            body: String::from_utf8(STANDARD.decode(body.replace("\r\n", "")).unwrap()).unwrap().replace("\r\n", "\n"),
            thread,
            headers,
            raw,
        }
    }
}
