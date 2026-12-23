//! The bots move between two homes, each with a T3 Code and agents of its own, over a real link. Whatever goes wrong on the
//! way, every bot lives in exactly one of them afterwards, with all of its chat.

use std::{collections::BTreeSet, future::pending, net::SocketAddr, ops::Range};

use futures_util::{
    FutureExt, StreamExt,
    future::{BoxFuture, ready},
};
use guccibot_core::{
    roster::Roster,
    rounds::{Round, Source},
};
use guccibot_homes::{
    Engine, Homes, HomesFile, HomesSecrets, HomesSetup, Host, HostFile, HostSecrets, HostSetup, Outcome, Save, Tell,
    link::Listen, moving::Step,
};
use tokio::net::TcpListener;

use super::{
    direct::{install, install_gemini, run_with},
    *,
};
use crate::view::Runner;

const LOST: &str = "It got lost.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trouble {
    /// The home doesn't do it.
    Fails,
    /// The home does it, and nobody hears that.
    Unheard,
    /// The home ends before it does it.
    Ends,
    /// The home does it and ends.
    EndsAfter,
    /// It takes this many milliseconds longer.
    Slow(u64),
}

/// The bots of a home, whose next step of some kind can go wrong.
#[derive(Clone)]
struct Meddler(Arc<Meddled>);

struct Meddled {
    home: Home,
    trouble: Mutex<Option<(&'static str, Trouble)>>,
    has_ended: AtomicBool,
    steps: Mutex<Vec<String>>,
}

impl Meddler {
    fn new(home: Home) -> Self {
        Self(Arc::new(Meddled { home, trouble: Mutex::default(), has_ended: false.into(), steps: Mutex::default() }))
    }

    fn has_ended(&self) -> bool {
        self.0.has_ended.load(SeqCst)
    }
}

impl Engine for Meddler {
    fn sit(&self, device: &str, tell: Tell) -> Box<dyn guccibot_homes::Seat> {
        Engine::sit(&self.0.home, device, tell)
    }

    fn keep_only(&self, devices: &[String]) {
        Engine::keep_only(&self.0.home, devices);
    }

    fn step(&self, step: Step) -> BoxFuture<'static, Outcome> {
        let name = json!(step)["do"].as_str().unwrap().to_string();
        let trouble = self.0.trouble.lock().unwrap().take_if(|(at, _)| *at == name).map(|(_, trouble)| trouble);
        self.0.steps.lock().unwrap().push(name);
        if self.has_ended() {
            return pending().boxed();
        }
        let this = self.clone();
        let does = move || Engine::step(&this.0.home, step);
        let ended = self.0.clone();
        let ends = move || ended.has_ended.store(true, SeqCst);
        match trouble {
            None => does(),
            Some(Trouble::Fails) => ready(Err(LOST.into())).boxed(),
            Some(Trouble::Unheard) => does().map(|_| Err(LOST.into())).boxed(),
            Some(Trouble::Ends) => {
                ends();
                pending().boxed()
            }
            Some(Trouble::EndsAfter) => async move {
                _ = does().await;
                ends();
                pending().await
            }
            .boxed(),
            Some(Trouble::Slow(time)) => async move {
                tokio::time::sleep(Duration::from_millis(time)).await;
                does().await
            }
            .boxed(),
        }
    }
}

type Saved<T> = Arc<Mutex<T>>;

fn save<T: Clone + Send + 'static>(to: &Saved<T>) -> Save<T> {
    let to = to.clone();
    Box::new(move |now| {
        *to.lock().unwrap() = now.clone();
        Ok(())
    })
}

fn read<T: Clone>(from: &Saved<T>) -> T {
    from.lock().unwrap().clone()
}

/// A computer with GucciBot, and what it remembers while that's closed.
struct Computer {
    world: World,
    name: &'static str,
    address: SocketAddr,
    running: Option<(Meddler, Host, Homes)>,
    host_file: Saved<HostFile>,
    host_secrets: Saved<HostSecrets>,
    homes_file: Saved<HomesFile>,
    homes_secrets: Saved<HomesSecrets>,
}

