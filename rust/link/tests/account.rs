//! Signing in, and joining a home that was found that way, with the real server.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports, reason = "the relay's code is the same everywhere"))]

mod help;
#[path = "help/worker.rs"]
mod worker;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use guccibot_link::*;
use help::*;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    time::sleep,
};
use tokio_tungstenite::{accept_async, tungstenite::Message};
use worker::Worker;

const RINGS: Duration = Duration::from_secs(20);

/// The account server, and a mail service that keeps what it gets.
struct Server {
    worker: Worker,
    mails: Arc<Mutex<Vec<Value>>>,
}

impl Server {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let mails = Arc::<Mutex<Vec<Value>>>::default();
        let all = mails.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let mut stream = BufReader::new(stream);
                let (mut length, mut line) = (0, String::new());
                while stream.read_line(&mut line).await.unwrap() > 2 {
                    if let Some((name, value)) =
                        line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                    {
                        length = value.trim().parse().unwrap_or_else(|_| panic!("{name}"));
                    }
                    line.clear();
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).await.unwrap();
                all.lock().unwrap().push(serde_json::from_slice(&body).unwrap());
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").await;
            }
        });
        let vars = json!({"MAIL_URL": format!("http://{address}/emails"), "MAIL_KEY": "test", "MAIL_FROM": "GucciBot <hello@example.com>"});
        Self { worker: Worker::start_with(vars).await, mails }
    }

    fn relay(&self) -> &Relay {
        &self.worker.relay
    }

    /// The code in the last mail.
    fn code(&self) -> String {
        self.mails.lock().unwrap().last().unwrap()["subject"].as_str().unwrap()[..6].into()
    }

    async fn sign_in(&self, email: &str) -> Account {
        let sent = send_code(self.relay(), email).await.unwrap();
        sent.enter(&self.code(), &phone()).await.unwrap()
    }
}

struct Rung {
    bell: Doorbell,
    saved: Saved<Membership>,
}

fn ring(membership: Membership, relay: &Relay) -> Rung {
    let saved = Saved::new(Mutex::new(membership.clone()));
    let save = {
        let saved = saved.clone();
        Box::new(move |membership: &Membership| {
            *saved.lock().unwrap() = membership.clone();
            Ok(())
        })
    };
    Rung { bell: Doorbell::start(membership, "Test home", Some(relay.clone()), save), saved }
}

/// Adds a home to the account, and waits until it hears.
async fn added(account: &Account, keys: &Keys, relay: &Relay) -> Rung {
    let membership = Membership::begin(&account.ticket().await.unwrap(), keys, "Test home", Some(relay)).await.unwrap();
    let rung = ring(membership, relay);
    is_on(account).await;
    rung
}

async fn is_on(account: &Account) {
    within(RINGS, async {
        while !account.look().await.unwrap().homes[0].is_on {
            sleep(Duration::from_millis(100)).await
        }
    })
    .await;
}

async fn one_ask(rung: &Rung) -> Ask {
    until(&mut rung.bell.heard(), RINGS, |heard| heard.asks.len() == 1).await.asks.remove(0)
}

/// Its answers up to and with the last one that's waited for.
async fn answer(asked: &mut Asked, last: Answer) {
    within(RINGS, async { while asked.next().await.expect("it goes on") != last {} }).await;
}

