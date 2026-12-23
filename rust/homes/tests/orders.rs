//! Every order in which a hello, its welcome, a change and its answer can get lost, while the home stays as it is, starts
//! anew, or hears from another run of the same app. Whatever happens, nothing is done twice, and what the user is told about
//! it is true.

mod help;

use std::time::Duration;

use futures_util::{FutureExt, StreamExt, stream};
use guccibot_homes::{
    link::{Device, Frame, Home, HomeRecord, HomeSetup, Keys, KnownHome, Link, Me, Platform, join},
    *,
};
use help::*;
use serde_json::{Value, json};
use tokio::time::sleep;

/// What becomes of the home while the device isn't connected.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Meanwhile {
    Nothing,
    Restarts,
    StopsAndShares,
    HearsAnotherRun,
}

/// What a connection loses, and with it everything after that.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Loses {
    /// The device wants the change just after the connection broke.
    All,
    Hello,
    Welcome,
    Change,
    /// It breaks while the bots are at it.
    Work,
    Answer,
    Nothing,
}

const MEANWHILE: [Meanwhile; 4] =
    [Meanwhile::Nothing, Meanwhile::Restarts, Meanwhile::StopsAndShares, Meanwhile::HearsAnotherRun];
const FIRST: [Loses; 4] = [Loses::All, Loses::Change, Loses::Work, Loses::Answer];
const SECOND: [Loses; 5] = [Loses::Hello, Loses::Welcome, Loses::Change, Loses::Work, Loses::Answer];

/// The device wants a change on the first connection, which loses something, and so does the second. The third works.
#[derive(Debug, Clone, Copy)]
struct Order(Loses, Meanwhile, Loses, Meanwhile);

impl Order {
    fn all() -> impl Iterator<Item = Self> {
        FIRST.into_iter().flat_map(|first| {
            MEANWHILE.into_iter().flat_map(move |then| {
                SECOND
                    .into_iter()
                    .flat_map(move |second| MEANWHILE.into_iter().map(move |later| Self(first, then, second, later)))
            })
        })
    }

    /// What the user has to hear, and how often the bots begin it.
    fn expected(self) -> (Outcome, usize) {
        let Self(first, then, second, later) = self;
        let mut is_sent = first != Loses::All;
        let mut is_begun = matches!(first, Loses::Work | Loses::Answer);
        let mut is_same_home = true;
        for (meanwhile, loses) in [(then, second), (later, Loses::Nothing)] {
            is_same_home &= meanwhile == Meanwhile::Nothing;
            if matches!(loses, Loses::Hello | Loses::Welcome) {
                continue;
            }
            // From here on the device knows which home it has.
            if !is_same_home {
                return (Err(if is_sent { UNSURE } else { OUT_OF_REACH }.into()), is_begun.into());
            }
            is_sent = true;
            is_begun |= loses != Loses::Change;
        }
        (Ok(json!("done")), 1)
    }

    async fn safely(self) -> Option<String> {
        let check = std::panic::AssertUnwindSafe(self.check()).catch_unwind();
        check.await.unwrap_or_else(|_| Some(format!("{self:?} stopped")))
    }

    async fn check(self) -> Option<String> {
        let mut between = Between::start().await;
        let device = between.device().await;
        let outcome = self.go(&mut between, &device).await;
        // Whatever comes too late would be here by then.
        sleep(Duration::from_millis(50)).await;
        let (found, expected) = ((outcome, between.bots.count("save_secret")), self.expected());
        (found != expected).then(|| format!("{self:?}: {found:?} and not {expected:?}"))
    }

    async fn go(self, between: &mut Between, device: &TestHomes) -> Outcome {
        let Self(first, then, second, later) = self;
        if first == Loses::All {
            tokio::select! {
                () = between.pass(device, Loses::Nothing) => {}
                () = device.until_connected() => {}
            }
            device.until_out_of_reach().await;
        }
        let change = async {
            if first != Loses::All {
                device.until_connected().await;
            }
            device.homes.command("save_secret", json!({})).await
        };
        tokio::pin!(change);
        let connections = async {
            if first != Loses::All {
                between.pass(device, first).await;
            }
            between.wait(then).await;
            between.pass(device, second).await;
            between.wait(later).await;
            between.pass(device, Loses::Nothing).await;
        };
        within(SOON * 6, async {
            tokio::select! {
                outcome = &mut change => outcome,
                () = connections => panic!("{self:?}: the last connection broke"),
            }
        })
        .await
    }
}

const UNSURE: &str = "The connection to Mac mini broke just then. Look whether it worked before you try again.";
const OUT_OF_REACH: &str = "Can’t reach Mac mini now, so nothing was changed. Try again when it’s back.";

/// Is the home to the device, and the device to the home. It passes on what each says, and loses what the test wants.
struct Between {
    near: Home,
    who: (Keys, Me),
    known: KnownHome,
    host: Option<TestHost>,
    bots: Bots,
}

