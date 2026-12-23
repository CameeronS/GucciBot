//! A home and its devices on one network, without a relay.

mod help;

use std::time::Duration;

use guccibot_link::*;
use help::*;
use serde_json::json;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::Instant,
};

fn wrong(code: &str) -> String {
    let last = if code.ends_with('A') { 'B' } else { 'A' };
    format!("{}{last}", &code[..code.len() - 1])
}

/// The link with another code in it, as if it was mistyped.
fn with_code(link: &str, code: &str) -> Ticket {
    let (_, addresses) = link.split_once('?').unwrap();
    format!("guccibot://join/{}?{addresses}", code.replace('-', "")).parse().unwrap()
}

// MARK: Joining

#[tokio::test]
async fn joins_with_the_right_code_and_then_connects() {
    let home = home(on_loopback(), None).await;
    let invite = home.home.invite().await.unwrap();
    assert_eq!(home.home.here().borrow().invite.as_ref(), Some(&invite));

    let keys = Keys::new();
    let known = soon(join(&keys, &pc(), &invite.link.parse().unwrap(), None)).await.unwrap();
    assert_eq!((known.key, known.card.id, known.card.name.as_str()), (home.keys.public(), home.keys.home_id(), "Test home"));
    let saved = home.saved.lock().unwrap().devices.clone();
    assert_eq!((saved[0].id, saved[0].name.as_str(), saved[0].platform), (keys.public(), "Test PC", Platform::Windows));
    assert_eq!(home.home.here().borrow().invite, None);

    let device = device(keys.clone(), known);
    let (ours, theirs) = meet(&home.home, &device.device).await;
    assert_eq!((ours.who(), theirs.who()), (keys.public(), home.keys.public()));
    assert_eq!((ours.route(), theirs.route()), (Route::Local, Route::Local));
    assert_eq!(*device.device.standing().borrow(), Standing::Connected { route: Route::Local });
    assert!(home.home.here().borrow().devices[0].is_on);
}

#[tokio::test]
async fn a_code_works_once() {
    let home = home(on_loopback(), None).await;
    let ticket = home.home.invite().await.unwrap().link.parse().unwrap();
    soon(join(&Keys::new(), &pc(), &ticket, None)).await.unwrap();
    assert_eq!(soon(join(&Keys::new(), &pc(), &ticket, None)).await, Err(Error::CodeOver));
    assert_eq!(home.saved.lock().unwrap().devices.len(), 1);
}

#[tokio::test]
async fn only_one_of_two_gets_in_with_the_same_code() {
    let home = home(on_loopback(), None).await;
    let ticket = home.home.invite().await.unwrap().link.parse().unwrap();
    let (one, two) = (Keys::new(), Keys::new());
    let me = pc();
    let (one, two) = soon(async { tokio::join!(join(&one, &me, &ticket, None), join(&two, &me, &ticket, None)) }).await;
    assert_eq!([&one, &two].iter().filter(|joined| joined.is_ok()).count(), 1, "{one:?} {two:?}");
    assert_eq!(home.saved.lock().unwrap().devices.len(), 1);
}

#[tokio::test]
async fn a_wrong_code_gets_five_tries() {
    let home = home(on_loopback(), None).await;
    let invite = home.home.invite().await.unwrap();
    for _ in 0..5 {
        let ticket = with_code(&invite.link, &wrong(&invite.code));
        assert_eq!(soon(join(&Keys::new(), &pc(), &ticket, None)).await, Err(Error::WrongCode));
    }
    assert_eq!(home.home.here().borrow().invite, None);
    // Not even the right one works now.
    let right = invite.link.parse().unwrap();
    assert_eq!(soon(join(&Keys::new(), &pc(), &right, None)).await, Err(Error::CodeOver));
    assert_eq!(home.saved.lock().unwrap().devices, []);
}

