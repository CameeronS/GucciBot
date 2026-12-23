//! A whole call with the real ears and voice, in real time and without a sound. Another voice plays the user.

use std::{
    collections::{HashMap, VecDeque},
    env, fs,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, Weak},
    thread,
    time::{Duration, Instant},
};

use futures_util::FutureExt;
use guccibot_core::{
    brain::{Kind, lesson},
    connection::T3Connection,
    sign_in,
};
use guccibot_home::voice::{Ears, Heard, Line, RATE, Voice};
use serde_json::{Value, json};
use tempfile::TempDir;

use self::support::{Request, TestServer};
use crate::{
    bot::{DeviceId, Home, Seat, Senses, Setup},
    senses,
    vault::BotVault,
    view::{Act, Phase, View},
    voice::line::resampler::Resampler,
};

mod joined;
#[path = "../../core/tests/support/mod.rs"]
mod support;

const TICK: Duration = Duration::from_millis(50);

/// A line that goes nowhere but takes as long as a real one.
#[derive(Clone, Default)]
struct Room(Arc<Mutex<Air>>);

#[derive(Default)]
struct Air {
    /// What the microphone is about to hear.
    coming: VecDeque<f32>,
    listener: Option<Heard>,
    /// What the speakers still have to play: how many seconds of which sentence.
    playing: VecDeque<(f64, usize)>,
    reached: Option<usize>,
    /// All that the speakers were given, as the ears would hear it.
    played: Vec<f32>,
    noise: u32,
}

impl Air {
    fn pass(&mut self) {
        let mut left = TICK.as_secs_f64();
        while let Some((seconds, sentence)) = self.playing.front_mut() {
            self.reached = Some(*sentence);
            if *seconds > left {
                *seconds -= left;
                break;
            }
            left -= *seconds;
            self.playing.pop_front();
        }
        let sound: Vec<_> = (0..RATE / 20).map(|_| self.coming.pop_front().unwrap_or_else(|| self.hiss() * 0.001)).collect();
        if let Some(heard) = &mut self.listener {
            heard(&sound);
        }
    }

