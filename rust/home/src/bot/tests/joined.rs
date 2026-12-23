//! Talks with the real bots from a computer that joined their home, over a real link. Only what makes or hears a sound is
//! made up.

#[path = "../../../../link/tests/help/mod.rs"]
pub(super) mod network;

use std::sync::atomic::AtomicUsize;

use futures_util::{
    FutureExt,
    future::{BoxFuture, ready},
};
use guccibot_homes::{
    Engine, File, Hears, Homes, HomesFile, HomesSecrets, HomesSetup, Host, HostFile, HostSecrets, HostSetup, Outcome, Picture,
    Say, Sound, Tell, Told, link::Listen,
};

use self::network::{Mood, Wire, free_address};
use super::{
    pretend::{COUGH, NEAR},
    *,
};
use crate::JoinedSound;

// MARK: The bots, as a home has them

/// What the link carried for the sound, in the order it was heard at each end, with when that was.
type Carried = Arc<Mutex<Vec<(Way, Value, Instant)>>>;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    ToHome,
    ToDevice,
}

#[derive(Clone)]
struct Bots {
    home: Home,
    /// What the home has for a sound of its own. It must never make one for a joined device.
    unused: Pretend,
    carried: Carried,
}

struct Sitting {
    seat: Seat,
    carried: Carried,
}

impl Engine for Bots {
    fn sit(&self, device: &str, tell: Tell) -> Box<dyn guccibot_homes::Seat> {
        let hear = move |change| {
            if matches!(change, Change::View(_)) {
                tell(guccibot_homes::Change::View);
            }
        };
        let senses = Senses { load_voice: None, ..self.unused.senses() };
        Box::new(Sitting { seat: self.home.sit(DeviceId::Linked(device.into()), senses, hear), carried: self.carried.clone() })
    }

    fn keep_only(&self, _: &[String]) {}
}

impl guccibot_homes::Seat for Sitting {
    fn view(&self) -> Value {
        json!(self.seat.view())
    }

    fn act(&self, act: Value) -> BoxFuture<'static, Outcome<()>> {
        guccibot_homes::Seat::act(&self.seat, act)
    }

    fn ask(&self, _: &str, _: Value) -> BoxFuture<'static, Outcome> {
        ready(Ok(Value::Null)).boxed()
    }

    fn bytes(&self, _: &str, _: &str) -> Option<Picture> {
        None
    }

    fn take(&self, _: &str, _: Value, _: File) -> BoxFuture<'static, Outcome> {
        ready(Ok(Value::Null)).boxed()
    }

    fn speech(&self, say: Say) -> Option<Hears> {
        let (to_device, to_home) = (self.carried.clone(), self.carried.clone());
        let hears = self.seat.speech(Arc::new(move |word: Value| {
            to_device.lock().unwrap().push((Way::ToDevice, word.clone(), Instant::now()));
            say(word);
        }));
        Some(Box::new(move |word: Value| {
            to_home.lock().unwrap().push((Way::ToHome, word.clone(), Instant::now()));
            hears(word)
        }))
    }
}

/// The computer with the bots, which other ones can join by way of a wire.
struct Shared {
    world: World,
    bots: Bots,
    host: Host,
    wire: Wire,
}

impl Deref for Shared {
    type Target = World;

    fn deref(&self) -> &World {
        &self.world
    }
}

impl Shared {
    async fn start(script: impl Fn(&str, &str) -> Reply + Send + 'static) -> Self {
        Self::with(World::start(script).await).await
    }

    async fn with(world: World) -> Self {
        network::log();
        let unused = Pretend::default();
        unused.desk().denies_microphone = true;
        let bots = Bots { home: world.bot().0.home.clone(), unused, carried: Carried::default() };
        loop {
            let address = free_address().await;
            let wire = Wire::to(address).await;
            let host = Host::start(HostSetup {
                engine: Arc::new(bots.clone()),
                name: "Mac".into(),
                relay: None,
                listen: Listen::At { address, told: vec![wire.address] },
                file: HostFile { is_shared: true, ..Default::default() },
                secrets: HostSecrets::default(),
                save_file: Box::new(|_| Ok(())),
                save_secrets: Box::new(|_| Ok(())),
            })
            .await;
            // Another test can have taken the port by now, and then nobody can join.
            if host.invite().await.is_ok() {
                host.cancel_invite().await;
                return Self { world, bots, host, wire };
            }
        }
    }

    /// A PC that joined, once its user can talk with the bots.
    async fn pc(&self) -> Pc {
        let pc = Pc::start(&self.world, Pretend::default());
        pc.join(self).await;
        self.can_talk(&pc, true).await;
        pc
    }