#[tokio::test]
async fn a_typo_doesnt_spoil_the_code() {
    let home = home(on_loopback(), None).await;
    let invite = home.home.invite().await.unwrap();
    let ticket = with_code(&invite.link, &wrong(&invite.code));
    assert_eq!(soon(join(&Keys::new(), &pc(), &ticket, None)).await, Err(Error::WrongCode));
    soon(join(&Keys::new(), &pc(), &invite.link.parse().unwrap(), None)).await.unwrap();
}

#[tokio::test]
async fn a_code_is_over_after_five_minutes() {
    let home = home(on_loopback(), None).await;
    let invite = home.home.invite().await.unwrap();
    let minutes = (invite.until.as_second() - jiff::Timestamp::now().as_second()) as f64 / 60.0;
    assert!((4.9..=5.0).contains(&minutes));
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(299)).await;
    tokio::time::resume();
    assert!(home.home.here().borrow().invite.is_some());
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(2)).await;
    tokio::time::resume();
    until(&mut home.home.here(), SOON, |here| here.invite.is_none()).await;
    let ticket = invite.link.parse().unwrap();
    assert_eq!(soon(join(&Keys::new(), &pc(), &ticket, None)).await, Err(Error::CodeOver));
}

#[tokio::test]
async fn a_new_code_and_cancelling_end_the_one_before() {
    let home = home(on_loopback(), None).await;
    let first = home.home.invite().await.unwrap().link.parse().unwrap();
    let second = home.home.invite().await.unwrap().link.parse().unwrap();
    assert_eq!(soon(join(&Keys::new(), &pc(), &first, None)).await, Err(Error::WrongCode));
    home.home.cancel_invite();
    assert_eq!(soon(join(&Keys::new(), &pc(), &second, None)).await, Err(Error::CodeOver));
}

#[tokio::test]
async fn nobody_gets_in_when_the_list_cant_be_saved() {
    let save = Box::new(|record: &HomeRecord| if record.devices.is_empty() { Ok(()) } else { Err("the disk is full".into()) });
    let (keys, record) = (Keys::new(), HomeRecord::default());
    let setup = HomeSetup { keys, name: "Full".into(), record, relay: None, listen: on_loopback(), save };
    let home = Home::start(setup).await;
    let ticket = home.invite().await.unwrap().link.parse().unwrap();
    assert!(soon(join(&Keys::new(), &pc(), &ticket, None)).await.is_err());
    assert_eq!(home.here().borrow().devices, []);
}

#[tokio::test]
async fn a_typed_code_needs_a_relay_and_says_so() {
    let home = home(on_loopback(), None).await;
    let code = home.home.invite().await.unwrap().code;
    assert_eq!(join(&Keys::new(), &pc(), &code.parse().unwrap(), Relay::standard().as_ref()).await, Err(Error::NoRelay));
    assert!(home.home.here().borrow().problem.as_ref().unwrap().contains("no relay"));
    // With no way in at all, there's no code to show.
    let hidden = help::home(Listen::Off, None).await;
    assert_eq!(hidden.home.invite().await, Err(Error::NoRelay));
}

// MARK: Strangers

/// What the home says to someone who says `said` first, until it hangs up.
async fn answer(home: &TestHome, said: &[u8]) -> Vec<u8> {
    let port = home.saved.lock().unwrap().port.unwrap();
    let mut stranger = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stranger.write_all(said).await.unwrap();
    let mut heard = vec![];
    let _ = within(Duration::from_secs(12), stranger.read_to_end(&mut heard)).await;
    heard
}

#[tokio::test]
async fn a_stranger_hears_nothing() {
    let home = home(on_loopback(), None).await;
    let _device = home.with_device().await;
    let framed = |message: &[u8]| [&(message.len() as u16).to_be_bytes(), message].concat();
    let greeting = [&[1][..], &[7; 48]].concat();
    let joining = [&[2, b'A'][..], &[7; 32]].concat();
    let long = [vec![1], vec![7; 65534]].concat();
    let all = ["GET / HTTP/1.1\r\n\r\n".into(), framed(&[]), framed(&[9]), framed(&greeting), framed(&joining), framed(&long)];
    let answers = all.iter().map(|said| answer(&home, said));
    for heard in futures_util::future::join_all(answers).await {
        assert!(heard.is_empty(), "the home said something to a stranger");
    }
}

