//! A home and its devices through the real relay.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports, reason = "the relay's code is the same everywhere"))]

mod help;
#[path = "help/worker.rs"]
mod worker;

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use guccibot_link::*;
use help::*;
use serde_json::json;
use tokio::time::sleep;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use worker::*;

/// Joins with nothing but the code, as if the user typed it.
async fn joined_by_code(home: &TestHome, relay: &Relay) -> TestDevice {
    let keys = Keys::new();
    let code = home.home.invite().await.unwrap().code;
    device(keys.clone(), soon(join(&keys, &phone(), &code.parse().unwrap(), Some(relay))).await.unwrap())
}

fn is_off(standing: &Standing) -> bool {
    !matches!(standing, Standing::Connected { .. })
}

fn goes_by(route: Route) -> impl FnMut(&Standing) -> bool {
    move |standing| *standing == Standing::Connected { route }
}

/// The same code with its last character changed, or its first.
fn changed(code: &str, place: usize) -> Ticket {
    let mut code: Vec<char> = code.chars().collect();
    code[place] = if code[place] == 'A' { 'B' } else { 'A' };
    code.into_iter().collect::<String>().parse().unwrap()
}

macro_rules! relay_tests {
    ($($(#[$about:meta])* async fn $name:ident() $body:block)*) => {$(
        $(#[$about])*
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        #[cfg_attr(not(target_os = "linux"), ignore = "the relay runs in the tests on Linux")]
        async fn $name() $body
    )*};
}

relay_tests! {
    async fn joins_with_a_typed_code_and_then_connects() {
        let worker = Worker::start().await;
        let home = home(Listen::Off, Some(worker.relay.clone())).await;
        let invite = home.home.invite().await.unwrap();
        let try_with = async |ticket: Ticket| soon(join(&Keys::new(), &phone(), &ticket, Some(&worker.relay))).await;
        assert_eq!(try_with(changed(&invite.code, 8)).await, Err(Error::WrongCode));
        assert_eq!(try_with(changed(&invite.code, 0)).await, Err(Error::NoSuchCode));

        let keys = Keys::new();
        let ticket = invite.code.parse().unwrap();
        let known = soon(join(&keys, &phone(), &ticket, Some(&worker.relay))).await.unwrap();
        let device = device(keys, known);
        let (ours, theirs) = meet(&home.home, &device.device).await;
        assert_eq!((ours.route(), theirs.route()), (Route::Relay, Route::Relay));
        assert_eq!(home.home.here().borrow().problem, None);

        // It was good once, and its room is gone a moment later.
        soon(async { while try_with(ticket.clone()).await == Err(Error::CodeOver) { sleep(Duration::from_millis(300)).await } }).await;
        assert_eq!(try_with(ticket).await, Err(Error::NoSuchCode));
        assert_eq!(home.saved.lock().unwrap().devices.len(), 1);
    }

    async fn a_cancelled_code_has_no_room() {
        let worker = Worker::start().await;
        let home = home(Listen::Off, Some(worker.relay.clone())).await;
        let code: Ticket = home.home.invite().await.unwrap().code.parse().unwrap();
        home.home.cancel_invite();
        sleep(Duration::from_millis(500)).await;
        assert_eq!(soon(join(&Keys::new(), &phone(), &code, Some(&worker.relay))).await, Err(Error::NoSuchCode));
    }

    async fn a_stranger_gets_no_word_from_the_home() {
        let worker = Worker::start().await;
        let home = home(Listen::Off, Some(worker.relay.clone())).await;
        let friend = joined_by_code(&home, &worker.relay).await;
        let _links = meet(&home.home, &friend.device).await;
        // Knowing everything but a key doesn't help.
        let stranger = device(Keys::new(), friend.saved.lock().unwrap().clone());
        until(&mut stranger.device.standing(), SOON, |standing| matches!(standing, Standing::Offline { .. })).await;

        let url = format!("{}/v1/device/{}", worker.relay, home.keys.home_id()).replace("http", "ws");
        for said in [vec![], vec![1; 49], vec![2; 34], vec![9; 60_000]] {
            let (mut socket, _) = connect_async(&url).await.unwrap();
            socket.send(Message::Binary(said.into())).await.unwrap();
            let heard = within(Duration::from_secs(12), socket.next()).await;
            assert!(matches!(heard, Some(Ok(Message::Close(_)))), "{heard:?}");
        }
    }

    async fn a_removed_device_is_refused() {
        let worker = Worker::start().await;
        let home = home(Listen::Off, Some(worker.relay.clone())).await;
        let device = joined_by_code(&home, &worker.relay).await;
        let (ours, theirs) = meet(&home.home, &device.device).await;
        home.home.remove(&device.keys.public()).unwrap();
        assert_eq!((soon(ours.receive()).await, soon(theirs.receive()).await), (None, None));
        let is_refused = |standing: &Standing| matches!(standing, Standing::Refused { .. });
        until(&mut device.device.standing(), SOON, is_refused).await;
        let again = help::device(device.keys.clone(), device.saved.lock().unwrap().clone());
        until(&mut again.device.standing(), SOON, is_refused).await;
    }

    async fn the_relay_sees_only_what_is_encrypted() {
        let worker = Worker::start().await;
        let (relay, heard) = listen_in(&worker.relay).await;
        let home = home(Listen::Off, Some(relay.clone())).await;
        let code = home.home.invite().await.unwrap().code.replace('-', "");
        let keys = Keys::new();
        let known = soon(join(&keys, &phone(), &code.parse().unwrap(), Some(&relay))).await.unwrap();
        let device = device(keys, known);
        let (ours, theirs) = meet(&home.home, &device.device).await;
        let data = b"a picture of the cat ".repeat(10_000);
        for link in [&ours, &theirs] {
            link.send(Frame::Json(json!({"view": "the user's words"}))).await.unwrap();
            link.send(Frame::Bytes { id: 7, what: "a photo".into(), data: data.clone() }).await.unwrap();
        }
        for link in [&ours, &theirs] {
            soon(link.receive()).await.unwrap();
            soon(link.receive()).await.unwrap();
        }

        let heard = heard.lock().unwrap().clone();
        let saw = |what: &[u8]| heard.windows(what.len()).any(|part| part == what);
        // It does see what it needs, so the search works.
        assert!(heard.len() > 2 * data.len());
        assert!(saw(home.keys.home_id().to_string().as_bytes()));
        assert!(saw(format!("/v1/join/{}", &code[..3]).as_bytes()));
        let (home_key, device_key) = (home.keys.public().to_string(), device.keys.public().to_string());
        let bytes = |hex: &str| (0..32).map(|at| u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).unwrap()).collect::<Vec<_>>();
        let secrets = [
            code.as_bytes(), &code.as_bytes()[3..], b"the user's words", b"hello", b"said", b"view", b"picture of", b"a photo",
            b"Test phone", b"Test home", b"ios", home_key.as_bytes(), device_key.as_bytes(), &bytes(&home_key), &bytes(&device_key),
        ];
        for secret in secrets {
            assert!(!saw(secret), "the relay saw {:?}", String::from_utf8_lossy(secret));
        }
    }

    async fn a_large_frame_arrives_whole() {
        let worker = Worker::start().await;
        let home = home(Listen::Off, Some(worker.relay.clone())).await;
        let device = joined_by_code(&home, &worker.relay).await;
        let (ours, theirs) = meet(&home.home, &device.device).await;
        let data: Vec<u8> = (0..5 * 1024 * 1024_u32).map(|n| (n % 251) as u8).collect();
        let picture = Frame::Bytes { id: 1, what: "picture".into(), data };
        for (from, to) in [(&theirs, &ours), (&ours, &theirs)] {
            from.send(picture.clone()).await.unwrap();
            assert!(within(Duration::from_secs(30), to.receive()).await == Some(picture.clone()));
        }
    }

    async fn comes_back_when_the_home_restarts() {
        let worker = Worker::start().await;
        let TestHome { home, keys, saved } = home(Listen::Off, Some(worker.relay.clone())).await;
        let first = TestHome { home, keys, saved };
        let device = joined_by_code(&first, &worker.relay).await;
        let (_, theirs) = meet(&first.home, &device.device).await;
        let record = first.saved.lock().unwrap().clone();
        drop(first.home);
        assert_eq!(soon(theirs.receive()).await, None);
        until(&mut device.device.standing(), SOON, |standing| matches!(standing, Standing::Offline { .. })).await;
        let home = home_again(first.keys, record, Listen::Off, Some(worker.relay.clone())).await;
        echo(&home.home);
        within(Duration::from_secs(20), next_that_works(&device.device)).await;
    }

    async fn comes_back_when_the_network_does() {
        let worker = Worker::start().await;
        let wire = Wire::to(worker.address()).await;
        let relay: Relay = format!("http://{}", wire.address).parse().unwrap();
        let home = home(Listen::Off, Some(relay.clone())).await;
        let device = joined_by_code(&home, &relay).await;
        echo(&home.home);
        let mut _link = soon(next_that_works(&device.device)).await;
        for mood in [Mood::Broken, Mood::Silent] {
            wire.turn(mood);
            // Without this it takes 18 seconds, which the tests on the local network wait for.
            device.device.wake();
            let lost = until(&mut device.device.standing(), SOON, is_off).await;
            assert!(!matches!(lost, Standing::Refused { .. }));
            wire.turn(Mood::Works);
            home.home.wake();
            device.device.wake();
            _link = within(Duration::from_secs(20), next_that_works(&device.device)).await;
        }
    }

    async fn moves_between_the_local_way_and_the_relay() {
        let worker = Worker::start().await;
        let real = free_address().await;
        let wire = Wire::to(real).await;
        let home = home(behind(wire.address, real), Some(worker.relay.clone())).await;
        let device = home.with_device().await;
        let mut standing = device.device.standing();
        // Whichever was first, it ends up on the local one.
        until(&mut standing, SOON, goes_by(Route::Local)).await;

        wire.turn(Mood::Broken);
        until(&mut standing, SOON, goes_by(Route::Relay)).await;
        let theirs = soon(async {
            loop {
                let link = device.device.next().await.unwrap();
                if link.route() == Route::Relay { break link }
            }
        }).await;
        let ours = soon(async {
            loop {
                let link = home.home.next().await.unwrap();
                if link.route() == Route::Relay && link.send(Frame::Json(json!("over the relay"))).await.is_ok() { break link }
            }
        }).await;
        assert_eq!(soon(theirs.receive()).await, Some(Frame::Json(json!("over the relay"))));

        // What's on its way still arrives by the old one while the device moves.
        for number in 0..40 {
            theirs.send(Frame::Json(json!(number))).await.unwrap();
        }
        wire.turn(Mood::Works);
        device.device.wake();
        until(&mut standing, SOON, goes_by(Route::Local)).await;
        for number in 0..40 {
            assert_eq!(soon(ours.receive()).await, Some(Frame::Json(json!(number))));
        }
        assert_eq!(soon(ours.receive()).await, None);
        let theirs = soon(device.device.next()).await.unwrap();
        let ours = soon(home.home.next()).await.unwrap();
        assert_eq!((ours.route(), theirs.route()), (Route::Local, Route::Local));
        check(&ours, &theirs).await;
    }

    async fn a_copy_of_the_home_takes_its_place_and_the_first_one_says_so() {
        let worker = Worker::start().await;
        let first = home(Listen::Off, Some(worker.relay.clone())).await;
        // It's at the relay for sure once a device came that way.
        let device = joined_by_code(&first, &worker.relay).await;
        let _links = meet(&first.home, &device.device).await;
        let _copy = home_again(first.keys.clone(), HomeRecord::default(), Listen::Off, Some(worker.relay.clone())).await;
        let here = until(&mut first.home.here(), SOON, |here| here.problem.is_some()).await;
        assert!(here.problem.unwrap().contains("copy of this home"));
    }
}