    /// Waits until the seats know what the computers there loaded.
    async fn can_talk(&self, pc: &Pc, has_ears: bool) {
        let start = Instant::now();
        let is_known = move |here: &super::super::seats::Here| {
            let own = here.own();
            here.phase().is_open() && own.mouth.is_ok() && own.ears.is_ok() == has_ears && own.has_microphone == has_ears
        };
        while !self.far_seat(is_known).await.into_iter().all(|is_known| is_known)
            || pc.homes.command("act", json!({"act": {"do": "sendRecording"}})).await.is_err()
        {
            assert!(start.elapsed() < Duration::from_secs(15), "{:?}", self.carried(Way::ToHome));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        pc.see("ready", |view| view["phase"]["is"] == "ready" && view["hasMicrophone"] == has_ears).await;
    }

    /// Waits until the bot is done with what it was just heard to say. Their page can still be at the turn before that, so
    /// the home has to be done too.
    async fn listens(&self, pc: &Pc) -> Value {
        let start = Instant::now();
        loop {
            let here = self.far_seat(|here| json!(here.draw())).await;
            let there = pc.view();
            let is_same = |view: &Value| view["current"] == there["current"] && lines(view) == lines(&there);
            if is_listening(&there) && here.iter().any(|view| is_listening(view) && is_same(view)) {
                return there;
            }
            assert!(start.elapsed() < Duration::from_secs(15), "{} {:?}", there["phase"], lines(&there));
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    fn carried(&self, way: Way) -> Vec<Value> {
        self.bots.carried.lock().unwrap().iter().filter(|(it, ..)| *it == way).map(|(_, word, _)| word.clone()).collect()
    }

    /// Nothing but words went over the link, and this computer neither made nor heard a sound for the other one.
    fn check_only_words(&self) {
        fn check(value: &Value, word: &Value) {
            match value {
                Value::Object(fields) => fields.values().for_each(|value| check(value, word)),
                // A take and its words, or why something is missing.
                Value::Array(all) => {
                    assert!(all.len() <= 2, "{word}");
                    all.iter().for_each(|value| check(value, word));
                }
                Value::Number(number) => assert!(number.is_u64() || number.as_f64().unwrap() <= 4.0, "{word}"),
                Value::String(text) => assert!(text.len() < 1_000, "{word}"),
                Value::Bool(_) | Value::Null => {}
            }
        }
        let carried = self.bots.carried.lock().unwrap();
        assert!(!carried.is_empty());
        carried.iter().for_each(|(_, word, _)| check(word, word));
        let unused = self.bots.unused.desk();
        assert!(unused.made.is_empty() && unused.played.is_empty() && unused.heard.is_empty());
        drop(unused);
        assert_eq!(self.bots.unused.microphone(), None);
    }
}

// MARK: A computer that joined

struct Pc {
    homes: Homes,
    sound: Arc<JoinedSound>,
    pretend: Pretend,
    told: Arc<Mutex<Vec<Told>>>,
    /// What the sound tells the app here.
    changes: Arc<Mutex<Vec<Change>>>,
}

/// The app has it too, to keep the microphone ready.
struct Lent(Arc<JoinedSound>);

impl Sound for Lent {
    fn begin(&self, say: Say) -> Box<dyn guccibot_homes::Talk> {
        self.0.begin(say)
    }
}

fn sound(world: &World, pretend: &Pretend) -> (Arc<JoinedSound>, Arc<Mutex<Vec<Change>>>) {
    let changes = Arc::<Mutex<Vec<Change>>>::default();
    let tells = changes.clone();
    let tell = move |change| tells.lock().unwrap().push(change);
    (Arc::new(JoinedSound::start(&world.setup(), pretend.senses(), tell)), changes)
}

fn is_listening(view: &Value) -> bool {
    view["phase"]["is"] == "listening" && view["isHearingSpeech"] == false
}

fn lines(view: &Value) -> Vec<&str> {
    view["lines"].as_array().unwrap().iter().map(|line| line["text"].as_str().unwrap()).collect()
}

fn last_line(view: &Value) -> &str {
    lines(view).last().copied().unwrap_or_default()
}

fn names(view: &Value) -> Vec<&str> {
    view["bots"].as_array().unwrap().iter().map(|bot| bot["name"].as_str().unwrap()).collect()
}

impl Pc {
    fn start(world: &World, pretend: Pretend) -> Self {
        let (sound, changes) = sound(world, &pretend);
        let told = Arc::<Mutex<Vec<Told>>>::default();
        let tells = told.clone();
        let homes = Homes::start(HomesSetup {
            name: "PC".into(),
            app: "test".into(),
            relay: None,
            host: None,
            sound: Some(Arc::new(Lent(sound.clone()))),
            file: HomesFile::default(),
            secrets: HomesSecrets::default(),
            save_file: Box::new(|_| Ok(())),
            save_secrets: Box::new(|_| Ok(())),
            tell: Box::new(move |told| tells.lock().unwrap().push(told)),
        });
        Self { homes, sound, pretend, told, changes }
    }

    async fn join(&self, shared: &Shared) {
        let link = shared.host.invite().await.unwrap().link;
        self.homes.command("join_home", json!({"code": link})).await.unwrap();
        self.until("joining", || self.homes.state()["joining"]["is"] == "joined").await;
        let id = self.homes.state()["joining"]["id"].clone();
        self.homes.command("use_home", json!({"id": id})).await.unwrap();
    }

    /// The last view that the page here was told.
    fn view(&self) -> Value {
        let told = self.told.lock().unwrap();
        let view = told.iter().rev().find_map(|told| if let Told::View(view) = told { Some(view) } else { None });
        view.map_or_else(|| json!({"lines": []}), |view| Value::clone(view))
    }

    async fn until(&self, what: &str, is_true: impl Fn() -> bool) {
        let start = Instant::now();
        while !is_true() {
            let view = self.view();
            let why =
                || format!("{what}: {} {:?} {}, heard {:?}", view["phase"], lines(&view), view["problem"], self.pretend.heard());
            assert!(start.elapsed() < Duration::from_secs(15), "{}", why());
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    async fn see(&self, what: &str, is_true: impl Fn(&Value) -> bool) -> Value {
        self.until(what, || is_true(&self.view())).await;
        self.view()
    }

    async fn does(&self, act: Value) {
        self.homes.command("act", json!({"act": act})).await.unwrap();
    }

    async fn act(&self, act: &str) {
        self.does(json!({"do": act})).await;
    }

    /// Nothing goes on, and both ends are there.
    async fn ready(&self) -> Value {
        let is_ready = |view: &Value| view["phase"]["is"] == "ready" && view["hasMicrophone"] == true;
        let view = self.see("ready", is_ready).await;
        self.until("the microphone to close", || self.pretend.microphone().is_none()).await;
        view
    }

    async fn press(&self) {
        self.act("talk").await;
        self.until("the microphone", || self.pretend.microphone() == Some(false)).await;
    }

    /// Lets go of the key, or ends the dictation. The room goes on for a moment.
    async fn end(&self, act: &str) {
        self.act(act).await;
        self.until("the microphone to close", || {
            self.pretend.hush();
            self.pretend.microphone().is_none()
        })
        .await;
    }

    async fn ask(&self, words: &str) {
        self.press().await;
        self.pretend.say(words);
        self.end("sendRecording").await;
    }

    async fn call(&self) {
        self.act("startCall").await;
        self.see("the call", |view| is_listening(view) && view["isHandsFree"] == true).await;
        self.until("the microphone", || self.pretend.microphone() == Some(true)).await;
    }

    async fn tell(&self, words: &str) {
        self.pretend.say(words);
        self.pretend.quiet(5).await;
    }

    async fn hears(&self, words: &str) {
        self.until(&format!("hearing “{words}”"), || self.pretend.has_heard(words)).await;
    }

    fn times_heard(&self, words: &str) -> usize {
        self.pretend.heard().iter().filter(|it| *it == words).count()
    }

    fn is_quiet(&self) -> bool {
        !crate::voice::Line::is_playing(&self.pretend)
    }
}

impl World {
    /// The home's own seat for a device that joined. It's the only one.
    async fn far_seat<T: Send + 'static>(&self, look: impl Fn(&super::super::seats::Here) -> T + Send + 'static) -> Vec<T> {
        let (tell, told) = tokio::sync::oneshot::channel();
        self.bot().run(move |here| {
            let seats = here.bots.seats();
            let far = seats.iter().filter(|here| matches!(here.seat.id, DeviceId::Linked(_)));
            _ = tell.send(far.map(look).collect());
        });
        told.await.unwrap()
    }
}

// MARK: Hold to talk

#[tokio::test]
async fn holding_the_key_there_asks_the_bot_here() {
    let shared = Shared::start(|_, _| done("It's four. Time for tea.")).await;
    let pc = shared.pc().await;
    pc.press().await;
    let view = pc.see("listening", is_listening).await;
    assert_eq!((&view["status"], &view["isRecording"]), (&json!("Listening…"), &json!(true)));
    // A key that repeats changes nothing.
    pc.act("talk").await;
    pc.pretend.say("What time is it?");
    pc.until("the levels", || pc.changes.lock().unwrap().len() > 5).await;
    pc.end("sendRecording").await;
    pc.see("the reply", |view| lines(view) == ["What time is it?", "It's four. Time for tea."]).await;
    pc.ready().await;
    assert!(shared.last_sent().starts_with("What time is it?"));
    // Only a call is out loud.
    assert!(pc.pretend.heard().is_empty() && shared.pretend.heard().is_empty());

    // How loud it is and the sound of being heard stay on this computer.
    let changes = pc.changes.lock().unwrap().clone();
    let levels: Vec<_> =
        changes.iter().filter_map(|it| if let Change::Level(level) = it { Some(*level) } else { None }).collect();
    assert!(levels.len() > 5 && levels.last() == Some(&None));
    assert_eq!(changes.iter().filter(|it| matches!(it, Change::Heard)).count(), 1);
    assert!(changes.iter().all(|it| matches!(it, Change::Level(_) | Change::Heard)));
    assert!(shared.changes.lock().unwrap().iter().all(|it| !matches!(it, Change::Level(_) | Change::Heard)));
    shared.check_only_words();
}

#[tokio::test]
async fn taps_and_second_thoughts_work_there_too() {
    let shared = Shared::start(|_, _| done("Okay.")).await;
    let pc = shared.pc().await;
    let tap_twice = async || {
        for act in ["talk", "sendRecording", "talk", "sendRecording"] {
            pc.act(act).await;
        }
        pc.see("a locked recording", |view| view["isLocked"] == true && view["isRecording"] == true).await;
        pc.until("the microphone", || pc.pretend.microphone() == Some(false)).await;
    };
    tap_twice().await;
    pc.pretend.say("Look, no hands");
    pc.end("talk").await;
    pc.act("sendRecording").await;
    pc.see("the answer", |view| lines(view) == ["Look, no hands", "Okay."]).await;
    assert_eq!(pc.ready().await["isLocked"], false);
    // Escape calls it off, and a tap by itself is nothing.
    tap_twice().await;
    pc.pretend.say("Never mind this");
    pc.act("cancelRecording").await;
    assert_eq!(pc.ready().await["isLocked"], false);
    tokio::time::sleep(Duration::from_millis(350)).await;
    pc.act("talk").await;
    pc.act("sendRecording").await;
    pc.ready().await;
    // A recording without words is nothing either.
    tokio::time::sleep(Duration::from_millis(350)).await;
    pc.press().await;
    pc.pretend.say_as("Ahem", NEAR, COUGH);
    pc.end("sendRecording").await;
    pc.ready().await;
    // They let go by accident, and go right on.
    pc.press().await;
    pc.pretend.say("And then");
    pc.act("sendRecording").await;
    pc.act("talk").await;
    pc.pretend.say("buy some bread");
    pc.end("sendRecording").await;
    pc.see("the answer", |view| lines(view)[2..] == ["And then buy some bread", "Okay."]).await;
    pc.ready().await;
    // A call takes over from it.
    tap_twice().await;
    pc.call().await;
    let view = pc.view();
    assert_eq!((&view["isLocked"], lines(&view).len()), (&json!(false), 4));
    assert_eq!(shared.sent_to("main").len(), 2);
}

#[tokio::test]
async fn the_microphone_stands_by_as_this_computer_wants_it() {
    let shared = Shared::start(|_, _| done("Okay.")).await;
    let pc = shared.pc().await;
    let stands_by = async |is_on: bool| pc.until("standing by", || pc.pretend.desk().stands_by == is_on).await;
    assert!(!pc.pretend.desk().stands_by, "nobody asked for it");
    pc.sound.keep_ready(true);
    stands_by(true).await;
    pc.pretend.say_early("Please");
    pc.ask("remember the milk").await;
    pc.see("the answer", |view| lines(view) == ["Please remember the milk", "Okay."]).await;
    // Mute really lets go of it, and so does going to another home.
    pc.ready().await;
    pc.call().await;
    pc.act("toggleMute").await;
    stands_by(false).await;
    pc.until("the microphone to close", || pc.pretend.microphone().is_none()).await;
    pc.see("muted", |view| view["isMuted"] == true).await;
    pc.act("toggleMute").await;
    pc.see("a call again", |view| view["isMuted"] == false && is_listening(view)).await;
    pc.until("the microphone", || pc.pretend.microphone() == Some(true)).await;
    pc.tell("Still there?").await;
    pc.hears("Okay.").await;
    pc.act("hangUp").await;
    stands_by(true).await;
    pc.sound.keep_ready(false);
    stands_by(false).await;
    pc.sound.keep_ready(true);
    stands_by(true).await;
    let id = pc.homes.state()["current"].clone();
    pc.homes.command("forget_home", json!({"id": id})).await.unwrap();
    stands_by(false).await;
}

// MARK: Dictation

#[tokio::test]
async fn dictated_words_go_into_the_draft_there() {
    let mut world = World::new(|_, _| done("Okay.")).await;
    world.second = Duration::from_millis(50);
    world.open();
    world.see("the start", View::can_submit).await;
    let shared = Shared::with(world).await;
    let pc = shared.pc().await;
    pc.does(json!({"do": "type", "bot": "first", "text": "Dear Ann,"})).await;
    pc.act("startDictation").await;
    let view = pc.see("dictating", |view| view["isDictating"] == true).await;
    assert_eq!((&view["draft"]["dictation"], &view["status"]), (&json!(""), &json!("Dictating…")));
    pc.until("the microphone", || pc.pretend.microphone() == Some(false)).await;
    pc.pretend.say("thanks for the");
    pc.see("a preview", |view| view["draft"]["dictation"] == "thanks for the").await;
    // The hotkey must never send it.
    pc.act("talk").await;
    pc.act("sendRecording").await;
    pc.pretend.say("lovely flowers.");
    pc.see("a longer preview", |view| view["draft"]["dictation"] == "thanks for the lovely flowers.").await;
    pc.act("finishDictation").await;
    let view = pc.ready().await;
    let draft = &view["draft"];
    assert_eq!((&draft["text"], &draft["dictation"]), (&json!("Dear Ann, thanks for the lovely flowers."), &Value::Null));

    pc.act("startDictation").await;
    pc.until("the microphone", || pc.pretend.microphone() == Some(false)).await;
    pc.pretend.say("Never mind");
    pc.act("cancelDictation").await;
    let view = pc.ready().await;
    assert_eq!(view["draft"]["text"], "Dear Ann, thanks for the lovely flowers.");
    assert!(lines(&view).is_empty() && shared.view().draft.text.is_empty(), "the desk has a draft of its own");
    shared.check_only_words();
}

// MARK: Calls

#[tokio::test]
async fn a_call_from_there_goes_on_for_several_turns() {
    let shared =
        Shared::start(|_, message| done(if message.starts_with("How are you?") { "Fine, thanks." } else { "Bye for now." }))
            .await;
    let pc = shared.pc().await;
    pc.call().await;
    pc.pretend.say("How are you?");
    assert_eq!(pc.see("hearing them", |view| view["isHearingSpeech"] == true).await["status"], "Hearing you…");
    pc.pretend.quiet(5).await;
    pc.hears("Fine, thanks.").await;
    shared.listens(&pc).await;
    // Typed words get a spoken answer too, and a cough none at all.
    pc.does(json!({"do": "submit", "bot": "first", "text": "Got to go", "revision": 0})).await;
    pc.hears("Bye for now.").await;
    shared.listens(&pc).await;
    pc.pretend.say_as("Ahem", NEAR, COUGH);
    pc.pretend.quiet(8).await;
    pc.tell("I said bye.").await;
    pc.until("the last answer", || pc.times_heard("Bye for now.") == 2).await;
    let view = pc.see("listening again", |view| is_listening(view) && lines(view).len() == 6).await;
    let said = ["How are you?", "Fine, thanks.", "Got to go", "Bye for now.", "I said bye.", "Bye for now."];
    assert_eq!(lines(&view), said);
    pc.act("hangUp").await;
    assert_eq!(pc.ready().await["isHandsFree"], false);
    // The desk shows the same chat, and made no sound.
    assert_eq!(texts(&shared.wait("the chat", |view| view.lines.len() == 6).await), said);
    assert!(shared.pretend.heard().is_empty());
    shared.check_only_words();
}

#[tokio::test]
async fn cutting_in_silences_the_bot_before_its_home_knows() {
    let shared = Shared::start(|_, message| {
        done(if message.starts_with("Tell me a story") { "Once upon a time. There was a bot. The end." } else { "Okay." })
    })
    .await;
    let pc = shared.pc().await;
    pc.call().await;
    pc.pretend.stay_at("There was a bot.");
    pc.tell("Tell me a story.").await;
    pc.hears("There was a bot.").await;
    pc.see("the whole story", |view| last_line(view).ends_with("The end.")).await;
    // Its last progress has to be home before the link gets slow.
    tokio::time::sleep(Duration::from_millis(100)).await;
    shared.wire.delay(Duration::from_millis(400));
    pc.pretend.say("Not that one.");
    pc.until("silence", || pc.is_quiet()).await;
    // Only the first turn has begun as far as the home knows.
    let begun = shared.carried(Way::ToHome).iter().filter(|word| word["spokeUp"].is_u64()).count();
    assert_eq!(begun, 1, "it was quiet here before the home heard of it");
    let view = pc.see("the rest cut off", |view| last_line(view).ends_with('…')).await;
    assert_eq!(last_line(&view), "Once upon a time. There was a bot. …");
    pc.pretend.go_on();
    pc.pretend.quiet(5).await;
    pc.hears("Okay.").await;
    assert!(shared.last_sent().contains("The user heard your last reply up to: \"Once upon a time. There was a bot.\""));
    assert!(!pc.pretend.has_heard("The end."));

    // The key does the same without a word.
    shared.listens(&pc).await;
    pc.pretend.stay_at("Once upon a time.");
    pc.tell("Tell me a story again.").await;
    pc.until("the story again", || pc.times_heard("Once upon a time.") == 2).await;
    pc.act("talk").await;
    pc.until("silence", || pc.is_quiet()).await;
    assert!(!shared.carried(Way::ToHome).contains(&json!("cutIn")));
    shared.listens(&pc).await;
    pc.pretend.go_on();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(pc.is_quiet() && !pc.pretend.has_heard("The end."));
    shared.check_only_words();
}

#[tokio::test]
async fn a_question_read_aloud_there_is_answered_there() {
    let shared = Shared::start(|_, message| {
        done(match message {
            _ if message.starts_with("Ask me") => "(ask Which color? | Blue | Green)",
            _ if message.starts_with("Delete Waffle please") => "(delete Waffle)",
            _ => "Okay.",
        })
    })
    .await;
    let pc = shared.pc().await;
    pc.call().await;
    pc.tell("Ask me").await;
    pc.pretend.quiet(4).await;
    pc.until("both options", || pc.pretend.heard().join(" ").contains("Blue. 2, Green")).await;
    shared.listens(&pc).await;
    pc.tell("The second one.").await;
    pc.hears("Okay.").await;
    assert!(shared.last_sent().contains("Which color?”: Green"));

    shared.listens(&pc).await;
    pc.tell("Delete Waffle please").await;
    pc.pretend.quiet(4).await;
    pc.hears("Should I delete Waffle?").await;
    shared.listens(&pc).await;
    pc.tell("Yes.").await;
    pc.hears("Okay, deleting Waffle.").await;
    pc.see("one less", |view| names(view) == ["GucciBot", "Zebra", "Pumpkin"]).await;
    shared.check_only_words();
}

/// The home hears late that the question ended, and says late that it's their turn. They answer before that.
#[tokio::test]
async fn a_quick_yes_counts_there_on_a_slow_link() {
    let shared =
        Shared::start(|_, message| done(if message.starts_with("Delete Waffle") { "(delete Waffle)" } else { "Okay." })).await;
    let pc = shared.pc().await;
    pc.call().await;
    let answer = async |ask: &str, question: &str| {
        pc.pretend.stay_at(question);
        pc.tell(ask).await;
        pc.hears(question).await;
        // Its last progress has to be home before the link gets slow.
        tokio::time::sleep(Duration::from_millis(100)).await;
        shared.wire.delay(Duration::from_millis(400));
        pc.pretend.go_on();
        pc.until("silence", || pc.is_quiet()).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        pc.tell("Yes.").await;
        assert!(!is_listening(&pc.view()), "the home can't have said so yet");
    };
    let round = "Add sweep for Waffle to report on bot activity every 2 hours while GucciBot is open?";
    answer("Waffle, sweep every 2 hours.", round).await;
    pc.see("the round", |view| view["bots"][1]["rounds"][0]["minutes"] == 120).await;
    shared.wire.delay(Duration::ZERO);
    shared.listens(&pc).await;
    answer("Delete Waffle please.", "Should I delete Waffle?").await;
    pc.hears("Okay, deleting Waffle.").await;
    shared.check_only_words();
}

/// The same word is only a nod while the bot is still at it, and the home knows that.
#[tokio::test]
async fn a_nod_there_stops_nothing_on_a_slow_link() {
    let shared = Shared::start(|_, _| done("Okay.")).await;
    let pc = shared.pc().await;
    shared.answer(|_, _| running("Let me look. Then"));
    pc.call().await;
    pc.pretend.stay_at("Let me look.");
    pc.tell("Check the weather please.").await;
    pc.hears("Let me look.").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    shared.wire.delay(Duration::from_millis(400));
    pc.pretend.go_on();
    pc.until("silence", || pc.is_quiet()).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    pc.tell("Uh-huh.").await;
    // There and back, and a little more.
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    shared.answer(|_, _| done("Let me look. Then I'll say it's sunny."));
    pc.hears("Then I'll say it's sunny.").await;
    shared.listens(&pc).await;
    assert_eq!(lines(&pc.view()), ["Check the weather please.", "Let me look. Then I'll say it's sunny."]);
    assert_eq!(shared.sent_to("main").len(), 1);
}

#[tokio::test]
async fn a_call_from_there_moves_to_another_bot_with_the_nearest_voice() {
    let mut world =
        World::new(|thread, _| done(if thread == "main" { "(switch Waffle)\nHere's Waffle." } else { "Waffle here." })).await;
    let settings = world.read("support/settings.json");
    // This computer has no such voice. Alfie is the man among those it has.
    let settings = settings.replace(r#""name":"Waffle","voice":"Harper""#, r#""name":"Waffle","voice":"Hugh""#);
    write(world.folder.path().join("support/settings.json"), settings);
    world.open();
    world.see("the start", View::can_submit).await;
    let shared = Shared::with(world).await;
    let pc = shared.pc().await;
    pc.call().await;
    pc.tell("Put Waffle on please.").await;
    pc.hears("Here's Waffle.").await;
    assert_eq!(shared.listens(&pc).await["current"], "w");
    pc.tell("Hello Waffle, how's it going?").await;
    pc.hears("Waffle here.").await;
    let made = pc.pretend.desk().made.clone();
    assert_eq!(made, [("Here's Waffle.".into(), "Harper".into()), ("Waffle here.".into(), "Alfie".into())]);
    let view = shared.listens(&pc).await;
    assert_eq!((&view["problem"], &shared.view().roster.current().name), (&Value::Null, &"GucciBot".to_string()));

    // So does a preview, whichever voice they look at.
    pc.act("hangUp").await;
    pc.ready().await;
    pc.does(json!({"do": "previewVoice", "id": "Hugh"})).await;
    pc.until("the preview", || pc.pretend.desk().made.last().unwrap() == &("Hi, I'm Hugh.".into(), "Alfie".into())).await;
    shared.check_only_words();
}

#[tokio::test]
async fn two_computers_talk_with_two_bots_at_the_same_time() {
    let shared = Shared::start(|thread, _| done(if thread == "main" { "GucciBot here." } else { "Waffle here." })).await;
    let (one, two) = (shared.pc().await, shared.pc().await);
    two.does(json!({"do": "switchTo", "id": "w"})).await;
    two.see("Waffle", |view| view["current"] == "w" && view["phase"]["is"] == "ready").await;
    tokio::join!(one.call(), two.call());
    for turn in 1..=3 {
        tokio::join!(one.tell("Hello, how's it going?"), two.tell("Tell me who you are."));
        one.until("GucciBot", || one.times_heard("GucciBot here.") == turn).await;
        two.until("Waffle", || two.times_heard("Waffle here.") == turn).await;
        shared.listens(&one).await;
        shared.listens(&two).await;
    }
    // One of them cuts in, and the other goes on.
    one.pretend.stay_at("GucciBot here.");
    two.pretend.stay_at("Waffle here.");
    tokio::join!(one.tell("And now?"), two.tell("And you now?"));
    one.until("GucciBot", || one.times_heard("GucciBot here.") == 4).await;
    two.until("Waffle", || two.times_heard("Waffle here.") == 4).await;
    one.pretend.say("Stop, that's enough.");
    one.until("silence", || one.is_quiet()).await;
    one.see("hearing them", |view| view["isHearingSpeech"] == true).await;
    two.see("the bot talking", |view| view["phase"]["is"] == "speaking" && view["isHearingSpeech"] == false).await;
    assert!(!two.is_quiet());
    one.act("hangUp").await;
    one.ready().await;
    assert_eq!(two.view()["isHandsFree"], true);
    two.pretend.go_on();
    two.see("listening", is_listening).await;
    assert_eq!((one.pretend.heard().len(), two.pretend.heard().len()), (4, 4));
    assert!(lines(&one.view()).contains(&"And now?") && !lines(&two.view()).contains(&"And now?"));
    shared.check_only_words();
}

#[tokio::test]
async fn a_round_speaks_there() {
    let shared = Shared::start(|_, _| done("unexpected")).await;
    round_with_news(&shared);
    let pc = shared.pc().await;
    pc.call().await;
    run_round(&pc).await;
    pc.hears(LIMIT).await;
    shared.listens(&pc).await;
    assert!(shared.pretend.heard().is_empty());

    // And one can be made by voice.
    pc.tell("Waffle, sweep every 2 hours.").await;
    pc.hears("Add sweep for Waffle to report on bot activity every 2 hours while GucciBot is open?").await;
    shared.listens(&pc).await;
    pc.tell("Yes.").await;
    pc.see("saved", |view| view["bots"][1]["rounds"][0]["minutes"] == 120).await;
    assert!(shared.sent_to("main").is_empty());
    shared.check_only_words();
}

const LIMIT: &str = "A plan limit has 10 percent or less left. Check Rounds for details.";

/// The next look at the limits has something to say.
fn round_with_news(shared: &Shared) {
    let limits = json!({"enabled": true, "instanceId": "codex", "displayName": "private",
        "usageLimits": {"checkedAt": "2026-03-04T08:30:00Z", "windows": [{"label": "Weekly", "usedPercent": 95}]}});
    write(shared.folder.path().join("t3home/caches/codex.json"), limits.to_string());
}

async fn run_round(pc: &Pc) {
    pc.does(json!({"do": "saveRound", "id": "first", "name": "Limits", "source": "usage", "minutes": 60})).await;
    let view = pc.see("the round", |view| view["bots"][0]["rounds"][0]["id"].is_string()).await;
    pc.does(json!({"do": "runRound", "id": "first", "round": view["bots"][0]["rounds"][0]["id"]})).await;
}

// MARK: What doesn't work

#[tokio::test]
async fn says_there_why_nobody_can_talk() {
    let shared = Shared::start(|_, _| done("Okay.")).await;
    let pretend = Pretend::default();
    pretend.desk().no_ears = Some("The download broke off.".into());
    let pc = Pc::start(&shared.world, pretend);
    pc.join(&shared).await;
    pc.see("the problem", |view| view["problem"].as_str().is_some_and(|why| why.contains("The download broke off."))).await;
    // It opens at once, and closes again as the home can't use it.
    for act in ["talk", "startCall", "startDictation"] {
        pc.act(act).await;
        pc.ready().await;
    }
    assert!(pc.view()["problem"].is_string());
    assert_eq!(pc.view()["isHandsFree"], false);
    // It's tried again when they talk.
    pc.pretend.desk().no_ears = None;
    pc.act("talk").await;
    pc.ready().await;
}

#[tokio::test]
async fn without_a_microphone_there_they_only_type() {
    let shared = Shared::start(|_, _| done("Okay.")).await;
    let deaf = Pretend::default();
    deaf.desk().denies_microphone = true;
    let deaf = Pc::start(&shared.world, deaf);
    deaf.join(&shared).await;
    shared.can_talk(&deaf, false).await;
    deaf.act("talk").await;
    deaf.does(json!({"do": "submit", "bot": "first", "text": "Hello", "revision": 0})).await;
    deaf.see("the answer", |view| lines(view) == ["Hello", "Okay."]).await;
    assert_eq!(deaf.pretend.microphone(), None);
}

#[tokio::test]
async fn a_fault_there_ends_only_what_goes_on_there() {
    let shared = Shared::start(|_, _| done("Okay.")).await;
    let pc = shared.pc().await;
    pc.call().await;
    pc.pretend.lose_microphone();
    let view = pc.see("the end", |view| view["isHandsFree"] == false && view["problem"].is_string()).await;
    assert!(view["problem"].as_str().unwrap().contains("lost"));
    pc.hears("Sorry, something went wrong.").await;
    pc.ready().await;

    pc.pretend.desk().panics = true;
    pc.ask("Does this work?").await;
    pc.see("the problem", |view| view["problem"].as_str().is_some_and(|why| why.contains("on this device"))).await;
    pc.pretend.desk().panics = false;
    pc.ready().await;
    pc.ask("Does it work now?").await;
    pc.see("the answer", |view| lines(view) == ["Does it work now?", "Okay."]).await;
    // The desk never noticed.
    assert_eq!(shared.view().problem, None);
}

#[tokio::test]
async fn five_quiet_minutes_end_a_call_there() {
    let mut world = World::new(|_, _| done("Okay.")).await;
    world.second = Duration::from_millis(4);
    world.open();
    world.see("the start", View::can_submit).await;
    let shared = Shared::with(world).await;
    let pc = shared.pc().await;
    for is_muted in [false, true] {
        pc.act("startCall").await;
        pc.see("the call", |view| view["isHandsFree"] == true).await;
        if is_muted {
            pc.act("toggleMute").await;
        }
        let view = pc.see("the end", |view| view["isHandsFree"] == false).await;
        assert_eq!(view["problem"], "I turned hands-free off after five quiet minutes.");
        pc.ready().await;
        pc.act("dismissProblem").await;
        pc.see("no problem", |view| view["problem"].is_null()).await;
    }
    // Both ends know that it's over.
    pc.call().await;
}

// MARK: A lost link

/// The user presses Stop just before the link breaks, so it only gets there once another reply is going on.
#[tokio::test]
async fn a_stop_that_comes_late_leaves_the_next_reply_alone() {
    let shared = Shared::start(|_, _| running("One. Two.\n")).await;
    let pc = shared.pc().await;
    let stop =
        |view: &Value| pc.homes.command("act", json!({"act": {"do": "stop", "bot": view["current"], "turn": view["turn"]}}));
    shared.submit("Count to ten");
    let first = pc.see("the first reply", |view| last_line(view) == "One. Two.").await;
    shared.wire.turn(Mood::Silent);
    let late = stop(&first);
    tokio::time::sleep(Duration::from_millis(50)).await;

    shared.answer(|_, _| done("One. Two. Three."));
    shared.wait("the end of the first", View::can_submit).await;
    shared.answer(|_, _| running("Red. Blue.\n"));
    shared.submit("Name some colors");
    shared.wait("the second reply", |view| last(view) == "Red. Blue.").await;
    shared.wire.turn(Mood::Broken);
    pc.until("the lost link", || pc.homes.state()["list"][0]["standing"]["is"] != "connected").await;
    shared.wire.turn(Mood::Works);
    pc.homes.wake();
    assert_eq!(late.await, Ok(Value::Null));
    let second = pc.see("the second reply there", |view| last_line(view) == "Red. Blue.").await;
    assert_eq!((shared.now().await.phase, &second["phase"]["is"]), (Phase::Thinking, &json!("thinking")));
    assert_ne!(first["turn"], second["turn"]);

    stop(&second).await.unwrap();
    pc.see("the end of the second", |view| view["phase"]["is"] == "ready").await;
    // Nothing goes on that this could be for.
    stop(&second).await.unwrap();
    shared.answer(|_, _| done("Okay."));
    assert_eq!(last(&shared.say("Never mind").await), "Okay.");
}

/// The link breaks now. Nothing is left of it on either side, and it all works again once there's another one.
async fn breaks(shared: &Shared, pc: &Pc) {
    shared.wire.turn(Mood::Broken);
    pc.until("the end there", || pc.pretend.microphone().is_none() && pc.is_quiet()).await;
    let is_at_rest = |view: &Value| ["isHandsFree", "isRecording", "isDictating", "isLocked"].iter().all(|it| view[it] == false);
    let view = pc.see("no call", is_at_rest).await;
    assert!(["ready", "thinking"].contains(&view["phase"]["is"].as_str().unwrap()), "{}", view["phase"]);
    let start = Instant::now();
    loop {
        let is_over = shared
            .far_seat(|here| {
                let own = here.own();
                let is_free = !own.is_hands_free && !own.is_muted && !own.is_locked && !own.is_hearing_speech;
                is_free && own.recording.is_none() && own.call.is_none() && own.ears.is_err() && own.draft.dictation.is_none()
            })
            .await;
        if is_over == [true] {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(15), "the seat still has a call");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let why = pc.homes.command("act", json!({"act": {"do": "startCall"}})).await.unwrap_err();
    assert!(why.starts_with("Can’t reach Mac now"), "{why}");
    let heard = pc.pretend.heard();
    pc.pretend.go_on();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!((pc.pretend.microphone(), pc.pretend.heard()), (None, heard));

    shared.wire.turn(Mood::Works);
    pc.homes.wake();
    shared.can_talk(pc, true).await;
    shared.answer(|_, _| done("Back again."));
    pc.call().await;
    pc.tell("Are you still there?").await;
    pc.hears("Back again.").await;
    pc.act("hangUp").await;
    pc.ready().await;
    shared.check_only_words();
}

#[tokio::test]
async fn a_lost_link_ends_a_recording() {
    let shared = Shared::start(|_, _| done("Okay.")).await;
    let pc = shared.pc().await;
    pc.press().await;
    pc.see("listening", |view| view["isRecording"] == true).await;
    pc.pretend.say("Nobody hears this");
    breaks(&shared, &pc).await;
    assert!(!lines(&pc.view()).contains(&"Nobody hears this"));
}

#[tokio::test]
async fn a_lost_link_ends_a_dictation_and_keeps_the_draft() {
    let shared = Shared::start(|_, _| done("Okay.")).await;
    let pc = shared.pc().await;
    pc.does(json!({"do": "type", "bot": "first", "text": "Dear Ann,"})).await;
    pc.act("startDictation").await;
    pc.see("dictating", |view| view["isDictating"] == true).await;
    pc.until("the microphone", || pc.pretend.microphone() == Some(false)).await;
    pc.pretend.say("thanks for the flowers");
    breaks(&shared, &pc).await;
    assert_eq!(pc.view()["draft"]["text"], "Dear Ann,");
}

#[tokio::test]
async fn a_lost_link_ends_a_call_while_someone_talks() {
    let shared = Shared::start(|_, _| done("Okay.")).await;
    let pc = shared.pc().await;
    pc.call().await;
    pc.pretend.say("And another thing");
    pc.see("hearing them", |view| view["isHearingSpeech"] == true).await;
    breaks(&shared, &pc).await;
}

#[tokio::test]
async fn a_lost_link_ends_a_call_while_the_bot_talks() {
    let shared = Shared::start(|_, _| done("Once upon a time. There was a bot. The end.")).await;
    let pc = shared.pc().await;
    pc.call().await;
    pc.pretend.stay_at("There was a bot.");
    pc.tell("Tell me a story.").await;
    pc.hears("There was a bot.").await;
    breaks(&shared, &pc).await;
    assert!(!pc.pretend.has_heard("The end."));
}

#[tokio::test]
async fn a_lost_link_leaves_the_question_unanswered() {
    let shared =
        Shared::start(|_, message| done(if message.starts_with("Delete Waffle please") { "(delete Waffle)" } else { "Okay." }))
            .await;
    let pc = shared.pc().await;
    pc.call().await;
    pc.pretend.stay_at("Should I delete Waffle?");
    pc.tell("Delete Waffle please").await;
    pc.pretend.quiet(4).await;
    pc.hears("Should I delete Waffle?").await;
    breaks(&shared, &pc).await;
    assert_eq!(names(&pc.view()), EVERYONE);
}

#[tokio::test]
async fn a_lost_link_ends_a_call_that_moved() {
    let shared = Shared::start(|thread, _| done(if thread == "main" { "(switch Waffle)" } else { "Waffle here." })).await;
    let pc = shared.pc().await;
    pc.call().await;
    pc.tell("Put Waffle on please.").await;
    pc.see("Waffle", |view| view["current"] == "w" && is_listening(view)).await;
    breaks(&shared, &pc).await;
}

#[tokio::test]
async fn a_lost_link_ends_only_the_call_that_used_it() {
    let shared = Shared::start(|_, _| done("Okay.")).await;
    let pc = shared.pc().await;
    shared.world.call().await;
    pc.does(json!({"do": "switchTo", "id": "w"})).await;
    pc.see("Waffle", |view| view["current"] == "w" && view["phase"]["is"] == "ready").await;
    pc.call().await;
    breaks(&shared, &pc).await;
    assert!(shared.view().is_hands_free);
    assert_eq!(shared.pretend.microphone(), Some(true));
}

#[tokio::test]
async fn a_lost_link_stops_a_round_that_speaks() {
    let shared = Shared::start(|_, _| done("Okay.")).await;
    round_with_news(&shared);
    let pc = shared.pc().await;
    pc.call().await;
    pc.pretend.stay_at(LIMIT);
    run_round(&pc).await;
    pc.hears(LIMIT).await;
    breaks(&shared, &pc).await;
}

// MARK: What goes over the link

#[tokio::test]
async fn no_sound_goes_over_the_link() {
    let shared = Shared::start(|_, _| done("This is quite a long answer to a rather long question.")).await;
    let pc = shared.pc().await;
    pc.call().await;
    // Once nothing else is on its way.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let before = shared.wire.carried();
    let words = vec!["word"; 80].join(" ") + ".";
    // Twenty seconds of it.
    pc.tell(&words).await;
    pc.hears("This is quite a long answer to a rather long question.").await;
    shared.listens(&pc).await;
    let after = shared.wire.carried();
    let [there, back] = [after[0] - before[0], after[1] - before[1]];
    let heard = 80 * crate::voice::BLOCK * size_of::<f32>();
    let said = pc.pretend.desk().played.iter().map(|(.., length)| length * size_of::<f32>()).sum::<usize>();
    eprintln!("{there} bytes went there and {back} came back, for {heard} bytes of speech and {said} of the answer");
    assert!(there < heard / 50, "{there} of {heard}");
    assert!(there < 20_000 && back < 60_000);
    shared.check_only_words();
}

/// How much later the bot's answer begins when the user is on another computer. It times the same turns at the desk and
/// there, one after the other. Run it by itself, on a computer with little else to do:
/// `cargo test -p guccibot-home --lib -- --ignored --nocapture how_much_later`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "it measures, and takes a while"]
async fn how_much_later_an_answer_from_there_begins() {
    const TURNS: usize = 12;
    let shared = Shared::start(|_, _| done("Fine, thanks.")).await;
    let pc = shared.pc().await;
    pc.does(json!({"do": "switchTo", "id": "w"})).await;
    pc.see("Waffle", |view| view["current"] == "w" && view["phase"]["is"] == "ready").await;
    shared.world.call().await;
    pc.call().await;
    let since = |from: Instant, to: Instant| to.saturating_duration_since(from).as_secs_f64() * 1e3;
    // From the last word made out until the speakers get the answer, at the desk and there without and with a slow link.
    // Then what the link takes of that, there and back.
    let (mut at_desk, mut from_there, mut on_the_way) = (vec![], [vec![], vec![]], [vec![], vec![]]);
    for turn in 1..=TURNS {
        let before = shared.pretend.desk().played.len();
        shared.world.tell("How are you today?").await;
        shared.world.until("the answer", || shared.pretend.desk().played.len() > before).await;
        shared.world.see("listening", |view| view.phase == Phase::Listening && !view.is_hearing_speech).await;
        let (made_out, began) = shared.pretend.times();
        at_desk.push(since(made_out, began));
        for (slow, delay) in [0, 50].into_iter().enumerate() {
            shared.wire.delay(Duration::from_millis(delay));
            let before = pc.pretend.desk().played.len();
            pc.tell("How are you today?").await;
            pc.until("the answer", || pc.pretend.desk().played.len() > before).await;
            pc.see("listening", |view| is_listening(view) && lines(view).len() == 2 * (2 * (turn - 1) + slow + 1)).await;
            let (made_out, began) = pc.pretend.times();
            from_there[slow].push(since(made_out, began));
            let carried = shared.bots.carried.lock().unwrap();
            let last = |way, is_it: fn(&Value) -> bool| carried.iter().rev().find(|it| it.0 == way && is_it(&it.1)).unwrap().2;
            let heard = last(Way::ToHome, |word| word["words"].is_array());
            let said = last(Way::ToDevice, |word| word["say"].is_object());
            on_the_way[slow].push(since(made_out, heard) + since(said, began));
        }
        // Whatever is still on its way comes at that speed.
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    let show = |what: &str, mut all: Vec<f64>| {
        assert_eq!(all.len(), TURNS);
        all.sort_by(f64::total_cmp);
        let middle = (all[TURNS / 2 - 1] + all[TURNS / 2]) / 2.0;
        eprintln!("{what:<52} {middle:7.1} ms   {:.1} to {:.1}", all[0], all[TURNS - 1]);
    };
    eprintln!("{TURNS} turns each, median and range");
    show("At the desk, words to answer", at_desk);
    let [near, far] = from_there;
    show("Joined on loopback, words to answer", near);
    show("Joined with 50 ms each way, words to answer", far);
    let [near, far] = on_the_way;
    show("Of that the way there and back, on loopback", near);
    show("Of that the way there and back, with 50 ms", far);
}

/// A sound whose home is the test.
struct Direct {
    talk: Box<dyn guccibot_homes::Talk>,
    pretend: Pretend,
    said: Arc<Mutex<Vec<Value>>>,
    _world: World,
    _sound: Arc<JoinedSound>,
}

impl Direct {
    async fn start() -> Self {
        let world = World::new(|_, _| done("Okay.")).await;
        let pretend = Pretend::default();
        let (sound, _) = sound(&world, &pretend);
        let said = Arc::<Mutex<Vec<Value>>>::default();
        let to_said = said.clone();
        let talk = sound.begin(Arc::new(move |word| to_said.lock().unwrap().push(word)));
        talk.hear(json!("getReady"));
        let direct = Self { talk, pretend, said, _world: world, _sound: sound };
        direct.says(&json!({"ready": []})).await;
        direct
    }

    async fn until(&self, what: &str, is_true: impl Fn() -> bool) {
        let start = Instant::now();
        while !is_true() {
            assert!(start.elapsed() < Duration::from_secs(15), "{what}: {:?}", self.said.lock().unwrap());
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    async fn says(&self, word: &Value) {
        self.until(&word.to_string(), || self.said.lock().unwrap().contains(word)).await;
    }

    fn act(&self, act: &str) {
        self.talk.act(json!({"do": act})).unwrap();
    }

    fn say(&self, words: &str, after: usize) {
        let say = json!({"words": words, "voice": "Harper", "speed": 1.0, "manner": "usual", "after": after});
        self.talk.hear(json!({"say": say}));
    }
}

#[tokio::test]
async fn nothing_the_home_says_opens_the_microphone() {
    let direct = Direct::start().await;
    let words = [
        json!("getReady"),
        json!("listen"),
        json!({"listen": {"take": 1, "to": "call"}}),
        json!({"listen": 1}),
        json!({"began": {"take": 1, "to": "talk"}}),
        json!({"standBy": true}),
        json!({"goOn": 0}),
        json!({"letGo": 0}),
        json!({"unmuted": 1}),
        json!({"stopListening": 0}),
        json!({"now": {"stage": "listening", "isAsked": false, "pause": "normal"}}),
        json!({"do": "talk"}),
        json!({"do": "startCall"}),
        json!(null),
        json!([1, 2]),
    ];
    let count = AtomicUsize::new(0);
    for word in words {
        direct.talk.hear(word);
        direct.say("Listen!", direct.said.lock().unwrap().len());
        // Once it says this, it has done all of the above.
        let times = count.fetch_add(1, SeqCst) + 1;
        direct.until("the word", || direct.pretend.heard().len() == times).await;
        assert_eq!((direct.pretend.microphone(), direct.pretend.desk().stands_by), (None, false));
    }
    assert!(direct.talk.act(json!({"do": "submit"})).is_err());
    assert!(direct.talk.act(json!({"do": "listen"})).is_err());
    // Only the user does.
    direct.act("startCall");
    direct.until("the microphone", || direct.pretend.microphone() == Some(true)).await;
    // And the home can end that one, but not another one with a word that comes too late.
    direct.act("toggleMute");
    direct.act("toggleMute");
    direct.talk.hear(json!({"stopListening": 1}));
    direct.says(&json!({"unmuted": 3})).await;
    direct.until("the microphone", || direct.pretend.microphone() == Some(true)).await;
    direct.talk.hear(json!({"stopListening": 3}));
    direct.until("the end", || direct.pretend.microphone().is_none()).await;
}

#[tokio::test]
async fn what_the_home_said_before_it_knew_is_never_heard() {
    let direct = Direct::start().await;
    direct.act("startCall");
    direct.until("the microphone", || direct.pretend.microphone() == Some(true)).await;
    direct.pretend.stay_at("One.");
    let known = || direct.said.lock().unwrap().len();
    let before = known();
    direct.say("One.", before);
    direct.until("one", || direct.pretend.has_heard("One.")).await;
    direct.act("talk");
    direct.says(&json!("cutIn")).await;
    direct.until("silence", || !crate::voice::Line::is_playing(&direct.pretend)).await;
    direct.pretend.go_on();
    // Two is still on its way when they cut in, and three is said after the home heard of that.
    direct.say("Two.", before);
    direct.say("Three.", known());
    direct.until("three", || direct.pretend.has_heard("Three.")).await;
    assert_eq!(direct.pretend.heard(), ["One.", "Three."]);
    // All of them count, or the home would wait for the last.
    let all = json!({"spoken": {"got": 3, "made": 3, "heard": 3, "isTalking": false}});
    direct.says(&all).await;
}

#[tokio::test]
async fn words_that_come_all_at_once_count_as_if_they_had_not() {
    let world = World::start(|_, message| {
        done(match message {
            _ if message.starts_with("Delete Waffle please") => "(delete Waffle)",
            _ if message.starts_with("Delete Zebra please") => "(delete Zebra)",
            _ => "Okay.",
        })
    })
    .await;
    let unused = Pretend::default();
    let seat = world.bot().0.home.sit(DeviceId::Linked("pc".into()), Senses { load_voice: None, ..unused.senses() }, |_| ());
    let said = Arc::<Mutex<Vec<Value>>>::default();
    let to_said = said.clone();
    let hears = seat.speech(Arc::new(move |word| to_said.lock().unwrap().push(word)));
    let tell = |words: Value| assert!(words.as_array().unwrap().iter().all(|word| hears(word.clone())));
    let sentences =
        || said.lock().unwrap().iter().filter_map(|word| Some(word["say"]["words"].as_str()?.into())).collect::<Vec<String>>();
    tell(json!([{"voice": null}, {"microphone": true}, {"ears": null}, {"ready": []}, {"began": {"take": 1, "to": "call"}}]));
    tell(json!([{"listening": 1}, {"spokeUp": 1}, {"words": [1, "Delete Waffle please"]}]));
    world.until("the question", || sentences().last().is_some_and(|it| it == "Should I delete Waffle?")).await;
    // Hearing it takes longer than what the home still does for this turn. Then that it was heard to its end arrives along
    // with the answer.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let count = sentences().len();
    let spoken = json!({"got": count, "made": count, "heard": count, "isTalking": false});
    tell(json!([{"spoken": spoken}, {"spokeUp": 1}, {"words": [1, "Yes."]}]));
    world.until("the answer", || sentences().len() > count).await;
    assert_eq!(sentences()[count], "Okay, deleting Waffle.");

    // The same when the device didn't know yet that the bot was done.
    let spoken = |count| json!({"spoken": {"got": count, "made": count, "heard": count, "isTalking": false}});
    let count = sentences().len();
    tell(json!([spoken(count), {"spokeUp": 1}, {"words": [1, "Delete Zebra please"]}]));
    world.until("the next question", || sentences().last().is_some_and(|it| it == "Should I delete Zebra?")).await;
    // It's no answer before the question was heard.
    let count = sentences().len();
    tell(json!([{"aside": [1, "Yes."]}]));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(sentences().len(), count);
    tell(json!([spoken(count), {"aside": [1, "Yes."]}]));
    world.until("the answer", || sentences().len() > count).await;
    assert_eq!(sentences()[count..], ["Okay, deleting Zebra."]);
    assert!(!hears(json!("a".repeat(crate::bot::MOST_UNHEARD))), "far more than anyone says");
}

/// The home and the device could be of different ages, and these are what they agree on.
#[test]
fn says_these_words() {
    use crate::speech::{FromDevice, Manner, Moment, Report, Sentence, Spoken, Stage, ToDevice, Use};

    let sentence = Sentence { words: "Hi.".into(), voice: "Harper".into(), speed: Speed::default(), manner: Manner::Usual };
    let speed = json!(Speed::default());
    let to_device = [
        (ToDevice::GetReady, json!("getReady")),
        (ToDevice::StopListening(7), json!({"stopListening": 7})),
        (
            ToDevice::Say { sentence, after: 3 },
            json!({"say": {"words": "Hi.", "voice": "Harper", "speed": speed, "manner": "usual", "after": 3}}),
        ),
        (ToDevice::StopTalking, json!("stopTalking")),
        (
            ToDevice::Now(Moment { stage: Stage::Thinking, ..Default::default() }),
            json!({"now": {"stage": "thinking", "isAsked": false, "asked": null, "pause": "normal"}}),
        ),
    ];
    for (word, expected) in to_device {
        assert_eq!(json!(word), expected);
        assert_eq!(serde_json::from_value::<ToDevice>(expected).unwrap(), word);
    }
    let spoken = Spoken { got: 3, made: 2, heard: 1, is_talking: true };
    let from_device = [
        (FromDevice::Began { take: 1, to: Use::Talk, asked: None }, json!({"began": {"take": 1, "to": "talk", "asked": null}})),
        (FromDevice::Muted(2), json!({"muted": 2})),
        (FromDevice::Unmuted(3), json!({"unmuted": 3})),
        (FromDevice::HungUp, json!("hungUp")),
        (FromDevice::CutIn, json!("cutIn")),
        (FromDevice::Spoken(spoken), json!({"spoken": {"got": 3, "made": 2, "heard": 1, "isTalking": true}})),
        (FromDevice::Report(Report::GettingReady("…".into())), json!({"gettingReady": "…"})),
        (FromDevice::Report(Report::Voice(Ok(()))), json!({"voice": null})),
        (FromDevice::Report(Report::Ears(Err("No.".into()))), json!({"ears": "No."})),
        (FromDevice::Report(Report::Microphone(true)), json!({"microphone": true})),
        (FromDevice::Report(Report::Ready(vec!["No.".into()])), json!({"ready": ["No."]})),
        (FromDevice::Report(Report::Listening(1)), json!({"listening": 1})),
        (FromDevice::Report(Report::Dropped(1)), json!({"dropped": 1})),
        (FromDevice::Report(Report::Locked(1)), json!({"locked": 1})),
        (FromDevice::Report(Report::MakingOut(1)), json!({"makingOut": 1})),
        (FromDevice::Report(Report::GoesOn(1)), json!({"goesOn": 1})),
        (FromDevice::Report(Report::SoFar(1, "Hi".into())), json!({"soFar": [1, "Hi"]})),
        (FromDevice::Report(Report::Words(1, "Hi".into())), json!({"words": [1, "Hi"]})),
        (FromDevice::Report(Report::Failed(1, "No.".into())), json!({"failed": [1, "No."]})),
        (FromDevice::Report(Report::Aside(1, "Yes".into())), json!({"aside": [1, "Yes"]})),
        (FromDevice::Report(Report::SpokeUp(1)), json!({"spokeUp": 1})),
        (FromDevice::Report(Report::Nobody(1)), json!({"nobody": 1})),
        (FromDevice::Report(Report::Quiet(1)), json!({"quiet": 1})),
    ];
    for (word, expected) in from_device {
        assert_eq!(json!(word), expected);
        assert_eq!(serde_json::from_value::<FromDevice>(expected).unwrap(), word);
    }
}
