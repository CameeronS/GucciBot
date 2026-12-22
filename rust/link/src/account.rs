//! The user's account, for those who want one: an email address, the homes added to it and the devices signed in.
//!
//! Signing in lets nobody into a home. A device sees which homes there are, and can [`ask`](Account::ask) one for a code.
//! The home hears that through its [`Doorbell`] and shows an ordinary invite, on itself and on the devices it let in. The
//! user types that code on the new device, and [`join`](crate::join) does the rest. The account's server only passes the
//! question on. It never sees the code, so whoever runs or breaks into it can ask as well, but not get in. Nor does a
//! home rely on it for the limits: it counts and blocks by itself.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fmt,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use hyper::Method;
use jiff::Timestamp;
use log::{debug, warn};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::{
    sync::watch,
    task::JoinHandle,
    time::{Instant, sleep, sleep_until, timeout},
};
use tokio_tungstenite::tungstenite::Message;
use zeroize::Zeroize;

use crate::{
    Error, Me, Platform, Relay, Result,
    about::tidy,
    device::Pause,
    keys::{HomeId, Keys},
    relay::{self, REPLACED, Socket},
};

/// As long as `relay/src/account.mjs` takes them.
const CODE_LASTS: Duration = Duration::from_secs(10 * 60);
const ASK_LASTS: Duration = Duration::from_secs(10 * 60);
const LOOK_EVERY: Duration = Duration::from_secs(3);
/// So many a home shows in an hour, whatever the server sends.
const MOST_ASKS: usize = 5;
const HOUR: Duration = Duration::from_secs(60 * 60);
const MOST_BLOCKED: usize = 100;

const PING_EVERY: Duration = Duration::from_secs(20);
const GONE_AFTER: Duration = Duration::from_secs(45);
const ANSWER_WITHIN: Duration = Duration::from_secs(5);
const REPLACED_PAUSE: Duration = Duration::from_secs(5 * 60);
/// Why the server closes a home's socket: it isn't in the account anymore.
const TAKEN_OFF: u16 = 4010;