impl Computer {
    async fn new(world: World, name: &'static str) -> Self {
        let address = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
        let mut computer = Self {
            world,
            name,
            address,
            running: None,
            host_file: Saved::new(Mutex::new(HostFile { is_shared: true, ..Default::default() })),
            host_secrets: Arc::default(),
            homes_file: Arc::default(),
            homes_secrets: Arc::default(),
        };
        computer.open().await;
        computer
    }

    /// Starts GucciBot, again if it's running already.
    async fn open(&mut self) {
        self.close().await;
        self.world.open();
        let meddler = Meddler::new(self.world.bot().0.home.clone());
        let host = Host::start(HostSetup {
            engine: Arc::new(meddler.clone()),
            name: self.name.into(),
            relay: None,
            listen: Listen::At { address: self.address, told: vec![] },
            file: read(&self.host_file),
            secrets: read(&self.host_secrets),
            save_file: save(&self.host_file),
            save_secrets: save(&self.host_secrets),
        })
        .await;
        let homes = Homes::start(HomesSetup {
            name: self.name.into(),
            app: "test".into(),
            relay: None,
            host: Some(host.clone()),
            sound: None,
            file: read(&self.homes_file),
            secrets: read(&self.homes_secrets),
            save_file: save(&self.homes_file),
            save_secrets: save(&self.homes_secrets),
            tell: Box::new(|_| {}),
        });
        self.running = Some((meddler, host, homes));
    }