    /// A little noise, from -1 to 1.
    fn hiss(&mut self) -> f32 {
        self.noise = self.noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

impl Room {
    fn new() -> Self {
        let room = Self::default();
        let air: Weak<Mutex<Air>> = Arc::downgrade(&room.0);
        thread::spawn(move || {
            let mut next = Instant::now();
            while let Some(air) = air.upgrade() {
                air.lock().unwrap().pass();
                drop(air);
                next += TICK;
                thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        });
        room
    }

    fn air(&self) -> MutexGuard<'_, Air> {
        self.0.lock().unwrap()
    }
}

impl Line for Room {
    fn listen(&self, _is_call: bool, heard: Heard) -> Result<Vec<f32>, String> {
        self.air().listener = Some(heard);
        Ok(vec![])
    }

    fn stand_by(&self, _is_on: bool) {}

    fn stop_listening(&self) {
        self.air().listener = None;
    }

    fn play(&self, sound: &[f32], rate: u32, sentence: usize) {
        let mut air = self.air();
        air.playing.push_back((sound.len() as f64 / f64::from(rate), sentence));
        air.played.extend(Resampler::new(rate, RATE as u32).all(sound));
    }

    fn stop_playing(&self) {
        self.air().playing.clear();
    }

    fn set_low(&self, _is_low: bool) {}

    fn is_playing(&self) -> bool {
        !self.air().playing.is_empty()
    }

    fn reached(&self) -> Option<usize> {
        self.air().reached
    }
}

/// What the bot answers to a message, and whether that's all of it.
type Reply = (String, &'static str);

fn done(text: &str) -> Reply {
    (text.into(), "completed")
}

/// T3 Code, as far as a call needs it.
fn answer(call: &Request, sent: &mut Vec<(String, String)>) -> Value {
    let args = call.args();
    let thread = args["threadId"].as_str().unwrap_or_default().to_string();
    match call.tool().as_str() {
        "t3_thread_send" => {
            sent.push((thread.clone(), args["message"].as_str().unwrap_or_default().into()));
            let run = sent.iter().filter(|(to, _)| *to == thread).count();
            json!({"threadId": thread, "runId": run.to_string()})
        }
        "t3_thread_read" => {
            let (mut items, mut runs, mut status) = (vec![], vec![], "completed");
            for ((_, message), run) in sent.iter().filter(|(to, _)| *to == thread).zip(1..) {
                let reply = script(message);
                status = reply.1;
                runs.push(json!({"runId": run.to_string(), "status": status}));
                items.push(json!({"type": "user_message", "runId": run.to_string(), "text": message}));
                items.push(json!({"type": "assistant_message", "runId": run.to_string(), "text": reply.0}));
            }
            let state = json!({"status": status, "latestRunId": runs.len().to_string(), "title": "Dashboard", "archived": false,
                "createdAt": "2026-12-18T00:00:00.000Z"});
            json!({"thread": state, "items": items, "recentRuns": runs})
        }
        "t3_thread_list" => json!({"threads": []}),
        "t3_project_list" => json!({"projects": []}),
        "t3_environment_links" => json!({"links": []}),
        _ => json!({}),
    }
}

const PROVIDER: &str = r#"{"instanceId": "claudeAgent", "displayName": "Claude", "enabled": true, "installed": true, "status": "ready",
    "models": [{"slug": "claude-sonnet-5-5", "name": "Sonnet"}]}"#;

/// The bots in a folder of their own that goes away afterwards.
struct World {
    home: Home,
    seat: Seat,
    sent: Arc<Mutex<Vec<(String, String)>>>,
    _server: TestServer,
    folder: TempDir,
}

impl World {
    async fn start(senses: Senses) -> Self {
        let sent = Arc::<Mutex<Vec<_>>>::default();
        let to = sent.clone();
        let server = TestServer::scripted(move |call| {
            let result = if call.method() == "tools/list" {
                json!({"tools": [{"name": "t3_thread_list", "inputSchema": {"type": "object"}}]})
            } else {
                let output = answer(call, &mut to.lock().unwrap());
                json!({"content": [{"type": "text", "text": output.to_string()}], "structuredContent": output})
            };
            Some((200, "application/json", json!({"result": result}).to_string()))
        })
        .await;
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        let write = |name: &str, data: String| {
            fs::create_dir_all(place(name).parent().unwrap()).unwrap();
            fs::write(place(name), data).unwrap();
        };
        let bot = |id: &str, name: &str| json!({"id": id, "name": name, "voice": "Harper", "color": 0});
        let mut first = bot("first", "GucciBot");
        (first["thread"], first["taught"]) = ("main".into(), lesson("").into());
        let bots = json!({"bots": [first, bot("w", "Waffle")], "currentId": "first"});
        write("support/settings.json", json!({"bots": bots}).to_string());
        write("support/t3-code-sign-in.json", json!({"token": "test", "expires": 4e9}).to_string());
        write("t3home/caches/claude.json", PROVIDER.into());
        write("t3home/userdata/server-runtime.json", json!({"port": server.origin.port()}).to_string());
        // It only has to be there, as T3 Code answers directly.
        write(
            "t3",
            "#!/bin/sh
exit 1
"
            .into(),
        );
        #[cfg(unix)]
        fs::set_permissions(place("t3"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let vault = format!("dev.guccibot.test.{}", uuid::Uuid::new_v4().simple());
        let mut setup = Setup::real();
        setup.support = place("support");
        setup.home = place("home");
        setup.t3_home = place("t3home");
        setup.t3 = Some(place("t3"));
        setup.connect = |setup, _| Some(T3Connection::new(&sign_in::local_server(&setup.t3_home)?, "test"));
        // Not the user's own programs, mail and secrets.
        #[cfg(feature = "direct")]
        {
            use crate::{
                mail::{Both, Drawer},
                vault::System,
            };
            setup.claude = Some(place("claude"));
            setup.codex = Some(place("codex"));
            setup.antigravity = Some(place("agy"));
            let drawer =
                |account| Drawer::new(Arc::new(System { service: format!("{vault}.{account}"), account, problem: "problem" }));
            setup.drawers = Both { gmail: drawer("gmail"), outlook: drawer("outlook") };
        }
        setup.vault = BotVault::named(&vault);
        let home = Home::start(setup, None);
        let seat = home.sit(DeviceId::Home, senses, |_| ());
        Self { home, seat, sent, _server: server, folder }
    }

    fn view(&self) -> View {
        self.seat.view()
    }

    fn act(&self, act: Act) {
        self.seat.act(act);
    }

    async fn wait(&self, what: &str, is_true: impl Fn(&View) -> bool) {
        let start = Instant::now();
        while !is_true(&self.view()) {
            let view = self.view();
            assert!(start.elapsed() < Duration::from_secs(15), "{what}: {:?} {:?} {:?}", view.phase, texts(&view), view.problem);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// The last thing the bot got, apart from what only wakes it up.
    fn last_sent(&self) -> String {
        let sent = self.sent.lock().unwrap();
        let is_meant =
            |(to, message): &&(String, String)| to == "main" && !message.starts_with("(The user just started talking.");
        sent.iter().rfind(is_meant).map(|(_, message)| message.clone()).unwrap_or_default()
    }
}

fn texts(view: &View) -> Vec<&str> {
    view.lines.iter().map(|line| line.text.as_str()).collect()
}

struct Rehearsal {
    world: World,
    room: Room,
    voice: Arc<dyn Voice>,
    /// What the user is going to say, made beforehand so they never have to wait for their own voice.
    lines: HashMap<&'static str, Vec<f32>>,
    start: Instant,
    failed: Mutex<Vec<String>>,
}

impl Rehearsal {
    fn note(&self, what: &str) {
        println!("{:6.2}  {what}", self.start.elapsed().as_secs_f64());
    }

    fn check(&self, what: &str, is_true: bool) {
        self.note(&format!("{}  {what}", if is_true { "PASS" } else { "FAIL" }));
        if !is_true {
            self.failed.lock().unwrap().push(what.into());
        }
    }

    /// This voice saying this, the way the microphone would hear it.
    fn render(&self, words: &str, voice: &str) -> Vec<f32> {
        let mut sound = vec![];
        let add = &mut |piece: &[f32]| {
            sound.extend(piece);
            true
        };
        tokio::task::block_in_place(|| self.voice.speak(words, voice, add)).unwrap();
        Resampler::new(self.voice.rate(), RATE as u32).all(&sound)
    }

    async fn hear(&self, sound: Vec<f32>) {
        self.room.air().coming.extend(sound);
        self.until("the last of it", || self.room.air().coming.is_empty()).await;
    }

    async fn say(&self, words: &str) {
        self.note(&format!("> saying “{words}”"));
        self.hear(self.lines[words].clone()).await;
    }

    async fn until(&self, what: &str, is_true: impl Fn() -> bool) {
        let start = Instant::now();
        while !is_true() {
            let view = self.world.view();
            assert!(start.elapsed() < Duration::from_secs(40), "{what}: {:?} {:?} {:?}", view.phase, texts(&view), view.problem);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn is_talking(&self) -> bool {
        self.room.is_playing() && self.world.view().phase == Phase::Speaking
    }

    async fn quiet(&self) {
        let is_done = |view: View| matches!(view.phase, Phase::Ready | Phase::Listening) && !view.is_hearing_speech;
        self.until("quiet", || is_done(self.world.view()) && !self.room.is_playing()).await;
    }

    /// Waits for a reply to the user's last words, and returns both.
    async fn reply(&self, before: usize) -> (String, String) {
        let is_there =
            |view: View| view.lines.len() >= before + 2 && view.lines.last().is_some_and(|line| line.kind != Kind::User);
        self.until("a reply", || is_there(self.world.view())).await;
        let view = self.world.view();
        let (said, answer) = (&view.lines[view.lines.len() - 2].text, &view.lines[view.lines.len() - 1].text);
        self.note(&format!("you: {said}"));
        self.note(&format!("bot: {answer}"));
        (said.to_lowercase(), answer.clone())
    }
}

const LINES: [&str; 11] = [
    "What is two plus two?",
    "Please remember the milk.",
    "Tell me a story about a lighthouse.",
    "Okay. Yeah.",
    "Wait, stop. What is two plus two?",
    "How many projects do I have on",
    "this Mac?",
    "Ask me if you should count them.",
    "Yes, count my projects now.",
    "What's the capital of France?",
    "And of Spain too?",
];
const STORY: &str = "Old Marta kept the lighthouse on a rock so small that the gulls had to take turns.";

/// What T3 Code says, as far as it can make out the user.
fn script(message: &str) -> Reply {
    let words = message.split("\n\n").next().unwrap_or_default().to_lowercase();
    let has = |part: &str| words.contains(part);
    match () {
        () if has("lighthouse") => done(&format!(
            "{STORY} Every evening she climbed ninety steps and lit the lamp. One winter a storm cracked the great lens. She \
             had no spare glass, only a drawer full of old spoons. So she polished every one of them and hung them around the \
             flame. The light went out over the water in a hundred little pieces."
        )),
        () if has("ask me") => done("Should I count your projects now?"),
        () if has("yes") => done("You have three projects."),
        () if has("mac") => done("There are two on this one."),
        () if has("spain") => done("Paris, and Madrid."),
        () if has("france") => (String::new(), "running"),
        () if has("plus") => done("That makes four."),
        () => done("I didn't get that."),
    }
}

/// The models stay in the folder `GUCCIBOT_MODELS`, or in a temporary one. FluidAudio has a folder of its own.
fn real_ones() -> (Arc<dyn Voice>, Arc<dyn Ears>) {
    let models = env::var_os("GUCCIBOT_MODELS").map_or_else(|| env::temp_dir().join("guccibot-models"), PathBuf::from);
    println!("The models are in {}.", models.display());
    let real = senses::real(None);
    tokio::task::block_in_place(|| {
        let voice: Arc<dyn Voice> = (real.load_voice.unwrap())(&models).expect("a voice");
        let ears: Arc<dyn Ears> = (real.load_ears)(&models, &|_| ()).expect("ears");
        (voice, ears)
    })
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the real ears and voice, which are a big download, and takes a few minutes"]
async fn a_call_with_the_real_ears_and_voice() {
    let (voice, ears) = real_ones();
    let room = Room::new();
    let bots_voice = voice.clone();
    let world = World::start(Senses {
        elevenlabs: None,
        line: Arc::new(room.clone()),
        may_listen: || async { true }.boxed_local(),
        load_voice: Some(Arc::new(move |_| Ok(bots_voice.clone()))),
        load_ears: Arc::new(move |_, _| Ok(ears.clone())),
        hotkey: Arc::new(|_| true),
        copy: Arc::new(|_| Ok(())),
        launch_at_login: None,
    })
    .await;
    world.wait("the start", View::can_submit).await;
    let lines = HashMap::new();
    let mut it = Rehearsal { world, room, voice, lines, start: Instant::now(), failed: Mutex::default() };
    it.lines = LINES.map(|line| (line, it.render(line, "Alfie"))).into();
    let echo = it.render(STORY, "Harper");
    it.note("the user knows their lines");
    let count = || it.world.view().lines.len();

    it.world.act(Act::Talk);
    it.until("the microphone", || it.room.air().listener.is_some()).await;
    it.say("What is two plus two?").await;
    it.world.act(Act::SendRecording);
    let (said, answer) = it.reply(0).await;
    it.check("holding the hotkey gets an answer", said.contains("plus") && answer.contains("four"));
    it.quiet().await;

    it.world.act(Act::StartDictation);
    it.until("the microphone", || it.room.air().listener.is_some()).await;
    it.say("Please remember the milk.").await;
    let preview = |view: View| view.draft.dictation.is_some_and(|words| words.to_lowercase().contains("remember"));
    it.until("a preview", || preview(it.world.view())).await;
    it.world.act(Act::FinishDictation);
    it.quiet().await;
    let draft = it.world.view().draft;
    it.check(&format!("dictation gets into the draft: {}", draft.text), draft.text.to_lowercase().contains("milk"));

    it.world.act(Act::StartCall);
    it.world.wait("the call", |view| view.phase == Phase::Listening).await;
    let before = count();
    it.say("Tell me a story about a lighthouse.").await;
    it.until("the story", || it.is_talking()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    it.say("Okay. Yeah.").await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    it.check("a nod doesn't stop it", it.is_talking() && count() == before + 2);

    // A real microphone lets through a scrap like this now and then.
    for scrap in echo.chunks(9_600).take(3) {
        it.hear(scrap.iter().map(|it| it * 0.15).chain([0.0; 12_000]).collect()).await;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    it.check("its own echo doesn't stop it", it.is_talking() && count() == before + 2);

    let (asked, before) = (Instant::now(), count());
    let stopped = async {
        it.until("it to stop", || !it.room.is_playing()).await;
        asked.elapsed().as_secs_f64()
    };
    let ((), after) = tokio::join!(it.say("Wait, stop. What is two plus two?"), stopped);
    it.check(&format!("talking over it stops it, after {after:.2} s"), it.world.view().phase == Phase::Listening);
    let (_, answer) = it.reply(before).await;
    it.check("it answers the new question", answer.contains("four"));
    it.check(
        "the bot knows how much was heard",
        it.world.last_sent().contains("The user heard your last reply up to: \"Old Marta"),
    );
    it.quiet().await;

    let before = count();
    let thump = |at: usize| it.room.air().hiss() * 0.4 * (-(at as f32) / 900.0).exp();
    it.hear((0..4_000).map(thump).collect()).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    it.check("a thump says nothing", count() == before);

    // From here on they look at Waffle's chat, and the call goes on as before.
    it.world.act(Act::SwitchTo { id: "w".into() });
    it.world.wait("Waffle's chat", |view| view.shown().name == "Waffle").await;

    it.say("How many projects do I have on").await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    it.say("this Mac?").await;
    let (said, _) = it.reply(before).await;
    it.check("a pause in the middle of a sentence stays one question", said.contains("projects") && said.contains("mac"));
    it.quiet().await;

    let before = count();
    it.say("Ask me if you should count them.").await;
    it.reply(before).await;
    it.quiet().await;
    it.say("Yes, count my projects now.").await;
    let (_, answer) = it.reply(before + 2).await;
    it.check("repeating its words back is an answer and not an echo", answer.contains("three"));
    it.quiet().await;

    let before = count();
    it.say("What's the capital of France?").await;
    it.until("thinking", || it.world.view().phase == Phase::Thinking).await;
    it.say("And of Spain too?").await;
    let (said, _) = it.reply(before).await;
    it.check("adding something while it thinks counts", said.contains("france") && said.contains("spain"));
    it.quiet().await;

    it.check(
        "opening another chat leaves the call with the bot they talk to",
        it.world.view().roster.current().name == "GucciBot",
    );
    it.world.act(Act::HangUp);
    it.until("the microphone to close", || it.room.air().listener.is_none()).await;
    it.world.wait("the end of the call", |view| view.phase == Phase::Ready && !view.is_hands_free).await;
    assert_eq!(*it.failed.lock().unwrap(), Vec::<String>::new());
}
