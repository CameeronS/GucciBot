//! Finding a home by signing in, with the real server.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports, reason = "the server's code is the same everywhere"))]

mod help;
#[path = "../../link/tests/help/worker.rs"]
mod worker;

use std::sync::{Arc, Mutex};

use guccibot_homes::*;
use help::*;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};
use worker::Worker;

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
                    let header = line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length"));
                    if let Some((_, value)) = header {
                        length = value.trim().parse().unwrap();
                    }
                    line.clear();
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).await.unwrap();
                all.lock().unwrap().push(serde_json::from_slice(&body).unwrap());
                stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").await.unwrap();
            }
        });
        let vars = json!({"MAIL_URL": format!("http://{address}/emails"), "MAIL_KEY": "test", "MAIL_FROM": "GucciBot <hello@example.com>"});
        Self { worker: Worker::start_with(vars).await, mails }
    }

    /// The code in the last mail.
    fn code(&self) -> String {
        self.mails.lock().unwrap().last().unwrap()["subject"].as_str().unwrap()[..6].into()
    }

    async fn sign_in(&self, device: &TestHomes) {
        device.until(|homes| homes["account"]["is"] == "out").await;
        device.done("send_code", json!({"email": "ada@example.com"})).await;
        assert_eq!(device.state()["account"]["is"], "code");
        device.done("enter_code", json!({"code": self.code()})).await;
        assert_eq!(device.state()["account"]["is"], "in");
    }

    fn device(&self, name: &str, host: Option<Host>) -> TestHomes {
        TestHomes::with(name, host, Some(self.worker.relay.clone()), HomesFile::default(), HomesSecrets::default())
    }
}

macro_rules! account_tests {
    ($($(#[$about:meta])* async fn $name:ident() $body:block)*) => {$(
        $(#[$about])*
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        #[cfg_attr(not(target_os = "linux"), ignore = "the server runs in the tests on Linux")]
        async fn $name() $body
    )*};
}

account_tests! {
    async fn asks_the_home_for_a_code_and_joins() {
        let server = Server::start().await;
        let host = TestHost::start(on_loopback(), Some(server.worker.relay.clone())).await;
        let mac = server.device("", Some(host.host.clone()));
        server.sign_in(&mac).await;
        mac.done("add_home", json!({"id": host.id()})).await;
        let homes = mac.state()["account"]["homes"].clone();
        assert_eq!((&homes[0]["id"], &homes[0]["name"]), (&json!(host.id()), &json!("Mac mini")));
        assert!(host.secrets.lock().unwrap().membership.is_some());

        let phone = server.device("Test phone", None);
        phone.until(|homes| homes["account"]["is"] == "out").await;
        phone.done("send_code", json!({"email": "ada@example.com"})).await;
        let code = server.code();
        let wrong = if code == "000000" { "000001" } else { "000000" };
        assert!(phone.command("enter_code", json!({"code": wrong})).await.is_err());
        assert_eq!(phone.state()["account"]["is"], "code");
        phone.done("enter_code", json!({"code": code})).await;
        let account = phone.state()["account"].clone();
        assert_eq!((account["homes"].as_array().unwrap().len(), account["devices"].as_array().unwrap().len()), (1, 2));

        phone.done("ask_home", json!({"id": host.id()})).await;
        assert_eq!(phone.state()["account"]["asked"]["home"], host.id());
        let asked = mac.until(|homes| homes["asks"][0]["code"].is_string()).await;
        let ask = &asked["asks"][0];
        assert_eq!((&ask["home"], &ask["name"]), (&json!("this"), &json!("Test phone")));
        assert_eq!(asked["here"]["invite"], Value::Null, "only the ask shows it");
        phone.until(|homes| homes["account"]["asked"]["is"] == "shown").await;
        phone.done("join_home", json!({"code": ask["code"]})).await;
        phone.until(|homes| homes["joining"]["is"] == "joined").await;
        assert_eq!(phone.state()["account"]["asked"]["home"], host.id());
        phone.done("use_home", json!({"id": host.id()})).await;
        assert_eq!(phone.state()["account"]["asked"], Value::Null);
        phone.until_connected().await;
        mac.until(|homes| homes["asks"] == json!([])).await;

        // A joined device hears of the next one too, and turns it down.
        let laptop = server.device("Laptop", None);
        server.sign_in(&laptop).await;
        laptop.done("ask_home", json!({"id": host.id()})).await;
        let ask = phone.until(|homes| homes["asks"][0]["code"].is_string()).await["asks"][0].clone();
        assert_eq!((&ask["home"], &ask["name"]), (&json!(host.id()), &json!("Laptop")));
        phone.done("turn_down", json!({"id": ask["id"]})).await;
        mac.until(|homes| homes["asks"] == json!([])).await;
        laptop.until(|homes| homes["account"]["asked"]["is"] == "declined").await;
        laptop.done("cancel_ask", json!({})).await;
        assert_eq!(laptop.state()["account"]["asked"], Value::Null);

        // Taken back before anyone answered.
        laptop.done("ask_home", json!({"id": host.id()})).await;
        mac.until(|homes| homes["asks"][0]["name"] == "Laptop").await;
        laptop.done("cancel_ask", json!({})).await;
        mac.until(|homes| homes["asks"] == json!([])).await;

        // Signing out leaves the joined home alone.
        phone.done("sign_out", json!({})).await;
        assert_eq!(phone.state()["account"], json!({"is": "out"}));
        assert!(phone.secrets.lock().unwrap().account.is_none());
        assert_eq!(phone.standing()["is"], "connected");
    }

    async fn a_joined_device_adds_the_home_to_its_account() {
        let server = Server::start().await;
        let host = TestHost::start(on_loopback(), Some(server.worker.relay.clone())).await;
        let phone = server.device("Test phone", None);
        phone.join(&host).await;
        assert!(phone.command("add_home", json!({"id": host.id()})).await.is_err(), "not signed in");
        server.sign_in(&phone).await;
        phone.done("add_home", json!({"id": host.id()})).await;
        assert_eq!(phone.state()["account"]["homes"][0]["id"], host.id());
        phone.done("drop_home", json!({"id": host.id()})).await;
        assert_eq!(phone.state()["account"]["homes"], json!([]));

        // Signed out from elsewhere.
        let laptop = server.device("Laptop", None);
        server.sign_in(&laptop).await;
        let devices = laptop.state()["account"]["devices"].clone();
        let id = devices.as_array().unwrap().iter().find(|device| device["isThis"] == false).unwrap()["id"].clone();
        laptop.done("end_sign_in", json!({"id": id})).await;
        assert_eq!(laptop.state()["account"]["devices"].as_array().unwrap().len(), 1);
        phone.homes.wake();
        phone.until(|homes| homes["account"]["is"] == "out").await;
        laptop.done("delete_account", json!({})).await;
        assert_eq!(laptop.state()["account"], json!({"is": "out"}));
    }

    async fn joins_with_a_typed_code_through_the_server() {
        let server = Server::start().await;
        let host = TestHost::start(guccibot_homes::link::Listen::Off, Some(server.worker.relay.clone())).await;
        let phone = server.device("Test phone", None);
        let code = host.host.invite().await.unwrap().code;
        phone.done("join_home", json!({"code": code})).await;
        phone.until(|homes| homes["joining"]["is"] == "joined").await;
        phone.done("use_home", json!({"id": host.id()})).await;
        phone.until_connected().await;
        assert_eq!(phone.standing()["route"], "relay");
    }
}