/// Something that only its holder may know. It isn't shown in logs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
struct Secret(String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Secret(…)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// Asks the server, and turns what it can't do into words for the user.
async fn call<T: DeserializeOwned>(
    relay: &Relay, method: Method, path: &str, token: Option<&Secret>, body: Option<Value>,
) -> Result<T> {
    let path = format!("/v1/account{path}");
    let token = token.map(|token| token.0.as_str());
    let answer = relay::ask(relay, method, &path, token, body).await?.ok_or(Error::NoSignIn)?;
    if let Some(problem) = answer.get("problem") {
        return Err(match problem.as_str().unwrap_or_default() {
            "noSignIn" => Error::NoSignIn,
            "notAnEmail" => Error::NotAnEmail,
            "notMailed" => Error::NotMailed,
            "tooMany" => Error::TooManyTries,
            "tooManyCodes" => Error::TooManyCodes,
            "tooManyAsks" => Error::TooManyAsks,
            "wrongCode" => Error::WrongCode,
            "codeOver" => Error::CodeOver,
            "signedOut" => Error::SignedOut,
            "noSuchHome" => Error::NoSuchHome,
            "tooManyHomes" => Error::TooManyHomes,
            _ => Error::AccountUnreachable,
        });
    }
    serde_json::from_value(answer).map_err(|_| Error::AccountUnreachable)
}

/// Whether users can sign in there. If not, the app doesn't mention accounts at all.
pub async fn can_sign_in(relay: &Relay) -> Result<bool> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Found {
        sign_in: bool,
    }
    match call::<Found>(relay, Method::GET, "", None, None).await {
        Ok(found) => Ok(found.sign_in),
        Err(Error::NoSignIn) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Mails a code to the address. Whether that has an account already isn't told: the first sign-in makes one.
pub async fn send_code(relay: &Relay, email: &str) -> Result<SentCode> {
    #[derive(Deserialize)]
    struct Sent {
        request: Secret,
    }
    let email = email.trim();
    let sent: Sent = call(relay, Method::POST, "/codes", None, Some(json!({"email": email}))).await?;
    Ok(SentCode { relay: relay.clone(), request: sent.request, email: email.into(), until: Timestamp::now() + CODE_LASTS })
}

/// A code is on its way. Only this value makes it good for something, so it can't be used from elsewhere.
#[derive(Debug, Clone)]
pub struct SentCode {
    relay: Relay,
    request: Secret,
    pub email: String,
    pub until: Timestamp,
}

impl SentCode {
    /// Signs this device in with what the mail says. There are 5 tries, and then it's [`Error::CodeOver`].
    pub async fn enter(&self, code: &str, me: &Me) -> Result<Account> {
        #[derive(Deserialize)]
        struct Entered {
            token: Secret,
            device: String,
            email: String,
        }
        let code: String = code.chars().filter(|letter| !letter.is_whitespace() && *letter != '-').collect();
        if code.len() != 6 || !code.bytes().all(|digit| digit.is_ascii_digit()) {
            return Err(Error::WrongCode);
        }
        let body = json!({"request": self.request, "code": code, "name": tidy(&me.name), "platform": me.platform});
        let Entered { token, device, email } = call(&self.relay, Method::POST, "/sign-ins", None, Some(body)).await?;
        Ok(Account { relay: self.relay.clone(), token, id: device, email })
    }
}

/// This device's sign-in. It has a token in it, so the holder keeps it where it keeps secrets. [`Error::SignedOut`] from
/// any of these means it's over, and the holder forgets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    relay: Relay,
    token: Secret,
    /// What this device is called in [`Listed::devices`].
    pub id: String,
    pub email: String,
}

/// What's in an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub homes: Vec<ListedHome>,
    pub devices: Vec<SignedIn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedHome {
    pub id: HomeId,
    pub name: String,
    pub kind: Platform,
    /// Where [`join`](crate::join) finds the room of a code that this home shows.
    pub relay: Option<Relay>,
    /// Whether it would hear a question now.
    pub is_on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedIn {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    pub last_seen: Timestamp,
    #[serde(default)]
    pub is_this: bool,
}

/// `{}`, or whatever else the server says when it's done.
#[derive(Deserialize)]
struct Done {}

impl Account {
    async fn call<T: DeserializeOwned>(&self, method: Method, path: &str, body: Option<Value>) -> Result<T> {
        call(&self.relay, method, path, Some(&self.token), body).await
    }

    pub async fn look(&self) -> Result<Listed> {
        #[derive(Deserialize)]
        struct Found {
            homes: Vec<Value>,
            devices: Vec<Value>,
        }
        let found: Found = self.call(Method::GET, "/me", None).await?;
        let mut listed = Listed { homes: all(found.homes), devices: all(found.devices) };
        for home in &mut listed.homes {
            home.name = tidy(&home.name);
        }
        for device in &mut listed.devices {
            device.name = tidy(&device.name);
            device.is_this = device.id == self.id;
        }
        Ok(listed)
    }

    /// Asks a home to show a code, so that this device can join it. The home finds this device's name with it.
    pub async fn ask(&self, home: &HomeId) -> Result<Asked> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Passed {
            id: String,
            is_on: bool,
        }
        let Passed { id, is_on } = self.call(Method::POST, "/asks", Some(json!({"home": home}))).await?;
        Ok(Asked { account: self.clone(), id, now: Answer::Waiting { is_on }, is_told: false, ends: Instant::now() + ASK_LASTS })
    }

    /// Lets one home add itself, within 10 minutes. The user picks which: this computer's own, or one that this device
    /// joined, which gets it over the link.
    pub async fn ticket(&self) -> Result<HomeTicket> {
        #[derive(Deserialize)]
        struct Made {
            ticket: Secret,
        }
        let Made { ticket } = self.call(Method::POST, "/tickets", Some(json!({}))).await?;
        Ok(HomeTicket { relay: self.relay.clone(), ticket })
    }

    /// Takes a home off, also one that's gone for good. Devices that joined it stay joined.
    pub async fn take_off(&self, home: &HomeId) -> Result<()> {
        self.call(Method::DELETE, &format!("/homes/{home}"), None).await.map(|Done {}| ())
    }

    /// Signs another device out, by its [`SignedIn::id`]. That doesn't remove it from the homes it joined.
    pub async fn end(&self, device: &str) -> Result<()> {
        let is_id = device.len() == 16 && device.bytes().all(|digit| digit.is_ascii_hexdigit());
        if !is_id {
            return Ok(());
        }
        self.call(Method::DELETE, &format!("/devices/{device}"), None).await.map(|Done {}| ())
    }

    pub async fn sign_out(&self) -> Result<()> {
        already(self.end(&self.id).await)
    }

    /// Deletes the account with all that's in it, at once and for every device. Homes and the devices that joined them
    /// go on as before.
    pub async fn delete(&self) -> Result<()> {
        self.call(Method::DELETE, "/me", None).await.map(|Done {}| ())
    }
}

/// Being signed out already is as good.
fn already(result: Result<()>) -> Result<()> {
    if result == Err(Error::SignedOut) { Ok(()) } else { result }
}

/// Leaves out what this version can't read, rather than all of it.
fn all<T: DeserializeOwned>(found: Vec<Value>) -> Vec<T> {
    found.into_iter().filter_map(|one| serde_json::from_value(one).ok()).collect()
}

/// What became of a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "lowercase")]
pub enum Answer {
    /// The home hasn't answered. It may be off, and then it hears of it once it's on.
    Waiting {
        #[serde(rename = "isOn")]
        is_on: bool,
    },
    /// It shows a code now.
    Shown,
    Declined,
    /// Too old, used, or taken back.
    Over,
}

/// A question to a home.
#[derive(Debug)]
pub struct Asked {
    account: Account,
    id: String,
    now: Answer,
    is_told: bool,
    ends: Instant,
}

impl Asked {
    /// How it stands, first at once and then each time that changes. Nothing after [`Answer::Declined`] or
    /// [`Answer::Over`]. A lost network only makes it take longer.
    pub async fn next(&mut self) -> Option<Answer> {
        if !std::mem::replace(&mut self.is_told, true) {
            return Some(self.now);
        }
        while matches!(self.now, Answer::Waiting { .. } | Answer::Shown) {
            sleep(LOOK_EVERY).await;
            let now = match self.account.call(Method::GET, &format!("/asks/{}", self.id), None).await {
                Ok(now) => now,
                Err(Error::SignedOut) => Answer::Over,
                Err(_) if Instant::now() >= self.ends => Answer::Over,
                Err(_) => self.now,
            };
            if std::mem::replace(&mut self.now, now) != now {
                return Some(now);
            }
        }
        None
    }

    /// Takes it back, also after joining, and then the home stops showing it.
    pub async fn withdraw(&self) -> Result<()> {
        already(self.account.call(Method::DELETE, &format!("/asks/{}", self.id), None).await.map(|Done {}| ()))
    }
}

/// What a signed-in device gives a home, for [`Membership::begin`]. It's good once and for 10 minutes, and only adds a
/// home to the account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeTicket {
    relay: Relay,
    ticket: Secret,
}