macro_rules! account_tests {
    ($($(#[$about:meta])* async fn $name:ident() $body:block)*) => {$(
        $(#[$about])*
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        #[cfg_attr(not(target_os = "linux"), ignore = "the relay runs in the tests on Linux")]
        async fn $name() $body
    )*};
}

account_tests! {
    async fn signs_in_finds_the_home_and_joins_with_the_code_it_shows() {
        let server = Server::start().await;
        let relay = server.relay();
        assert_eq!(can_sign_in(relay).await, Ok(true));
        assert_eq!(send_code(relay, "nobody").await.unwrap_err(), Error::NotAnEmail);
        let sent = send_code(relay, " Ada@example.com ").await.unwrap();
        let code = server.code();
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for typed in [wrong, "", "12345", "abcdef"] {
            assert_eq!(sent.enter(typed, &phone()).await, Err(Error::WrongCode));
        }
        let account = sent.enter(&format!(" {} {}", &code[..3], &code[3..]), &phone()).await.unwrap();
        assert_eq!(sent.enter(&code, &phone()).await, Err(Error::CodeOver));
        assert_eq!(account.email, "ada@example.com");

        let home = home(Listen::Off, Some(relay.clone())).await;
        let rung = added(&account, &home.keys, relay).await;
        let listed = account.look().await.unwrap();
        assert_eq!((listed.homes[0].id, listed.homes[0].name.as_str()), (home.keys.home_id(), "Test home"));
        assert!(listed.devices[0].is_this);

        let mut asked = account.ask(&listed.homes[0].id).await.unwrap();
        assert_eq!(asked.next().await, Some(Answer::Waiting { is_on: true }));
        let ask = one_ask(&rung).await;
        assert_eq!((ask.name.as_str(), ask.platform), ("Test phone", Platform::Ios));
        let invite = home.home.invite().await.unwrap();
        rung.bell.showed(&ask.id);
        answer(&mut asked, Answer::Shown).await;

        let keys = Keys::new();
        let known = soon(join(&keys, &phone(), &invite.code.parse().unwrap(), listed.homes[0].relay.as_ref())).await.unwrap();
        let device = device(keys, known);
        meet(&home.home, &device.device).await;
        asked.withdraw().await.unwrap();
        until(&mut rung.bell.heard(), RINGS, |heard| heard.asks.is_empty()).await;

        // Who's signed out of the account keeps the homes it joined.
        account.sign_out().await.unwrap();
        assert_eq!(account.look().await, Err(Error::SignedOut));
        account.sign_out().await.unwrap();
        assert_eq!(home.home.here().borrow().devices.len(), 1);
    }

    async fn a_home_turns_a_device_down_or_blocks_it_for_good() {
        let server = Server::start().await;
        let relay = server.relay();
        let account = server.sign_in("ada@example.com").await;
        let keys = Keys::new();
        let rung = added(&account, &keys, relay).await;
        let mut asked = account.ask(&keys.home_id()).await.unwrap();
        rung.bell.turn_down(&one_ask(&rung).await.id);
        assert!(rung.bell.heard().borrow().asks.is_empty());
        answer(&mut asked, Answer::Declined).await;
        assert_eq!(asked.next().await, None);

        let mut asked = account.ask(&keys.home_id()).await.unwrap();
        rung.bell.block(&one_ask(&rung).await.id).unwrap();
        answer(&mut asked, Answer::Declined).await;

        // Also after a restart, and only this device.
        let saved = rung.saved.lock().unwrap().clone();
        let saved = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        drop(rung);
        let rung = ring(saved, relay);
        let mut heard = rung.bell.heard();
        heard.mark_unchanged();
        let mut asked = account.ask(&keys.home_id()).await.unwrap();
        answer(&mut asked, Answer::Declined).await;
        assert!(!heard.has_changed().unwrap(), "nobody at the home is bothered with it");
        let other = server.sign_in("ada@example.com").await;
        other.ask(&keys.home_id()).await.unwrap();
        one_ask(&rung).await;
    }

    async fn another_account_cant_ask() {
        let server = Server::start().await;
        let owner = server.sign_in("ada@example.com").await;
        let other = server.sign_in("eve@example.com").await;
        let keys = Keys::new();
        let rung = added(&owner, &keys, server.relay()).await;
        assert_eq!(other.look().await.unwrap().homes, []);
        assert_eq!(other.ask(&keys.home_id()).await.unwrap_err(), Error::NoSuchHome);
        owner.ask(&keys.home_id()).await.unwrap();
        one_ask(&rung).await;
    }

    async fn a_device_is_signed_out_from_another_and_a_deleted_account_ends_all() {
        let server = Server::start().await;
        let (laptop, lost) = (server.sign_in("ada@example.com").await, server.sign_in("ada@example.com").await);
        laptop.end(&lost.id).await.unwrap();
        assert_eq!(lost.look().await, Err(Error::SignedOut));
        assert_eq!(laptop.look().await.unwrap().devices.len(), 1);

        let rung = added(&laptop, &Keys::new(), server.relay()).await;
        laptop.delete().await.unwrap();
        until(&mut rung.bell.heard(), RINGS, |heard| heard.is_over).await;
        assert_eq!(laptop.look().await, Err(Error::SignedOut));
        // It's off already, which is what it wanted.
        let membership = rung.saved.lock().unwrap().clone();
        membership.leave().await.unwrap();
        assert_eq!(server.sign_in("ada@example.com").await.look().await.unwrap().homes, []);
    }

    async fn a_home_takes_itself_off() {
        let server = Server::start().await;
        let account = server.sign_in("ada@example.com").await;
        let ticket = account.ticket().await.unwrap();
        let ticket: HomeTicket = serde_json::from_value(serde_json::to_value(&ticket).unwrap()).unwrap();
        let membership = Membership::begin(&ticket, &Keys::new(), "Test home", None).await.unwrap();
        assert_eq!(account.look().await.unwrap().homes[0].relay, None);
        assert_eq!(Membership::begin(&ticket, &Keys::new(), "Test home", None).await, Err(Error::SignedOut), "it's good once");
        let rung = ring(membership.clone(), server.relay());
        is_on(&account).await;
        rung.bell.rename("Another name");
        within(RINGS, async { while account.look().await.unwrap().homes[0].name != "Another name" { sleep(Duration::from_millis(100)).await } }).await;
        membership.leave().await.unwrap();
        until(&mut rung.bell.heard(), RINGS, |heard| heard.is_over).await;
        assert_eq!(account.look().await.unwrap().homes, []);
    }

    async fn an_answer_given_without_a_network_arrives_later() {
        let server = Server::start().await;
        let wire = Wire::to(server.worker.address()).await;
        let through: Relay = format!("http://{}", wire.address).parse().unwrap();
        let account = server.sign_in("ada@example.com").await;
        let keys = Keys::new();
        // The home reaches the server by a way that breaks, and the device by another.
        let mut ticket = serde_json::to_value(account.ticket().await.unwrap()).unwrap();
        ticket["relay"] = json!(through);
        let membership = Membership::begin(&serde_json::from_value(ticket).unwrap(), &keys, "Test home", None).await.unwrap();
        let rung = ring(membership, server.relay());
        is_on(&account).await;
        let mut asked = account.ask(&keys.home_id()).await.unwrap();
        let ask = one_ask(&rung).await;
        wire.turn(Mood::Broken);
        rung.bell.turn_down(&ask.id);
        sleep(Duration::from_secs(1)).await;
        wire.turn(Mood::Works);
        rung.bell.wake();
        answer(&mut asked, Answer::Declined).await;
    }

    async fn without_mail_there_is_no_sign_in() {
        let worker = Worker::start().await;
        assert_eq!(can_sign_in(&worker.relay).await, Ok(false));
        assert_eq!(send_code(&worker.relay, "ada@example.com").await.unwrap_err(), Error::NoSignIn);
        drop(worker);
        let nobody: Relay = format!("http://{}", free_address().await).parse().unwrap();
        assert_eq!(can_sign_in(&nobody).await, Err(Error::AccountUnreachable));
    }

    async fn a_home_shows_only_a_few_even_when_the_server_makes_them_up() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay: Relay = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        tokio::spawn(async move {
            let mut socket = accept_async(listener.accept().await.unwrap().0).await.unwrap();
            for round in 0..20 {
                let one = |number: i32| json!({"id": format!("{round}-{number}"), "device": format!("{round}-{number}"), "name": "x\n".repeat(200), "platform": "ios", "at": "2026-12-22T10:00:00Z"});
                let asks: Vec<Value> = (0..3).map(one).chain([json!({"nonsense": true})]).collect();
                socket.send(Message::Text(json!({"asks": asks}).to_string().into())).await.unwrap();
            }
            socket.send(Message::Text(r#"{"asks":[{"id":"last","device":"last","name":"x","platform":"ios","at":"2026-12-22T10:00:00Z"}]}"#.into())).await.unwrap();
            while socket.next().await.is_some() {}
        });
        let membership = json!({"relay": relay, "token": "secret-token", "home": Keys::new().home_id(), "blocked": []});
        let membership: Membership = serde_json::from_value(membership).unwrap();
        assert!(!format!("{membership:?}").contains("secret-token"));
        let rung = ring(membership, &relay);
        let mut heard = rung.bell.heard();
        let mut seen = std::collections::HashSet::new();
        let _ = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                for ask in &heard.borrow_and_update().asks {
                    assert_eq!(ask.name.chars().count(), 64);
                    seen.insert(ask.id.clone());
                }
                heard.changed().await.unwrap();
            }
        }).await;
        assert!(seen.len() <= 5, "{seen:?}");
        assert!(rung.bell.heard().borrow().asks.is_empty(), "the last one came after too many");
    }
}
