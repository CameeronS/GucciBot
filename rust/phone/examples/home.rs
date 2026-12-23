//! A home with made-up bots, to try the phone app against: `cargo run -p guccibot-phone --example home -- FOLDER PORT`. It's
//! the real `Host`, so joining, the link and the views are as they'd be, and only the bots' engine isn't. It keeps its keys
//! and chats in FOLDER, so it can end and start again as the same home. With `GUCCIBOT_RELAY` it can also be joined by
//! typing the code.
//!
//! A phone in Android's emulator finds this computer at another address, which goes last: `10.0.2.2`.
//!
//! It takes a word per line: `invite` prints a code and a link, and `ask` has a bot want something from the user. What a
//! device does is printed too. It ends with its input.

use std::{
    collections::HashMap,
    fs,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::{
    FutureExt,
    future::{BoxFuture, ready},
};
use guccibot_homes::{link::Listen, *};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader, stdin};

#[tokio::main]
async fn main() {
    let mut given = std::env::args().skip(1);
    let folder = PathBuf::from(given.next().expect("the folder to keep it in"));
    let port: u16 = given.next().expect("the port to listen at").parse().expect("a port");
    let told = given.next().map_or(IpAddr::from([127, 0, 0, 1]), |address| address.parse().expect("an address"));
    fs::create_dir_all(folder.join("pictures")).unwrap();
    let bots = Bots(Arc::new(Known { all: Mutex::new(All::read(&folder)), folder: folder.clone() }));
    let secrets: HostSecrets = read(&folder, "secrets").unwrap_or_default();
    save(&folder, "secrets")(&secrets).unwrap();
    let address = ([127, 0, 0, 1], port).into();
    let host = Host::start(HostSetup {
        engine: Arc::new(bots.clone()),
        name: "Mac mini".into(),
        relay: std::env::var("GUCCIBOT_RELAY").ok().map(|relay| relay.parse().expect("the address of a relay")),
        listen: Listen::At { address, told: vec![SocketAddr::new(told, port)] },
        file: read(&folder, "home").unwrap_or(HostFile { is_shared: true, ..Default::default() }),
        secrets,
        save_file: save(&folder, "home"),
        save_secrets: save(&folder, "secrets"),
    })
    .await;
    println!("ready");
    let mut words = BufReader::new(stdin()).lines();
    while let Ok(Some(word)) = words.next_line().await {
        match word.as_str() {
            "invite" => match host.invite().await {
                Ok(invite) => println!("invite {} {}", invite.code, invite.link),
                Err(why) => println!("no invite: {why}"),
            },
            "ask" => bots.want(1, "question"),
            _ => println!("what is {word}?"),
        }
    }
}

fn read<T: DeserializeOwned>(folder: &std::path::Path, name: &str) -> Option<T> {
    serde_json::from_slice(&fs::read(folder.join(format!("{name}.json"))).ok()?).ok()
}

fn save<T: Serialize>(folder: &std::path::Path, name: &str) -> Save<T> {
    let path = folder.join(format!("{name}.json"));
    Box::new(move |what| fs::write(&path, serde_json::to_vec(what).unwrap()).map_err(|error| error.to_string()))
}

// MARK: Bots

#[derive(Clone)]
struct Bots(Arc<Known>);

struct Known {
    all: Mutex<All>,
    folder: PathBuf,
}

struct All {
    /// What every device sees, except for the chat.
    view: Value,
    /// By bot.
    chats: HashMap<String, Vec<Value>>,
    /// What only one device sees: its draft and which chat it has open.
    seats: HashMap<String, Value>,
    tells: HashMap<String, Tell>,
    looking: HashMap<String, bool>,
}

impl All {
    fn read(folder: &std::path::Path) -> Self {
        let mut view: Value = serde_json::from_str(include_str!("../../app/look/two-bots.json")).unwrap();
        let first = view["current"].as_str().unwrap().to_string();
        let chats = read(folder, "chats").unwrap_or_else(|| {
            let lines = view["lines"].as_array().unwrap()[..2].to_vec();
            HashMap::from([(first, lines)])
        });
        view["bots"][0]["icon"] = json!(1);
        Self { view, chats, seats: HashMap::new(), tells: HashMap::new(), looking: HashMap::new() }
    }

    fn view(&self, device: &str) -> Value {
        let mut view = self.view.clone();
        let seat = &self.seats[device];
        let current = seat["current"].as_str().unwrap();
        view["lines"] = json!(self.chats.get(current).cloned().unwrap_or_default());
        view["current"] = json!(current);
        view["draft"] = seat["draft"].clone();
        view
    }

    fn say(&mut self, bot: &str, who: &str, text: &str, images: Value) {
        let chat = self.chats.entry(bot.into()).or_default();
        let count = images.as_array().map_or(0, Vec::len);
        chat.push(json!({
            "createdAt": "2026-01-01T10:16:00Z", "id": chat.len() + 1, "kind": {"type": who}, "text": text, "images": images, "imageCount": count,
        }));
    }
}