/// That this home is in an account. It has a token in it, so the holder keeps it where it keeps secrets, and starts a
/// [`Doorbell`] with it. The token only hears questions and takes this home off again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Membership {
    relay: Relay,
    token: Secret,
    home: HomeId,
    /// The devices that this home doesn't listen to.
    blocked: Vec<String>,
}

impl Membership {
    /// Adds this home to the account that the ticket is from. `relay` is the home's own, where codes are found.
    pub async fn begin(ticket: &HomeTicket, keys: &Keys, name: &str, relay: Option<&Relay>) -> Result<Self> {
        #[derive(Deserialize)]
        struct Added {
            token: Secret,
        }
        // Names the server, so another one can't use it there.
        let said = format!("guccibot-account 1 add {}\n{}", ticket.relay.name(), ticket.ticket.0);
        let proof: String = keys.sign_for_relay(said.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
        let mut body = card(name, relay);
        body["ticket"] = json!(ticket.ticket);
        body["id"] = json!(keys.home_id());
        body["proof"] = json!(proof);
        let Added { token } = call(&ticket.relay, Method::POST, "/homes", None, Some(body)).await?;
        Ok(Self { relay: ticket.relay.clone(), token, home: keys.home_id(), blocked: vec![] })
    }

    /// Takes this home off the account. The holder then drops the [`Doorbell`] and forgets this.
    pub async fn leave(&self) -> Result<()> {
        already(
            call(&self.relay, Method::DELETE, &format!("/homes/{}", self.home), Some(&self.token), None).await.map(|Done {}| ()),
        )
    }
}

fn card(name: &str, relay: Option<&Relay>) -> Value {
    json!({"name": tidy(name), "kind": Platform::here(), "relay": relay})
}

/// A device of the user's account that wants to join this home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub id: String,
    /// Its [`SignedIn::id`], which is what's blocked.
    #[serde(skip_serializing)]
    device: String,
    /// As it calls itself, so it proves nothing.
    pub name: String,
    pub platform: Platform,
    pub at: Timestamp,
}

/// What a home knows from its account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    /// It was taken off, or the account is gone. The holder forgets the [`Membership`].
    pub is_over: bool,
    /// Who wants to join now. The holder shows each with a code from [`Home::invite`](crate::Home::invite).
    pub asks: Vec<Ask>,
}