    async fn close(&mut self) {
        self.running = None;
        self.world.desk.bot = None;
        // The next one listens there too.
        let start = Instant::now();
        while TcpListener::bind(self.address).await.is_err() {
            assert!(start.elapsed() < Duration::from_secs(10), "it still listens");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn meddler(&self) -> &Meddler {
        &self.running.as_ref().unwrap().0
    }

    fn host(&self) -> &Host {
        &self.running.as_ref().unwrap().1
    }

    fn homes(&self) -> &Homes {
        &self.running.as_ref().unwrap().2
    }

    /// What this home is called on the other devices.
    fn id(&self) -> String {
        self.host().here().borrow().id.to_string()
    }

    fn goes_wrong(&self, step: &'static str, trouble: Trouble) {
        *self.meddler().0.trouble.lock().unwrap() = Some((step, trouble));
    }

    async fn join(&self, home: &Self) {
        let link = home.host().invite().await.unwrap().link;
        self.homes().command("join_home", json!({"code": link})).await.unwrap();
        self.world.until("joining", || self.homes().state()["joining"]["is"] == "joined").await;
        self.connected().await;
    }

    async fn connected(&self) {
        self.world.until("the link", || self.homes().state()["list"][0]["standing"]["is"] == "connected").await;
    }

    fn progress(&self) -> Value {
        self.homes().state()["moving"].clone()
    }

    fn saved(&self) -> Value {
        serde_json::from_str(&self.world.read("support/settings.json")).unwrap()
    }

    /// The bots that live here for good, by the id they have everywhere.
    fn own(&self) -> BTreeSet<String> {
        let saved = self.saved();
        let first = saved["moves"]["firstAs"][0].as_str().map_or_else(|| format!("first of {}", self.name), String::from);
        let ids = saved["bots"]["bots"].as_array().unwrap().iter().map(|bot| bot["id"].as_str().unwrap());
        ids.filter(|id| saved["livesOn"][id].is_null()).map(|id| if id == "first" { first.clone() } else { id.into() }).collect()
    }

    /// The chat with a bot, as the user reads it.
    async fn chat(&self, bot: &str) -> Vec<String> {
        open_chat(&self.world, bot).await;
        // It's looked up in T3 Code first, which can add to it.
        tokio::time::sleep(Duration::from_millis(300)).await;
        while self.world.view().earlier.is_some() {
            let lines = self.world.view().lines.len();
            self.world.act(Act::LoadEarlier { id: bot.into() });
            self.world.wait("the earlier ones", |view| view.lines.len() > lines || view.earlier.is_none()).await;
        }
        texts(&self.world.view()).into_iter().map(String::from).collect()
    }
}

async fn open_chat(world: &World, bot: &str) {
    let is_there = || {
        world.act(switch(bot));
        let view = world.view();
        view.roster.current().id == bot && view.can_submit()
    };
    // Nobody can go elsewhere while the bots start.
    world.until(bot, is_there).await;
}

fn edit(world: &World, change: impl FnOnce(&mut Value)) {
    let mut settings: Value = serde_json::from_str(&world.read("support/settings.json")).unwrap();
    change(&mut settings);
    // Otherwise the home would start with nothing.
    serde_json::from_value::<Roster>(settings["bots"].clone()).unwrap();
    write(world.folder.path().join("support/settings.json"), settings.to_string());
}

/// A home as it is right after its first start, on a computer with Claude Code but without T3 Code.
async fn fresh() -> World {
    let world = World::new(|_, _| done("T3 Code there.")).await;
    install(&world);
    for file in ["t3", "support/t3-code-sign-in.json"] {
        fs::remove_file(world.folder.path().join(file)).unwrap();
    }
    write(
        world.folder.path().join("support/settings.json"),
        json!({"bots": {"bots": [{"id": "first", "name": "GucciBot", "voice": "Harper"}], "currentId": "first"},
            "direct": {"runner": "claude"}})
        .to_string(),
    );
    world
}

/// A home with a Waffle of its own, and a first bot that somebody talks to.
async fn settled() -> World {
    let world = fresh().await;
    edit(&world, |settings| {
        settings["bots"]["bots"] = json!([
            {"id": "first", "name": "Overlord", "voice": "Harper", "job": "Rules the server"},
            {"id": "there", "name": "Waffle", "voice": "Harper", "color": 1},
        ]);
    });
    let notes = guccibot_core::notes::Notebook::in_folder(&world.folder.path().join("support/brain"));
    notes.save(None, "Likes order", &[], 1).unwrap();
    world
}

fn said(world: &World, thread: &str, count: Range<usize>) {
    let mut sent = world.threads.sent.lock().unwrap();
    sent.extend(count.map(|number| (thread.into(), format!("{thread} question {number}"))));
}

/// The bots of T3 Code, where Waffle has everything a bot can have.
async fn with_everything() -> World {
    let world = World::new(|_, message| done(&format!("Re: {message}"))).await;
    install(&world);
    install_gemini(&world);
    said(&world, "main", 0..3);
    said(&world, "paged", 0..80);
    let mut round = Round::new("Oven check", Source::Task("Check the oven".into()), 60, now_ms()).unwrap();
    round.access.folder = Some("/nowhere/bakery".into());
    edit(&world, |settings| {
        let waffle = json!({"thread": "paged", "job": "Bakes", "speed": 1.15, "shape": 3, "reasoning": "high", "group": "g",
            "computer": "workspaceOnly", "folders": ["/nowhere/recipes"], "rounds": [round],
            "archivedChats": [{"thread": "old", "title": "Old recipes"}],
            "rules": [{"id": "r", "text": "Never use salt", "isOn": true, "addedBy": {"type": "user"}, "addedAt": 5}]});
        settings["bots"]["bots"][1].as_object_mut().unwrap().extend(waffle.as_object().unwrap().clone());
        settings["bots"]["bots"][2]["group"] = "g".into();
        settings["bots"]["groups"] = json!([{"id": "g", "name": "Bakery", "isTeam": true}]);
        settings["skills"] =
            json!({"saved": {"baking": {"owner": "w", "body": "Bake it slowly."}}, "access": {"first": {"baking": true}}});
        settings["replies"] = json!({"w": {"2026-12-19": {"user": 3, "bots": 1}}});
    });
    let file = |name: &str| world.folder.path().join("support").join(name);
    write(file("icon-w.png"), &*support::image("a.png").data);
    let notes = guccibot_core::notes::Notebook::in_folder(&file("bots/w"));
    notes.save(Some("Tea"), "Likes tea", &["taste".into()], 7).unwrap();
    write(file("rounds/w.jsonl"), "{\"at\":\"2026-12-19T08:00:00Z\",\"name\":\"Round · Oven check\",\"text\":\"It is hot.\"}\n");
    let old = json!({"owner": "w", "thread": "old", "messages": [{"User": "purple teapot"}, {"Reply": "Noted."}], "note": null});
    write(world.setup().archive("w", "old"), old.to_string());
    world
}

fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// The computer that the bots move from and the one they move to, which it joined.
struct Two {
    old: Computer,
    new: Computer,
}

impl Two {
    async fn new(old: World, new: World) -> Self {
        let old = Computer::new(old, "Laptop").await;
        let new = Computer::new(new, "Server").await;
        for computer in [&old, &new] {
            computer.world.wait("the start", |view| matches!(view.phase, Phase::Ready)).await;
        }
        old.join(&new).await;
        Self { old, new }
    }

    /// In the first one the user talked with every kind of agent.
    async fn talked(new: World) -> Self {
        let two = Self::new(with_everything().await, new).await;
        for (runner, bot, text) in [
            (Runner::Claude, "first", "violet kite"),
            (Runner::Codex, "z", "green boat"),
            (Runner::Antigravity, "p", "silver bell"),
            (Runner::Claude, "first", "red train"),
        ] {
            run_with(&two.old.world, runner).await;
            open_chat(&two.old.world, bot).await;
            two.old.world.say(text).await;
        }
        two
    }

    async fn asks(&self, what: &str, from: &str, to: &str) -> Outcome {
        self.old.homes().command(what, json!({"from": from, "to": to})).await
    }

    async fn begins(&self) {
        self.asks("move_bots", "this", &self.new.id()).await.unwrap();
    }

    /// Nobody lives in both, whenever one looks. The home that they go to is looked at first.
    fn check(&self) {
        let (new, old) = (self.new.own(), self.old.own());
        assert!(new.is_disjoint(&old), "{new:?} {old:?}");
    }

    /// Waits until the move is over, and says how it ended.
    async fn ends(&self) -> Value {
        let start = Instant::now();
        loop {
            self.check();
            let now = self.old.progress();
            if ["done", "failed"].contains(&now["is"].as_str().unwrap_or_default()) {
                return now;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "still {now}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn moves(&self) -> Value {
        self.begins().await;
        let end = self.ends().await;
        assert_eq!(end["is"], "done", "{end}");
        end
    }
}

/// What the user can say about a bot, apart from what a computer keeps for itself.
fn about(computer: &Computer, id: &str) -> Value {
    let view = json!(computer.world.view());
    let mut bot = view["bots"].as_array().unwrap().iter().find(|bot| bot["id"] == id).unwrap().clone();
    for key in ["id", "livesOn", "thread", "attention"] {
        bot.as_object_mut().unwrap().remove(key);
    }
    bot
}

const ALL: [&str; 4] = ["first", "w", "z", "p"];

/// By what they are called there.
fn first_there(two: &Two) -> String {
    two.old.saved()["moves"]["firstAs"][0].as_str().unwrap().into()
}

fn ends(chat: &[String]) -> String {
    let end = &chat[chat.len().saturating_sub(4)..];
    format!("{} lines, {:?} … {end:?}", chat.len(), &chat[..chat.len().min(3)])
}

async fn everything_goes(new: World) -> Two {
    let two = Two::talked(new).await;
    let mut before = vec![];
    for bot in ALL {
        before.push((bot, two.old.chat(bot).await, about(&two.old, bot)));
    }
    let own = two.old.own();
    let end = two.moves().await;
    assert_eq!(end["missing"], json!(["/nowhere/bakery", "/nowhere/recipes"]));
    assert_eq!(two.old.homes().state()["current"], two.new.id(), "the window shows the new home");
    let first = first_there(&two);
    for (bot, chat, mut known) in before {
        let there = if bot == "first" { &first } else { bot };
        let chat_there = two.new.chat(there).await;
        assert!(chat.len() >= 2 && chat_there.ends_with(&chat), "{bot}\n{}\n{}", ends(&chat), ends(&chat_there));
        let mut now = about(&two.new, there);
        // While another agent runs the bots, only the end of a chat in T3 Code can be read.
        assert_eq!(chat_there.len(), if bot == "w" { 2 * 80 + 2 } else { chat.len() }, "{bot}");
        if bot == "w" {
            // Their names are told apart below.
            (known["name"], now["name"]) = (Value::Null, Value::Null);
        }
        assert_eq!(now, known, "{bot}");
        assert_eq!(two.old.chat(bot).await, chat, "the copy can still be read");
    }
    assert!(two.old.own().is_empty());
    assert!(own.iter().filter(|id| !id.starts_with("first")).all(|id| two.new.own().contains(id)));
    let livings = two.old.world.view().lives_on.clone();
    assert!(livings.len() == 4 && livings.values().all(|home| home == "Server"), "{livings:?}");
    two
}

#[tokio::test(flavor = "multi_thread")]
async fn every_kind_of_bot_moves_to_a_new_computer_and_goes_on_there() {
    let two = everything_goes(fresh().await).await;
    let first = first_there(&two);
    assert_eq!(names(&two.new.world.view()), ["GucciBot", "Waffle", "Zebra", "Pumpkin"], "the one nobody talked to gave way");
    assert!(two.new.world.view().roster.get("first").is_none());

    let file = |computer: &Computer, name: &str| fs::read(computer.world.folder.path().join("support").join(name)).ok();
    for name in ["icon-w.png", "bots/w/notes.json", "rounds/w.jsonl"] {
        assert!(file(&two.new, name).is_some() && file(&two.new, name) == file(&two.old, name), "{name}");
    }
    assert!(two.new.world.read(&relative(&two.new, "w")).contains("purple teapot"));
    let saved = two.new.saved();
    assert_eq!(saved["skills"]["saved"]["baking"], json!({"owner": "w", "body": "Bake it slowly."}));
    assert_eq!(saved["skills"]["access"][&first], json!({"baking": true}));
    assert_eq!(saved["replies"]["w"]["2026-12-19"], json!({"user": 3, "bots": 1}));

    // The bot hears of the old chat with the next message, whatever ran it.
    for (bot, known) in [(first.as_str(), ["main question 2", "violet kite", "red train"]), ("w", ["paged question 79"; 3])] {
        two.new.chat(bot).await;
        two.new.world.say("What did I ask before?").await;
        let said = two.new.world.read("claude.said");
        let asked = said.lines().rfind(|line| line.contains("What did I ask before?")).unwrap();
        assert!(known.iter().all(|known| asked.contains(known)), "{asked}");
    }
    let left = fs::read_dir(two.new.world.folder.path().join("support/moving")).unwrap().count();
    assert_eq!(left, 0, "nothing of the move is left over");
}

/// Where the archived chat of a bot is.
fn relative(computer: &Computer, bot: &str) -> String {
    let file = computer.world.setup().archive(bot, "old");
    file.strip_prefix(computer.world.folder.path()).unwrap().to_str().unwrap().into()
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_changes_for_the_bots_that_are_there_already() {
    let new = settled().await;
    let before: Value = serde_json::from_str(&new.read("support/settings.json")).unwrap();
    let two = everything_goes(new).await;
    assert_eq!(names(&two.new.world.view()), ["Overlord", "Waffle", "GucciBot", "Waffle 2", "Zebra", "Pumpkin"]);
    let after = two.new.saved();
    for at in 0..2 {
        for (key, value) in before["bots"]["bots"][at].as_object().unwrap() {
            assert_eq!(after["bots"]["bots"][at][key], *value, "{key}");
        }
    }
    assert!(two.new.world.read("support/brain/notes.json").contains("Likes order"));
}

// MARK: What goes wrong

/// The usual four bots, two of which have a chat in T3 Code.
async fn with_two_chats() -> World {
    let world = World::new(|_, message| done(&format!("Re: {message}"))).await;
    said(&world, "main", 0..3);
    edit(&world, |settings| settings["bots"]["bots"][1]["thread"] = "waffle".into());
    said(&world, "waffle", 0..2);
    world
}

impl Two {
    /// Waits until it's over, and starts whichever GucciBot ended meanwhile.
    async fn ends_with_restarts(&mut self) -> bool {
        self.begins().await;
        let start = Instant::now();
        loop {
            self.check();
            for computer in [&mut self.old, &mut self.new] {
                if computer.meddler().has_ended() {
                    computer.open().await;
                }
            }
            // Nothing is left to say when it ended before anything was certain.
            let now = self.old.progress();
            if now.is_null() || ["done", "failed"].contains(&now["is"].as_str().unwrap()) {
                return now["is"] == "done";
            }
            assert!(start.elapsed() < Duration::from_secs(60), "still {now}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// All four bots live in this home and in no other, and the user can go on talking to them.
    async fn all_live_in(&self, home: &Computer, waffle: &str) {
        self.check();
        let (old, new) = (self.old.own(), self.new.own());
        let (theirs, others) = if home.name == self.old.name { (old, new) } else { (new, old) };
        assert!(theirs.len() == 4 && others.iter().all(|id| id == "first of Server"), "{theirs:?} {others:?}");
        let chat = home.chat(waffle).await;
        assert!(chat.starts_with(&["waffle question 0".into(), "Re: waffle question 0".into()]), "{chat:?}");
        home.world.say("Are you there?").await;
        assert!(last(&home.world.view()).contains(if home.name == self.old.name {
            "Re: Are you there?"
        } else {
            "Claude here."
        }));
    }
}

/// It goes wrong once, and the user tries again if the bots didn't move.
async fn goes_wrong(is_new: bool, step: &'static str, trouble: Trouble) {
    let mut two = Two::new(with_two_chats().await, fresh().await).await;
    (if is_new { &two.new } else { &two.old }).goes_wrong(step, trouble);
    let has_moved = two.ends_with_restarts().await;
    println!("{step} {trouble:?}: {}", if has_moved { "moved" } else { "not moved" });
    let hit = (if is_new { &two.new } else { &two.old }).meddler().0.trouble.lock().unwrap().is_none();
    assert!(hit, "{step} was never asked for");
    if !has_moved {
        two.all_live_in(&two.old, "w").await;
        two.old.connected().await;
        two.moves().await;
    }
    two.all_live_in(&two.new, "w").await;
}

/// Every way to go wrong, some at once as they mostly wait.
async fn goes_wrong_in(is_new: bool, steps: &[&'static str]) {
    let all = [Trouble::Fails, Trouble::Unheard, Trouble::Ends, Trouble::EndsAfter];
    let all = steps.iter().flat_map(|step| all.map(|trouble| goes_wrong(is_new, step, trouble).boxed_local()));
    futures_util::stream::iter(all).buffer_unordered(4).collect::<Vec<_>>().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_when_it_goes_wrong_before_the_bots_leave() {
    goes_wrong_in(false, &["pack", "read"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_when_it_goes_wrong_while_the_bots_leave() {
    goes_wrong_in(false, &["leave", "hasLeft", "end"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_when_it_goes_wrong_before_the_new_home_has_everything() {
    goes_wrong_in(true, &["write", "save"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_when_it_goes_wrong_while_the_bots_arrive() {
    goes_wrong_in(true, &["open", "end"]).await;
}
