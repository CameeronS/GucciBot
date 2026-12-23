//! How the commands talk to the running server: a line of JSON each way, over a socket in GucciBot's folder.

use std::{
    fs::{self, Permissions},
    io::{self, BufRead, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener as Listener, UnixStream as Stream},
    },
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use guccibot_core::{
    direct::{claude::Claude, codex::Codex, search_path},
    place,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    time::{sleep, timeout},
};

use crate::{
    engine::{self, Engine},
    link::{Device, Devices, Invite},
};

const OTHER_VERSION: &str = "The running home is another version than this command. Start it again.";
/// The longest question there is. Only a name in it can be long.
const LONGEST: u64 = 4_096;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ask {
    Status,
    Invite,
    Devices,
    /// By its id or name.
    Remove(String),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    Status(Status),
    Invite(Invite),
    Devices(Vec<Device>),
    Removed(Device),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub version: String,
    pub process: u32,
    pub since: Timestamp,
    pub bots: Vec<String>,
    pub doing: String,
    pub agents: Vec<Agent>,
    /// Of the bots, or why nobody can tell. The same for the devices.
    pub secrets: Result<usize, String>,
    pub devices: Result<usize, String>,
    /// Why devices can't get here from everywhere.
    pub reach: Option<String>,
    pub folder: PathBuf,
}

/// A program that can run the bots.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub name: String,
    pub is_there: bool,
}

/// What the running server answers from.
pub struct Desk {
    pub engine: Arc<Engine>,
    pub devices: Arc<dyn Devices>,
    pub since: Timestamp,
}

fn path() -> PathBuf {
    place::support().join("server.sock")
}

// MARK: The server's end