/// Keeps the membership somewhere lasting, or says why it couldn't.
pub type SaveMembership = Box<dyn Fn(&Membership) -> Result<(), String> + Send + Sync>;

/// Where a home hears who wants to join it, for as long as this is kept. It connects again by itself.
pub struct Doorbell {
    inside: Arc<Inside>,
    task: JoinHandle<()>,
}

struct Inside {
    state: Mutex<State>,
    heard: watch::Sender<Heard>,
    /// There's something to say, or the computer woke up.
    stirred: watch::Sender<u64>,
    save: SaveMembership,
}

struct State {
    membership: Membership,
    name: String,
    home_relay: Option<Relay>,
    /// Those that show, and since when.
    asks: Vec<(Ask, Instant)>,
    /// When the last ones came. Some that were turned down or taken back since are in it too.
    came: VecDeque<Instant>,
    /// What we said about those that are still open for the server, in case it didn't arrive.
    answers: HashMap<String, &'static str>,
}

impl Doorbell {
    /// `name` and `relay` are the home's. `save` is called when a device is blocked, and may not call this.
    pub fn start(membership: Membership, name: &str, relay: Option<Relay>, save: SaveMembership) -> Self {
        let state = State {
            membership,
            name: name.into(),
            home_relay: relay,
            asks: vec![],
            came: VecDeque::new(),
            answers: HashMap::new(),
        };
        let heard = watch::Sender::new(Heard { is_over: false, asks: vec![] });
        let inside = Arc::new(Inside { state: Mutex::new(state), heard, stirred: watch::Sender::new(0), save });
        Self { task: tokio::spawn(stay(inside.clone())), inside }
    }

    /// Who wants to join, now and whenever that changes.
    pub fn heard(&self) -> watch::Receiver<Heard> {
        self.inside.heard.subscribe()
    }

    /// The code for this one shows, so the user can be told to look at the home.
    pub fn showed(&self, ask: &str) {
        self.inside.answer(ask, "shown");
    }

    pub fn turn_down(&self, ask: &str) {
        self.inside.answer(ask, "declined");
    }

    /// It joined, or its code ran out.
    pub fn done(&self, ask: &str) {
        self.inside.answer(ask, "over");
    }

    /// Turns this one down, and whatever else that device asks. It isn't told. This also holds when saving failed, but
    /// only until the next start.
    pub fn block(&self, ask: &str) -> Result<()> {
        let mut state = self.inside.state();
        let Some(device) = state.asks.iter().find(|(known, _)| known.id == ask).map(|(ask, _)| ask.device.clone()) else {
            return Ok(());
        };
        let its: Vec<String> = state.asks.iter().filter(|(ask, _)| ask.device == device).map(|(ask, _)| ask.id.clone()).collect();
        let blocked = &mut state.membership.blocked;
        blocked.push(device);
        let too_many = blocked.len().saturating_sub(MOST_BLOCKED);
        blocked.drain(..too_many);
        let saved = (self.inside.save)(&state.membership).map_err(Error::NotSaved);
        drop(state);
        for ask in its {
            self.turn_down(&ask);
        }
        saved
    }

    pub fn rename(&self, name: &str) {
        self.inside.state().name = name.into();
        self.inside.stir();
    }

    /// Call it when the computer woke up or the network changed.
    pub fn wake(&self) {
        self.inside.stir();
    }
}

impl Drop for Doorbell {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// What the server tells: all that's open.
#[derive(Deserialize)]
struct Told {
    asks: Vec<Value>,
}

/// Why the socket ended.
#[derive(PartialEq, Eq)]
enum Ended {
    Lost,
    Replaced,
    TakenOff,
}

impl Inside {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn stir(&self) {
        self.stirred.send_modify(|times| *times += 1);
    }

    fn show(&self, state: &State) {
        let asks: Vec<Ask> = state.asks.iter().map(|(ask, _)| ask.clone()).collect();
        self.heard.send_if_modified(|heard| {
            let is_new = heard.asks != asks;
            heard.asks = asks;
            is_new
        });
    }

    fn answer(&self, id: &str, is: &'static str) {
        let mut state = self.state();
        if !state.asks.iter().any(|(ask, _)| ask.id == id) {
            return;
        }
        state.answers.insert(id.into(), is);
        if is != "shown" {
            state.asks.retain(|(ask, _)| ask.id != id);
            self.show(&state);
        }
        drop(state);
        self.stir();
    }