#[tokio::test]
async fn a_device_that_was_never_let_in_stays_offline() {
    let home = home(on_loopback(), None).await;
    let friend = home.with_device().await;
    let known = friend.saved.lock().unwrap().clone();
    let stranger = device(Keys::new(), known);
    until(&mut stranger.device.standing(), SOON, |standing| matches!(standing, Standing::Offline { .. })).await;
    // The one it knows does get in.
    meet(&home.home, &friend.device).await;
}

#[tokio::test]
async fn someone_else_at_the_homes_address_isnt_the_home() {
    let real = home(on_loopback(), None).await;
    let other = home(on_loopback(), None).await;
    let device = real.with_device().await;
    let mut known = device.saved.lock().unwrap().clone();
    let port = other.saved.lock().unwrap().port.unwrap();
    known.card.addresses = vec![([127, 0, 0, 1], port).into()];
    let lost = help::device(device.keys.clone(), known);
    until(&mut lost.device.standing(), SOON, |standing| matches!(standing, Standing::Offline { .. })).await;
}

// MARK: Removing

#[tokio::test]
async fn a_removed_device_is_cut_off_at_once_and_told() {
    let home = home(on_loopback(), None).await;
    let device = home.with_device().await;
    let (ours, theirs) = meet(&home.home, &device.device).await;
    theirs.send(Frame::Json(json!("sent before, not yet received"))).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    home.home.remove(&device.keys.public()).unwrap();
    assert_eq!(soon(ours.receive()).await, None);
    assert_eq!(ours.send(Frame::Json(json!(1))).await, Err(Error::Ended));
    assert_eq!(soon(theirs.receive()).await, None);
    let standing = until(&mut device.device.standing(), SOON, |standing| matches!(standing, Standing::Refused { .. })).await;
    assert_eq!(standing, Standing::Refused { why: Error::Removed.to_string() });
    assert!(home.saved.lock().unwrap().devices.is_empty() && home.home.here().borrow().devices.is_empty());

    // Starting again doesn't help, also after the home did.
    let TestHome { home: running, keys, saved } = home;
    let record = saved.lock().unwrap().clone();
    drop((running, ours));
    let home = home_again(keys, record, on_loopback(), None).await;
    let again = help::device(device.keys.clone(), device.saved.lock().unwrap().clone());
    until(&mut again.device.standing(), SOON, |standing| matches!(standing, Standing::Refused { .. })).await;

    // Joining again does.
    let ticket = home.home.invite().await.unwrap().link.parse().unwrap();
    let known = soon(join(&device.keys, &pc(), &ticket, None)).await.unwrap();
    let back = help::device(device.keys.clone(), known);
    meet(&home.home, &back.device).await;
}

/// Also what came by a link that has ended since, but waits to be received.
#[tokio::test]
async fn nothing_of_a_removed_device_is_heard_later() {
    let home = home(on_loopback(), None).await;
    let device = home.with_device().await;
    let (before, theirs) = meet(&home.home, &device.device).await;
    theirs.send(Frame::Json(json!("one"))).await.unwrap();
    theirs.send(Frame::Json(json!("two"))).await.unwrap();
    let again = help::device(device.keys.clone(), device.saved.lock().unwrap().clone());
    let _links = meet(&home.home, &again.device).await;
    assert_eq!(soon(before.receive()).await, Some(Frame::Json(json!("one"))));
    home.home.remove(&device.keys.public()).unwrap();
    assert_eq!(soon(before.receive()).await, None);
}