impl Bots {
    fn change(&self, change: impl FnOnce(&mut All)) {
        let mut all = self.0.all.lock().unwrap();
        change(&mut all);
        fs::write(self.0.folder.join("chats.json"), serde_json::to_vec(&all.chats).unwrap()).unwrap();
        let tells: Vec<Tell> = all.tells.values().cloned().collect();
        drop(all);
        tells.iter().for_each(|tell| tell(Change::View));
    }

    /// A bot has something for the user, and those who look elsewhere hear of it.
    fn want(&self, bot: usize, what: &str) {
        self.change(|all| all.view["bots"][bot]["attention"] = json!(what));
        let all = self.0.all.lock().unwrap();
        let away = all.tells.iter().filter(|(device, _)| !all.looking.get(*device).copied().unwrap_or_default());
        away.for_each(|(_, tell)| tell(Change::Alert));
    }

    async fn reply(self, bot: String, text: String) {
        tokio::time::sleep(Duration::from_millis(900)).await;
        self.change(|all| {
            all.view["phase"] = json!({"is": "ready"});
            all.view["status"] = json!("Hold Ctrl+Alt+Space to talk");
            all.say(&bot, "reply", &text, json!([]));
        });
    }
}

impl Engine for Bots {
    fn sit(&self, device: &str, tell: Tell) -> Box<dyn Seat> {
        let mut all = self.0.all.lock().unwrap();
        let fresh = json!({"current": all.view["current"], "draft": all.view["draft"]});
        all.seats.entry(device.into()).or_insert(fresh);
        all.tells.insert(device.into(), tell);
        Box::new(Sitting { bots: self.clone(), device: device.into() })
    }
}

struct Sitting {
    bots: Bots,
    device: String,
}

impl Drop for Sitting {
    fn drop(&mut self) {
        self.bots.0.all.lock().unwrap().tells.remove(&self.device);
    }
}

impl Seat for Sitting {
    fn view(&self) -> Value {
        self.bots.0.all.lock().unwrap().view(&self.device)
    }

    fn act(&self, act: Value) -> Outcome<()> {
        println!("did {act}");
        let mut answer = None;
        self.bots.change(|all| {
            let what = act["do"].as_str().unwrap_or_default();
            if what == "look" {
                all.looking.insert(self.device.clone(), act["on"] == true);
            }
            let empty = all.view["draft"].clone();
            let seat = all.seats.get_mut(&self.device).unwrap();
            match what {
                "type" => seat["draft"]["text"] = act["text"].clone(),
                "switchTo" => {
                    seat["current"] = act["id"].clone();
                    let bots = all.view["bots"].as_array_mut().unwrap();
                    bots.iter_mut().filter(|bot| bot["id"] == act["id"]).for_each(|bot| bot["attention"] = Value::Null);
                }
                "removeImage" => {
                    let images = seat["draft"]["images"].as_array_mut().unwrap();
                    images.retain(|image| image["id"] != act["id"]);
                }
                "submit" => {
                    let revision = seat["draft"]["revision"].as_u64().unwrap() + 1;
                    let draft = std::mem::replace(&mut seat["draft"], empty);
                    seat["draft"]["revision"] = json!(revision);
                    let bot = seat["current"].as_str().unwrap().to_string();
                    let count = draft["images"].as_array().unwrap().len();
                    all.say(&bot, "user", draft["text"].as_str().unwrap(), draft["images"].clone());
                    all.view["phase"] = json!({"is": "thinking"});
                    all.view["status"] = json!("Thinking…");
                    let words = if count > 0 {
                        "That’s a nice picture. I put it with the others."
                    } else {
                        "On it. I’ll write here once the tests are through."
                    };
                    answer = Some((bot, words.to_string()));
                }
                _ => {}
            }
        });
        if let Some((bot, text)) = answer {
            tokio::spawn(self.bots.clone().reply(bot, text));
        }
        Ok(())
    }

    fn ask(&self, what: &str, _: Value) -> BoxFuture<'static, Outcome> {
        let nothing = match what {
            "skill_connections" => json!({"private": [], "owned": [], "enabled": []}),
            _ => json!([]),
        };
        ready(Ok(nothing)).boxed()
    }

    fn bytes(&self, what: &str, id: &str) -> Option<Picture> {
        println!("showed {what}");
        let data = match what {
            "icon" => include_bytes!("../icons/icon.png").to_vec(),
            _ => fs::read(self.bots.0.folder.join("pictures").join(id)).ok()?,
        };
        let kind = if data.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" };
        Some(Picture { kind: kind.into(), data: data.into() })
    }

    fn take(&self, what: &str, with: Value, file: File) -> BoxFuture<'static, Outcome> {
        println!("took {what} {with} {} {}", file.name, file.data.len());
        let id = uuid::Uuid::new_v4().to_string();
        fs::write(self.bots.0.folder.join("pictures").join(&id), &file.data).unwrap();
        self.bots.change(|all| {
            let images = &mut all.seats.get_mut(&self.device).unwrap()["draft"]["images"];
            images.as_array_mut().unwrap().push(json!({"id": id, "name": file.name}));
        });
        ready(Ok(Value::Null)).boxed()
    }
}