    /// Takes over what's open now, except for who is blocked and what's too much.
    fn hear(&self, told: Told) {
        let mut state = self.state();
        let state = &mut *state;
        let open: Vec<Ask> = all(told.asks);
        state.answers.retain(|id, _| open.iter().any(|ask| ask.id == *id));
        state.asks.retain(|(known, _)| open.iter().any(|ask| ask.id == known.id));
        let now = Instant::now();
        state.came.retain(|came| now.duration_since(*came) < HOUR);
        for ask in open {
            if state.asks.iter().any(|(known, _)| known.id == ask.id) || state.answers.contains_key(&ask.id) {
                continue;
            }
            if state.membership.blocked.contains(&ask.device) {
                state.answers.insert(ask.id, "declined");
            } else if state.came.len() < MOST_ASKS {
                state.came.push_back(now);
                state.asks.push((Ask { name: tidy(&ask.name), ..ask }, now));
            }
        }
        self.show(state);
    }

    /// The server ends them too, but it might not.
    fn forget_old(&self) {
        let mut state = self.state();
        state.asks.retain(|(_, since)| since.elapsed() < ASK_LASTS);
        self.show(&state);
    }

    /// All there is to say. Only what's new on this connection goes out.
    fn words(&self) -> Vec<String> {
        let state = self.state();
        let answers = state.answers.iter().map(|(id, is)| json!({"answer": {"id": id, "is": is}}).to_string());
        [json!({"card": card(&state.name, state.home_relay.as_ref())}).to_string()].into_iter().chain(answers).collect()
    }
}

async fn stay(inside: Arc<Inside>) {
    let mut pause = Pause::default();
    let mut stirs = inside.stirred.subscribe();
    loop {
        let (relay, token) = {
            let state = inside.state();
            (state.membership.relay.clone(), state.membership.token.clone())
        };
        stirs.mark_unchanged();
        let wait = match relay::dial(&relay, "/v1/account/hear", Some(&token.0)).await {
            Ok(socket) => {
                let since = Instant::now();
                match listen(&inside, socket).await {
                    Ended::TakenOff => break,
                    Ended::Replaced => REPLACED_PAUSE,
                    Ended::Lost => {
                        if since.elapsed() > GONE_AFTER {
                            pause = Pause::default();
                        }
                        pause.next()
                    }
                }
            }
            Err(Error::SignedOut) => break,
            Err(why) => {
                debug!("Can't hear who wants to join: {why}");
                pause.next()
            }
        };
        tokio::select! {
            () = sleep(wait) => {}
            _ = stirs.changed() => {}
        }
        inside.forget_old();
    }
    warn!("This home isn't in the account anymore.");
    inside.state().asks.clear();
    inside.heard.send_replace(Heard { is_over: true, asks: vec![] });
}

async fn listen(inside: &Inside, mut socket: Socket) -> Ended {
    let mut stirs = inside.stirred.subscribe();
    let mut said = HashSet::new();
    let mut gone_at = Instant::now() + GONE_AFTER;
    let mut ping_at = Instant::now() + PING_EVERY;
    loop {
        for word in inside.words() {
            if !said.contains(&word) {
                if !send(&mut socket, &word).await {
                    return Ended::Lost;
                }
                said.insert(word);
            }
        }
        tokio::select! {
            message = socket.next() => match message {
                Some(Ok(Message::Text(text))) if text == "pong" => gone_at = Instant::now() + GONE_AFTER,
                Some(Ok(Message::Text(text))) => if let Ok(told) = serde_json::from_str(&text) { inside.hear(told) },
                Some(Ok(Message::Close(frame))) => return match frame.map(|frame| frame.code.into()) {
                    Some(TAKEN_OFF) => Ended::TakenOff,
                    Some(REPLACED) => Ended::Replaced,
                    _ => Ended::Lost,
                },
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return Ended::Lost,
            },
            () = sleep_until(gone_at) => return Ended::Lost,
            () = sleep_until(ping_at) => {
                ping_at = Instant::now() + PING_EVERY;
                inside.forget_old();
                if !send(&mut socket, "ping").await {
                    return Ended::Lost;
                }
            }
            Ok(()) = stirs.changed() => {
                // After a sleep nobody may be there anymore.
                gone_at = gone_at.min(Instant::now() + ANSWER_WITHIN);
                if !send(&mut socket, "ping").await {
                    return Ended::Lost;
                }
            }
        }
    }
}

async fn send(socket: &mut Socket, word: &str) -> bool {
    matches!(timeout(ANSWER_WITHIN, socket.send(Message::Text(word.into()))).await, Ok(Ok(())))
}