#[tokio::test]
async fn a_home_that_stops_hangs_up_and_is_gone() {
    let home = home(on_loopback(), None).await;
    let device = home.with_device().await;
    let (ours, theirs) = meet(&home.home, &device.device).await;
    let ticket = home.home.invite().await.unwrap().link.parse().unwrap();
    ours.send(Frame::Json(json!("last words"))).await.unwrap();
    home.home.stop();
    assert_eq!(soon(theirs.receive()).await, Some(Frame::Json(json!("last words"))));
    assert_eq!(soon(theirs.receive()).await, None);
    assert!(soon(home.home.next()).await.is_none());
    assert_eq!(home.home.invite().await, Err(Error::Ended));
    assert_eq!(home.home.here().borrow().invite, None);
    assert_eq!(soon(join(&Keys::new(), &pc(), &ticket, None)).await, Err(Error::Unreachable));
    until(&mut device.device.standing(), SOON, |standing| matches!(standing, Standing::Offline { .. })).await;
    // It's still let in, for when the home starts again.
    assert_eq!(home.saved.lock().unwrap().devices.len(), 1);
}

// MARK: Frames

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_large_frame_arrives_whole_and_a_larger_one_isnt_sent() {
    let home = home(on_loopback(), None).await;
    let device = home.with_device().await;
    let (ours, theirs) = meet(&home.home, &device.device).await;
    let data: Vec<u8> = (0..5 * 1024 * 1024_u32).map(|n| (n % 251) as u8).collect();
    let picture = Frame::Bytes { id: u64::MAX, what: "picture".into(), data };
    for (from, to) in [(&theirs, &ours), (&ours, &theirs)] {
        from.send(picture.clone()).await.unwrap();
        assert!(within(Duration::from_secs(30), to.receive()).await == Some(picture.clone()));
    }
    let huge = Frame::Bytes { id: 1, what: String::new(), data: vec![0; MOST_IN_A_FRAME] };
    assert_eq!(theirs.send(huge).await, Err(Error::TooBig));
    check(&ours, &theirs).await;
}

/// Past the point where both sides change their keys, and with both sending at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn many_frames_arrive_in_order() {
    let home = home(on_loopback(), None).await;
    let device = home.with_device().await;
    let (ours, theirs) = meet(&home.home, &device.device).await;
    let count = 40_000;
    let send = async |link: &Link| {
        for number in 0..count {
            link.send(Frame::Json(json!(number))).await.unwrap();
        }
    };
    let receive = async |link: &Link| {
        for number in 0..count {
            assert_eq!(link.receive().await, Some(Frame::Json(json!(number))));
        }
    };
    let all = async { tokio::join!(send(&ours), send(&theirs), receive(&ours), receive(&theirs)) };
    within(Duration::from_secs(60), all).await;
}

#[tokio::test]
async fn what_was_sent_before_hanging_up_arrives() {
    let home = home(on_loopback(), None).await;
    let device = home.with_device().await;
    let (ours, theirs) = meet(&home.home, &device.device).await;
    for number in 0..50 {
        theirs.send(Frame::Json(json!(number))).await.unwrap();
    }
    drop(theirs);
    for number in 0..50 {
        assert_eq!(soon(ours.receive()).await, Some(Frame::Json(json!(number))));
    }
    assert_eq!(soon(ours.receive()).await, None);
}

/// An app that doesn't receive holds up its own link, and no memory fills up.
#[tokio::test]
async fn a_side_that_doesnt_receive_holds_up_the_other() {
    let home = home(on_loopback(), None).await;
    let device = home.with_device().await;
    let (ours, theirs) = meet(&home.home, &device.device).await;
    let mut sent = 0;
    while tokio::time::timeout(Duration::from_secs(1), theirs.send(Frame::Json(json!(sent)))).await.is_ok() {
        sent += 1;
        assert!(sent < 1000, "sending never waits");
    }
    for number in 0..sent {
        assert_eq!(soon(ours.receive()).await, Some(Frame::Json(json!(number))));
    }
    check(&ours, &theirs).await;
}

