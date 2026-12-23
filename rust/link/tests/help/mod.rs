//! What the tests share: a home and devices on this computer, and a network that can be broken.
#![allow(dead_code, reason = "each test file uses a part of it")]

use std::{
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

use guccibot_link::*;
use serde_json::json;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, watch},
    time::{Instant, sleep_until, timeout},
};

/// Long enough for anything but the waits a test is about.
pub const SOON: Duration = Duration::from_secs(10);

pub async fn soon<T>(what: impl Future<Output = T>) -> T {
    within(SOON, what).await
}

pub async fn within<T>(limit: Duration, what: impl Future<Output = T>) -> T {
    timeout(limit, what).await.unwrap_or_else(|_| panic!("nothing happened within {limit:?}"))
}

/// What a holder keeps on disk.
pub type Saved<T> = Arc<Mutex<T>>;

pub struct TestHome {
    pub home: Home,
    pub keys: Keys,
    pub saved: Saved<HomeRecord>,
}

pub fn on_loopback() -> Listen {
    Listen::At { address: "127.0.0.1:0".parse().unwrap(), told: vec![] }
}

/// The home is reached by way of `told`, which a test can break.
pub fn behind(told: SocketAddr, address: SocketAddr) -> Listen {
    Listen::At { address, told: vec![told] }
}

pub async fn home(listen: Listen, relay: Option<Relay>) -> TestHome {
    home_again(Keys::new(), HomeRecord::default(), listen, relay).await
}

pub async fn home_again(keys: Keys, record: HomeRecord, listen: Listen, relay: Option<Relay>) -> TestHome {
    log();
    let saved = Saved::new(Mutex::new(record.clone()));
    let save = {
        let saved = saved.clone();
        Box::new(move |record: &HomeRecord| {
            *saved.lock().unwrap() = record.clone();
            Ok(())
        })
    };
    let setup = HomeSetup { keys: keys.clone(), name: "Test home".into(), record, relay, listen, save };
    TestHome { home: Home::start(setup).await, keys, saved }
}

pub fn pc() -> Me {
    Me { name: "Test PC".into(), platform: Platform::Windows }
}

pub struct TestDevice {
    pub device: Device,
    pub keys: Keys,
    pub saved: Saved<KnownHome>,
}

pub fn device(keys: Keys, known: KnownHome) -> TestDevice {
    let saved = Saved::new(Mutex::new(known.clone()));
    let save = {
        let saved = saved.clone();
        move |home: &KnownHome| {
            *saved.lock().unwrap() = home.clone();
            Ok(())
        }
    };
    TestDevice { device: Device::start(keys.clone(), pc(), known, save), keys, saved }
}

impl TestHome {
    /// Joins a new device by its link, and keeps it running.
    pub async fn with_device(&self) -> TestDevice {
        let keys = Keys::new();
        let ticket: Ticket = self.home.invite().await.unwrap().link.parse().unwrap();
        device(keys.clone(), soon(join(&keys, &pc(), &ticket, None)).await.unwrap())
    }
}

/// Both ends of a new link, which work.
pub async fn meet(home: &Home, device: &Device) -> (Link, Link) {
    let (ours, theirs) = soon(async { tokio::join!(home.next(), device.next()) }).await;
    let (ours, theirs) = (ours.unwrap(), theirs.unwrap());
    check(&ours, &theirs).await;
    (ours, theirs)
}

/// That frames arrive in both directions.
pub async fn check(one: &Link, other: &Link) {
    for (from, to) in [(one, other), (other, one)] {
        let frame = Frame::Json(json!({"said": "hello"}));
        from.send(frame.clone()).await.unwrap();
        assert_eq!(soon(to.receive()).await, Some(frame));
    }
}

/// The home sends back whatever it gets, on every link there ever is.
pub fn echo(home: &Home) {
    let home = home.clone();
    tokio::spawn(async move {
        while let Some(link) = home.next().await {
            tokio::spawn(async move {
                while let Some(frame) = link.receive().await {
                    let _ = link.send(frame).await;
                }
            });
        }
    });
}

/// The device's next link on which the home echoes.
pub async fn next_that_works(device: &Device) -> Link {
    loop {
        let link = device.next().await.expect("the device goes on");
        let frame = Frame::Json(json!("anyone there?"));
        if link.send(frame.clone()).await.is_ok() && link.receive().await == Some(frame) {
            return link;
        }
    }
}

