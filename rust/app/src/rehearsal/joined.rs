//! The same with the bots on another computer: the real ears and voice are here, and a real link carries the words there.

use guccibot_home::JoinedSound;
use guccibot_homes::{Homes, HomesFile, HomesSecrets, HomesSetup, Host, HostFile, HostSecrets, HostSetup, Told, link::Listen};

use super::*;

/// The computer that the user talks to. The bots are in the world of the rehearsal.
struct Laptop {
    homes: Homes,
    view: Arc<Mutex<Value>>,
}

impl Laptop {
    fn view(&self) -> Value {
        self.view.lock().unwrap().clone()
    }

    async fn act(&self, act: &str) {
        self.homes.command("act", json!({"act": {"do": act}})).await.unwrap();
    }

    fn lines(&self) -> Vec<String> {
        let view = self.view();
        view["lines"].as_array().into_iter().flatten().map(|line| line["text"].as_str().unwrap().into()).collect()
    }

    async fn until(&self, what: &str, is_true: impl Fn() -> bool) {
        let start = Instant::now();
        while !is_true() {
            let (view, lines) = (self.view(), self.lines());
            assert!(start.elapsed() < Duration::from_secs(40), "{what}: {} {lines:?} {}", view["phase"], view["problem"]);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Waits for a reply to the user's last words, and returns both.
    async fn reply(&self, before: usize, words: &str) -> (String, String) {
        let is_there = || self.lines().len() >= before + 2 && self.lines().last().is_some_and(|line| line.contains(words));
        self.until("a reply", is_there).await;
        let lines = self.lines();
        (lines[lines.len() - 2].to_lowercase(), lines[lines.len() - 1].clone())
    }
}

/// The same models as the other one.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the real ears and voice, which are a big download"]
async fn a_call_with_the_bots_of_another_computer_with_the_real_ears_and_voice() {
    let (voice, ears) = real_ones();
    let senses = |room: &Room| {
        let (voice, ears) = (voice.clone(), ears.clone());
        Senses {
            line: Arc::new(room.clone()),
            may_listen: || async { true }.boxed_local(),
            load_voice: Some(Arc::new(move |_| Ok(voice.clone()))),
            load_ears: Arc::new(move |_, _| Ok(ears.clone())),
            ..Senses::none()
        }
    };
    let (studio, room) = (Room::new(), Room::new());
    let world = World::start(senses(&studio)).await;
    world.wait("the start", View::can_submit).await;
    let host = Host::start(HostSetup {
        engine: Arc::new(world.home.clone()),
        name: "Studio".into(),
        relay: None,
        listen: Listen::At { address: ([127, 0, 0, 1], 0).into(), told: vec![] },
        file: HostFile { is_shared: true, ..Default::default() },
        secrets: HostSecrets::default(),
        save_file: Box::new(|_| Ok(())),
        save_secrets: Box::new(|_| Ok(())),
    })
    .await;

    let view = Arc::<Mutex<Value>>::default();
    let tells = view.clone();
    let mut setup = Setup::real();
    setup.support = world.folder.path().join("laptop");
    let homes = Homes::start(HomesSetup {
        name: "Laptop".into(),
        app: "test".into(),
        relay: None,
        host: None,
        sound: Some(Arc::new(JoinedSound::start(&setup, senses(&room), |_| ()))),
        file: HomesFile::default(),
        secrets: HomesSecrets::default(),
        save_file: Box::new(|_| Ok(())),
        save_secrets: Box::new(|_| Ok(())),
        tell: Box::new(move |told| {
            if let Told::View(view) = told {
                *tells.lock().unwrap() = Value::clone(&view);
            }
        }),
    });
    let laptop = Laptop { homes, view };
    let link = host.invite().await.unwrap().link;
    laptop.homes.command("join_home", json!({"code": link})).await.unwrap();
    laptop.until("joining", || laptop.homes.state()["joining"]["is"] == "joined").await;
    let id = laptop.homes.state()["joining"]["id"].clone();
    laptop.homes.command("use_home", json!({"id": id})).await.unwrap();
    laptop.until("the bots", || laptop.view()["phase"]["is"] == "ready" && laptop.view()["hasMicrophone"] == true).await;

    let mut it = Rehearsal { world, room, voice, lines: HashMap::new(), start: Instant::now(), failed: Mutex::default() };
    it.lines = LINES.map(|line| (line, it.render(line, "Alfie"))).into();
    it.note("the user knows their lines");

    laptop.act("talk").await;
    laptop.until("the microphone", || it.room.air().listener.is_some()).await;
    it.say("What is two plus two?").await;
    laptop.act("sendRecording").await;
    let (said, answer) = laptop.reply(0, "four").await;
    it.note(&format!("you: {said}"));
    it.note(&format!("bot: {answer}"));
    it.check("the home gets what the ears here made out", it.world.last_sent().to_lowercase().contains("plus"));
    laptop.until("quiet", || laptop.view()["phase"]["is"] == "ready").await;

    laptop.act("startCall").await;
    laptop.until("the call", || laptop.view()["phase"]["is"] == "listening").await;
    it.say("What is two plus two?").await;
    laptop.reply(2, "four").await;
    laptop.until("the answer to be said", || !it.room.air().played.is_empty()).await;
    let is_quiet = || !it.room.is_playing() && laptop.view()["phase"]["is"] == "listening";
    laptop.until("quiet", is_quiet).await;
    let played = std::mem::take(&mut it.room.air().played);
    let heard = tokio::task::block_in_place(|| ears.transcribe(&played)).unwrap();
    it.check(&format!("the voice here says it: {heard}"), ["four", "4"].iter().any(|it| heard.to_lowercase().contains(it)));

    let before = laptop.lines().len();
    it.say("Tell me a story about a lighthouse.").await;
    laptop.until("the story", || it.room.is_playing()).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    it.say("Okay. Yeah.").await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    it.check("a nod doesn't stop it", it.room.is_playing() && laptop.lines().len() == before + 2);

    let (asked, before) = (Instant::now(), laptop.lines().len());
    let stopped = async {
        laptop.until("it to stop", || !it.room.is_playing()).await;
        asked.elapsed().as_secs_f64()
    };
    let ((), after) = tokio::join!(it.say("Wait, stop. What is two plus two?"), stopped);
    it.check(&format!("talking over it stops it, after {after:.2} s"), after < 3.0);
    let (said, answer) = laptop.reply(before, "four").await;
    it.note(&format!("you: {said}"));
    it.note(&format!("bot: {answer}"));
    it.check(
        "the home knows how much was heard here",
        it.world.last_sent().contains("The user heard your last reply up to: \"Old Marta"),
    );
    laptop.until("quiet", is_quiet).await;

    laptop.act("hangUp").await;
    laptop.until("the microphone to close", || it.room.air().listener.is_none()).await;
    let silent = studio.air();
    it.check("the home neither hears nor says anything itself", silent.listener.is_none() && silent.played.is_empty());
    drop(silent);
    assert_eq!(*it.failed.lock().unwrap(), Vec::<String>::new());
}