/// Large ones count for more than small ones.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_so_many_bytes_wait_on_either_side() {
    let home = home(on_loopback(), None).await;
    let device = home.with_device().await;
    let (ours, theirs) = meet(&home.home, &device.device).await;
    let picture = |id: u64| Frame::Bytes { id, what: "picture".into(), data: vec![id as u8; 5_000_000] };
    // The fourth has to wait until the first is on its way, which takes seconds on a slow machine.
    let mut sent = 4;
    for id in 0..sent {
        within(Duration::from_secs(60), theirs.send(picture(id))).await.unwrap();
    }
    while tokio::time::timeout(Duration::from_secs(6), theirs.send(picture(sent))).await.is_ok() {
        sent += 1;
        assert!(sent < 10, "{sent} pictures of 5 MB wait");
    }
    for id in 0..sent {
        assert!(within(Duration::from_secs(60), ours.receive()).await == Some(picture(id)));
    }
    check(&ours, &theirs).await;
}

// MARK: Coming back

#[tokio::test]
async fn comes_back_when_the_home_restarts_even_without_a_relay() {
    let TestHome { home, keys, saved } = home(on_loopback(), None).await;
    let first = TestHome { home, keys, saved };
    let device = first.with_device().await;
    let (_, theirs) = meet(&first.home, &device.device).await;
    let record = first.saved.lock().unwrap().clone();
    drop(first.home);
    assert_eq!(soon(theirs.receive()).await, None);
    until(&mut device.device.standing(), SOON, |standing| matches!(standing, Standing::Offline { .. })).await;

    let home = home_again(first.keys, record, on_loopback(), None).await;
    device.device.wake();
    meet(&home.home, &device.device).await;
}

#[tokio::test]
async fn a_new_name_reaches_the_device_and_is_saved() {
    let home = home(on_loopback(), None).await;
    let device = home.with_device().await;
    let _links = meet(&home.home, &device.device).await;
    home.home.rename("  Studio\n");
    soon(async {
        while device.saved.lock().unwrap().card.name != "Studio" {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn notices_a_silent_network_and_comes_back() {
    let real = free_address().await;
    let wire = Wire::to(real).await;
    let home = home(behind(wire.address, real), None).await;
    let device = home.with_device().await;
    let (ours, _theirs) = meet(&home.home, &device.device).await;

    wire.turn(Mood::Silent);
    let silent = Instant::now();
    let is_off = |standing: &Standing| !matches!(standing, Standing::Connected { .. });
    until(&mut device.device.standing(), Duration::from_secs(21), is_off).await;
    assert!(silent.elapsed() > Duration::from_secs(10), "that was too soon to be sure");
    // The home notices too.
    assert_eq!(within(Duration::from_secs(5), ours.receive()).await, None);
    until(&mut home.home.here(), SOON, |here| !here.devices[0].is_on).await;

    wire.turn(Mood::Works);
    device.device.wake();
    meet(&home.home, &device.device).await;
}

#[tokio::test]
async fn waking_up_finds_out_at_once_that_the_link_is_dead() {
    let real = free_address().await;
    let wire = Wire::to(real).await;
    let home = home(behind(wire.address, real), None).await;
    let device = home.with_device().await;
    let _links = meet(&home.home, &device.device).await;
    // One that works survives it.
    device.device.wake();
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(*device.device.standing().borrow(), Standing::Connected { route: Route::Local });

    wire.turn(Mood::Silent);
    device.device.wake();
    let is_off = |standing: &Standing| !matches!(standing, Standing::Connected { .. });
    until(&mut device.device.standing(), Duration::from_secs(7), is_off).await;
}

// MARK: Secrets

#[tokio::test]
async fn debug_output_shows_no_secrets() {
    let home = home(on_loopback(), None).await;
    let invite = home.home.invite().await.unwrap();
    let ticket: Ticket = invite.link.parse().unwrap();
    let secret = home.keys.to_secret();
    let shown = format!("{:?} {invite:?} {ticket:?} {:?}", home.keys, ticket.code);
    for part in [&secret[..64], &secret[64..], &invite.code, &invite.code.replace('-', "")] {
        assert!(!shown.contains(part), "{shown}");
    }
    assert_eq!(Keys::from_secret(&secret).unwrap().public(), home.keys.public());
    assert_eq!(Keys::from_secret(&secret).unwrap().home_id(), home.keys.home_id());
    assert!(Keys::from_secret("too short").is_none() && Keys::from_secret(&"é".repeat(64)).is_none());
}