pub async fn until<T: Clone>(watched: &mut watch::Receiver<T>, limit: Duration, is_it: impl FnMut(&T) -> bool) -> T {
    within(limit, watched.wait_for(is_it)).await.unwrap().clone()
}

/// A stretch of network between two sockets.
#[derive(Clone)]
pub struct Wire {
    pub address: SocketAddr,
    mood: watch::Sender<Mood>,
    /// How many bytes went to the target, and came from there.
    carried: Arc<[AtomicUsize; 2]>,
    /// How long each byte is on its way.
    delay: watch::Sender<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Works,
    /// Nothing gets through and nobody is told, like a laptop that lost its Wi-Fi.
    Silent,
    /// Every connection breaks, and no new one is taken.
    Broken,
}

impl Wire {
    pub async fn to(target: SocketAddr) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (mood, delay) = (watch::Sender::new(Mood::Works), watch::Sender::new(Duration::ZERO));
        let wire = Self { address, mood: mood.clone(), carried: Arc::default(), delay: delay.clone() };
        let carried = wire.carried.clone();
        tokio::spawn(async move {
            while let Ok((near, _)) = listener.accept().await {
                let (mood, delay, carried) = (mood.subscribe(), delay.subscribe(), carried.clone());
                tokio::spawn(async move {
                    if *mood.borrow() == Mood::Broken {
                        return;
                    }
                    let Ok(far) = TcpStream::connect(target).await else { return };
                    // As the ends themselves do, or small messages would wait for each other here.
                    for end in [&near, &far] {
                        end.set_nodelay(true).unwrap();
                    }
                    let ((near_in, near_out), (far_in, far_out)) = (near.into_split(), far.into_split());
                    let mut end = mood.clone();
                    tokio::select! {
                        () = carry(near_in, far_out, mood.clone(), delay.clone(), &carried[0]) => {}
                        () = carry(far_in, near_out, mood, delay, &carried[1]) => {}
                        _ = end.wait_for(|mood| *mood == Mood::Broken) => {}
                    }
                });
            }
        });
        wire
    }

    pub fn turn(&self, mood: Mood) {
        log::debug!(target: "guccibot_test", "The network: {mood:?}");
        self.mood.send_replace(mood);
    }

    /// Everything takes this long from now on, in each direction.
    pub fn delay(&self, time: Duration) {
        self.delay.send_replace(time);
    }

    /// How many bytes went to the target so far, and came from there.
    pub fn carried(&self) -> [usize; 2] {
        [&self.carried[0], &self.carried[1]].map(|bytes| bytes.load(Relaxed))
    }
}

async fn carry(
    mut from: impl AsyncReadExt + Unpin, mut to: impl AsyncWriteExt + Unpin, mut mood: watch::Receiver<Mood>,
    delay: watch::Receiver<Duration>, carried: &AtomicUsize,
) {
    let (to_deliver, mut deliveries) = mpsc::unbounded_channel::<(Instant, Vec<u8>)>();
    let take = async {
        let mut bytes = vec![0; 1 << 16];
        while let Ok(length @ 1..) = from.read(&mut bytes).await {
            // What was lost in silence stays lost.
            if *mood.borrow_and_update() == Mood::Silent {
                std::future::pending::<()>().await;
            }
            carried.fetch_add(length, Relaxed);
            let due = Instant::now() + *delay.borrow();
            _ = to_deliver.send((due, bytes[..length].to_vec()));
        }
        // What's still on its way arrives.
        drop(to_deliver);
        std::future::pending().await
    };
    let deliver = async {
        while let Some((due, bytes)) = deliveries.recv().await {
            // A timer is only good to a millisecond, so there's none without a delay.
            if due > Instant::now() {
                sleep_until(due).await;
            }
            if to.write_all(&bytes).await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        () = take => {}
        () = deliver => {}
    }
}

/// A free port that nothing listens on yet.
pub async fn free_address() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap()
}

/// `LINK_LOG=1 cargo test -- --nocapture` shows what the crate does, and when.
pub fn log() {
    struct Print(std::time::Instant);
    impl log::Log for Print {
        fn enabled(&self, about: &log::Metadata) -> bool {
            about.target().starts_with("guccibot")
        }
        fn log(&self, record: &log::Record) {
            if self.enabled(record.metadata()) {
                eprintln!("{:7.3} {}: {}", self.0.elapsed().as_secs_f64(), record.target(), record.args());
            }
        }
        fn flush(&self) {}
    }
    if std::env::var_os("LINK_LOG").is_some() && log::set_boxed_logger(Box::new(Print(std::time::Instant::now()))).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
    }
}
