//! Talking with the bots of a home from a device that joined it: what goes between the two, and when it ends.

mod help;

use guccibot_homes::link::Listen;
use help::*;
use serde_json::{Value, json};

async fn behind_a_wire() -> (TestHost, Wire) {
    let address = free_address().await;
    let wire = Wire::to(address).await;
    (TestHost::start(Listen::At { address, told: vec![wire.address] }, None).await, wire)
}

/// A device that can hear and speak, once its talk with the bots began.
async fn talking(host: &TestHost) -> (TestHomes, Spoken, Spoken) {
    let sound = Spoken::default();
    let device = TestHomes::with_sound("Test PC", sound.clone());
    device.join(host).await;
    within(SOON, async { while device.act(json!({"do": "talk"})).await.is_err() {} }).await;
    let seat = host.bots.talk();
    seat.until(&json!(["begins", {"did": "talk"}])).await;
    sound.until(&json!(["begins", {"do": "talk"}])).await;
    (device, sound, seat)
}

#[tokio::test]
async fn words_go_both_ways_in_their_order() {
    let host = TestHost::start(on_loopback(), None).await;
    let (device, sound, seat) = talking(&host).await;
    for n in 0..500 {
        sound.say(json!({"heard": n}));
        seat.say(json!({"say": n}));
    }
    eventually(|| seat.heard().len() == 502 && sound.heard().len() == 502).await;
    assert_eq!(seat.heard()[2..], (0..500).map(|n| json!({"heard": n})).collect::<Vec<_>>());
    assert_eq!(sound.heard()[2..], (0..500).map(|n| json!({"say": n})).collect::<Vec<_>>());

    // The bots hear of these from the sound, and never as an act.
    let acts = ["cancelDictation", "cancelRecording", "finishDictation", "hangUp", "sendRecording"];
    for act in acts.into_iter().chain(["startCall", "startDictation", "talk", "toggleMute"]) {
        device.done("act", json!({"act": {"do": act}})).await;
        assert_eq!(sound.heard().last(), Some(&json!({"do": act})));
        eventually(|| seat.heard().last() == Some(&json!({"did": act}))).await;
    }
    assert_eq!(host.bots.done(), [] as [Value; 0]);
    device.done("act", json!({"act": {"do": "previewVoice", "id": "Harper"}})).await;
    assert_eq!(host.bots.count("previewVoice"), 1);
}

#[tokio::test]
async fn says_why_nobody_can_talk() {
    let host = TestHost::start(on_loopback(), None).await;
    let talk = json!({"do": "talk"});
    let deaf = TestHomes::start("Deaf");
    assert_eq!(deaf.act(talk.clone()).await, Err("This device hasn’t joined a home yet.".into()));
    deaf.join(&host).await;
    assert_eq!(deaf.act(talk.clone()).await, Err("Talking doesn’t work on this device.".into()));

    host.bots.mute();
    let sound = Spoken::default();
    let device = TestHomes::with_sound("Test PC", sound.clone());
    device.join(&host).await;
    // It has an answer to this, so the home has heard that the device wants to talk.
    device.done("bot_notes", json!({"bot": "max"})).await;
    assert_eq!(device.act(talk).await, Err("Your bots can’t hear this device yet. Try again in a moment.".into()));
    assert_eq!(sound.heard(), ["begins"]);
}

#[tokio::test]
async fn a_lost_link_ends_it_on_both_sides() {
    let (host, wire) = behind_a_wire().await;
    let (device, sound, seat) = talking(&host).await;
    let call = json!({"phase": {"is": "listening"}, "isHandsFree": true, "isMuted": false, "isHearingSpeech": true});
    for (name, value) in call.as_object().unwrap() {
        host.bots.show(name, value.clone());
    }
    device.until_view(|view| view["isHearingSpeech"] == true && view["phase"]["is"] == "listening").await;
    wire.turn(Mood::Broken);
    sound.until(&json!(["begins", {"do": "talk"}, "ends"])).await;
    seat.until(&json!(["begins", {"did": "talk"}, "ends"])).await;
    let at_rest = device.until_view(|view| view["isHandsFree"] == false).await;
    assert_eq!((&at_rest["phase"]["is"], &at_rest["isHearingSpeech"]), (&json!("ready"), &json!(false)));
    let why = device.act(json!({"do": "startCall"})).await.unwrap_err();
    assert_eq!(why, "Can’t reach Mac mini now, so nothing was changed. Try again when it’s back.");
    // Nobody hears what they still say.
    sound.say(json!("anyone?"));
    seat.say(json!("anyone?"));

    wire.turn(Mood::Works);
    device.homes.wake();
    device.until_connected().await;
    within(SOON, async { while device.act(json!({"do": "talk"})).await.is_err() {} }).await;
    sound.until(&json!(["begins", {"do": "talk"}, "ends", "begins", {"do": "talk"}])).await;
    seat.until(&json!(["begins", {"did": "talk"}, "ends", "begins", {"did": "talk"}])).await;
}

/// A laptop that lost its Wi-Fi: nobody is told, so both sides have to notice by themselves.
#[tokio::test]
async fn a_silent_link_ends_it_on_both_sides() {
    let (host, wire) = behind_a_wire().await;
    let (_device, sound, seat) = talking(&host).await;
    wire.turn(Mood::Silent);
    sound.say(json!("anyone?"));
    let ends = async |side: &Spoken| {
        within(SOON * 3, async {
            while side.heard().last() != Some(&json!("ends")) {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await;
    };
    tokio::join!(ends(&sound), ends(&seat));
    assert_eq!(seat.heard(), [json!("begins"), json!({"did": "talk"}), json!("ends")]);
}

#[tokio::test]
async fn going_to_another_home_ends_it() {
    let (host, other) = (TestHost::start(on_loopback(), None).await, TestHost::start(on_loopback(), None).await);
    let (device, sound, seat) = talking(&host).await;
    device.join(&other).await;
    seat.until(&json!(["begins", {"did": "talk"}, "ends"])).await;
    within(SOON, async { while device.act(json!({"do": "talk"})).await.is_err() {} }).await;
    sound.until(&json!(["begins", {"do": "talk"}, "ends", "begins", {"do": "talk"}])).await;
    other.bots.talk().until(&json!(["begins", {"did": "talk"}])).await;
    assert_eq!(seat.heard().len(), 3);
    drop(device);
    eventually(|| sound.heard().last() == Some(&json!("ends"))).await;
    eventually(|| other.bots.talk().heard().last() == Some(&json!("ends"))).await;
}