/// Nobody else may be listening there. `run` sees to that, so a socket that's there is an old one.
pub fn listen() -> io::Result<UnixListener> {
    let path = path();
    _ = fs::remove_file(&path);
    let listener = Listener::bind(&path)?;
    // Its folder is closed to others as well, so nobody was faster.
    fs::set_permissions(&path, Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    UnixListener::from_std(listener)
}

/// So nothing is left to knock on. After a crash the next `listen` does it.
pub fn close() {
    _ = fs::remove_file(path());
}

pub async fn serve(listener: UnixListener, desk: Desk) {
    let desk = Arc::new(desk);
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let desk = desk.clone();
                tokio::spawn(async move { _ = respond(stream, &desk).await });
            }
            Err(error) => {
                log::warn!("A command couldn't get through: {error}");
                sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn respond(mut stream: UnixStream, desk: &Desk) -> io::Result<()> {
    let mut line = String::new();
    let (read, mut write) = stream.split();
    timeout(Duration::from_secs(5), BufReader::new(read.take(LONGEST)).read_line(&mut line)).await??;
    let answer = match serde_json::from_str(&line) {
        Ok(ask) => desk.answer(ask).await,
        Err(_) => Err(OTHER_VERSION.into()),
    };
    let mut answer = serde_json::to_vec(&answer)?;
    answer.push(b'\n');
    write.write_all(&answer).await
}

impl Desk {
    async fn answer(&self, ask: Ask) -> Result<Answer, String> {
        Ok(match ask {
            Ask::Status => Answer::Status(self.status().await),
            Ask::Invite => Answer::Invite(self.devices.invite().await?),
            Ask::Devices => Answer::Devices(self.devices.list().await?),
            Ask::Remove(which) => Answer::Removed(remove(&*self.devices, &which).await?),
        })
    }

    async fn status(&self) -> Status {
        let (bots, doing) = self.engine.status().await;
        Status {
            version: env!("GUCCIBOT_VERSION").into(),
            process: std::process::id(),
            since: self.since,
            bots,
            doing,
            agents: agents().await,
            secrets: engine::secrets(),
            devices: self.devices.list().await.map(|all| all.len()),
            reach: self.devices.problem(),
            folder: place::support(),
        }
    }
}

/// Which of the programs that can run the bots are on this computer, as the bots find them.
pub async fn agents() -> Vec<Agent> {
    let path = search_path().await;
    let found = [("Claude Code", Claude::new(None, path.clone()).is_ok()), ("Codex", Codex::new(None, path).is_ok())];
    found.map(|(name, is_there)| Agent { name: name.into(), is_there }).into()
}

async fn remove(devices: &dyn Devices, which: &str) -> Result<Device, String> {
    let mut all = devices.list().await?;
    all.retain(|it| it.id == which || it.name.to_lowercase() == which.to_lowercase());
    match all.len() {
        0 => Err(format!("There's no device called {which}. See them with: guccibot-server devices")),
        1 => {
            let device = all.remove(0);
            devices.remove(device.id.clone()).await?;
            Ok(device)
        }
        _ => {
            let ids: Vec<_> = all.iter().map(|it| it.id.as_str()).collect();
            Err(format!("Several devices are called {which}. Give one of these instead: {}", ids.join(", ")))
        }
    }
}

// MARK: The commands' end

/// Asks the running server. None when there isn't one.
pub fn ask(ask: &Ask) -> Option<Result<Answer, String>> {
    let stream = Stream::connect(path()).ok()?;
    Some(ask_over(stream, ask).unwrap_or_else(|error| Err(format!("GucciBot's home didn't answer: {error}"))))
}

fn ask_over(mut stream: Stream, ask: &Ask) -> io::Result<Result<Answer, String>> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut line = serde_json::to_vec(ask)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    let mut answer = String::new();
    io::BufReader::new(stream).read_line(&mut answer)?;
    Ok(serde_json::from_str(&answer).unwrap_or_else(|_| Err(OTHER_VERSION.into())))
}

/// The server's `status`, or none when it doesn't run.
pub fn status() -> Option<Result<Status, String>> {
    Some(ask(&Ask::Status)?.and_then(|answer| match answer {
        Answer::Status(status) => Ok(status),
        _ => Err(OTHER_VERSION.into()),
    }))
}

/// Whether this process runs the program in `file` as it's there now, rather than one it has taken the place of.
pub fn runs(process: u32, file: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let which = |path: &Path| fs::metadata(path).map(|it| (it.dev(), it.ino())).ok();
    which(&PathBuf::from(format!("/proc/{process}/exe"))).is_some_and(|running| Some(running) == which(file))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use futures_util::{
        FutureExt,
        future::{BoxFuture, ready},
    };

    use super::*;

    struct Joined(Mutex<Vec<Device>>);

    impl Devices for Joined {
        fn invite(&self) -> BoxFuture<'_, Result<Invite, String>> {
            unreachable!()
        }

        fn list(&self) -> BoxFuture<'_, Result<Vec<Device>, String>> {
            ready(Ok(self.0.lock().unwrap().clone())).boxed()
        }

        fn remove(&self, id: String) -> BoxFuture<'_, Result<(), String>> {
            self.0.lock().unwrap().retain(|it| it.id != id);
            ready(Ok(())).boxed()
        }

        fn problem(&self) -> Option<String> {
            None
        }
    }

    #[tokio::test]
    async fn a_device_is_removed_by_its_name_or_by_its_id_when_two_have_the_same() {
        let device = |id: &str, name: &str| Device {
            id: id.into(),
            name: name.into(),
            platform: "windows".into(),
            is_on: false,
            last_seen: None,
        };
        let devices = Joined(Mutex::new(vec![device("a1", "Laptop"), device("b2", "Laptop"), device("c3", "Mac mini")]));
        assert_eq!(remove(&devices, "mac mini").await.unwrap().id, "c3");
        let unclear = remove(&devices, "Laptop").await.unwrap_err();
        assert!(unclear.contains("a1, b2"), "{unclear}");
        assert_eq!(remove(&devices, "b2").await.unwrap().id, "b2");
        assert!(remove(&devices, "Mac mini").await.unwrap_err().contains("no device called Mac mini"));
        assert_eq!(devices.0.lock().unwrap().len(), 1);
    }
}