impl Between {
    async fn start() -> Self {
        let host = TestHost::start(on_loopback(), None).await;
        let (keys, me) = (Keys::new(), Me { name: "Test PC".into(), platform: Platform::Linux });
        let known = soon(join(&keys, &me, &host.link().await.parse().unwrap(), None)).await.unwrap();
        let setup = HomeSetup {
            keys: Keys::new(),
            name: "Mac mini".into(),
            record: HomeRecord::default(),
            relay: None,
            listen: on_loopback(),
            save: Box::new(|_| Ok(())),
        };
        let bots = host.bots.clone();
        Self { near: Home::start(setup).await, who: (keys, me), known, host: Some(host), bots }
    }

    async fn device(&self) -> TestHomes {
        let device = TestHomes::start("Test PC");
        device.done("join_home", json!({"code": self.near.invite().await.unwrap().link})).await;
        let state = device.until(|homes| homes["joining"]["is"] == "joined").await;
        device.done("use_home", json!({"id": state["joining"]["id"]})).await;
        device
    }

    /// A new connection to the home, by the device that this is to it.
    async fn far(&self) -> (Device, Link) {
        let (keys, me) = self.who.clone();
        let device = Device::start(keys, me, self.known.clone(), |_: &KnownHome| Ok(()));
        let link = soon(device.next()).await.unwrap();
        (device, link)
    }

    async fn wait(&mut self, meanwhile: Meanwhile) {
        match meanwhile {
            Meanwhile::Nothing => return,
            Meanwhile::Restarts => self.host = Some(self.host.take().unwrap().restart(on_loopback()).await),
            Meanwhile::StopsAndShares => {
                let host = &self.host.as_ref().unwrap().host;
                host.share(false).await.unwrap();
                host.share(true).await.unwrap();
            }
            Meanwhile::HearsAnotherRun => {
                let (_device, link) = self.far().await;
                link.send(Frame::Json(hello(99))).await.unwrap();
                while kind(&soon(link.receive()).await.unwrap()) != "welcome" {}
                return;
            }
        }
        // It listens somewhere else now.
        let link = self.host.as_ref().unwrap().link().await;
        let address = link.split("at=").nth(1).unwrap().split('&').next().unwrap();
        self.known.card.addresses = vec![address.replace("%3A", ":").parse().unwrap()];
    }

    /// One connection, until it loses this.
    async fn pass(&self, device: &TestHomes, loses: Loses) {
        let near = async {
            loop {
                // Or it waits a second or more before it tries again.
                device.homes.wake();
                if let Ok(link) = tokio::time::timeout(Duration::from_millis(400), self.near.next()).await {
                    return link.unwrap();
                }
            }
        };
        let near = soon(near).await;
        let (dialler, far) = self.far().await;
        let mut change = None;
        loop {
            tokio::select! {
                frame = near.receive() => {
                    // The device was woken while it dialled, and dropped this one before it was used. This end of it goes
                    // too, or it would come back in place of the next one.
                    let Some(frame) = frame else {
                        drop((dialler, far));
                        return Box::pin(self.pass(device, loses)).await;
                    };
                    let kind = kind(&frame);
                    match (kind.as_str(), loses) {
                        ("hello", Loses::Hello) | ("ask", Loses::Change) => return,
                        ("ask", Loses::Answer | Loses::Nothing) => self.bots.open_gate(),
                        _ => {}
                    }
                    if kind == "ask" {
                        change = number(&frame);
                    }
                    far.send(frame).await.unwrap();
                    if (kind.as_str(), loses) == ("ask", Loses::Work) {
                        return self.bots.until_done("save_secret", 1).await;
                    }
                }
                frame = far.receive() => {
                    let frame = frame.expect("the home stays");
                    match (kind(&frame).as_str(), loses) {
                        ("welcome", Loses::Welcome) => return,
                        // Not the one to a `stop` from when the device didn't know yet that the home is gone.
                        ("answer", Loses::Answer) if number(&frame) == change => return,
                        _ => {}
                    }
                    _ = near.send(frame).await;
                }
            }
        }
    }
}

fn hello(run: u64) -> Value {
    json!({"hello": {"version": 1, "app": "0.9.9", "name": "Test PC", "platform": "linux", "run": run}})
}

fn kind(frame: &Frame) -> String {
    let Frame::Json(word) = frame else { return "file".into() };
    word.as_object().and_then(|word| word.keys().next()).cloned().unwrap_or_default()
}

/// Which act or ask it is, or answers.
fn number(frame: &Frame) -> Option<u64> {
    let Frame::Json(word) = frame else { return None };
    word[kind(frame)]["id"].as_u64()
}

#[tokio::test(flavor = "multi_thread")]
async fn no_order_of_things_does_a_change_twice() {
    let wrong: Vec<String> =
        stream::iter(Order::all()).map(Order::safely).buffer_unordered(24).filter_map(async |it| it).collect().await;
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), Order::all().count(), wrong.join("\n"));
}
