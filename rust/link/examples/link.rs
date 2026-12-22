//! A home and a device to try the link with. Everything in one go, without a relay:
//!
//! ```sh
//! cargo run -p guccibot-link --example link
//! ```
//!
//! Or on two computers in one network, or anywhere with a relay (`cd relay && npm run dev` runs one here):
//!
//! ```sh
//! cargo run -p guccibot-link --example link -- home [--relay http://localhost:8787]
//! cargo run -p guccibot-link --example link -- device 'the code or the link' [--relay http://localhost:8787]
//! ```
//!
//! Each line typed at the device goes to the home, which sends it back in capitals. `/wake` and `/quit` do what they say.
//! At the home, `/code` shows a new code and `/remove` removes every device. Nothing is saved, so each start is a new one.

use std::error::Error;

use guccibot_link::{
    Device, Frame, Home, HomeRecord, HomeSetup, Keys, Link, Listen, Me, Platform, Relay, Standing, Ticket, join,
};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader, stdin};

type Done = Result<(), Box<dyn Error>>;

#[tokio::main]
async fn main() -> Done {
    let mut words: Vec<String> = std::env::args().skip(1).collect();
    let relay = words.iter().position(|word| word == "--relay").map(|at| words.drain(at..).nth(1).unwrap_or_default());
    let relay: Option<Relay> = relay.map(|relay| relay.parse()).transpose()?.or_else(Relay::standard);
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => both(relay).await,
        ["home"] => home(relay).await,
        ["device", code] => device(&code.parse()?, relay).await,
        _ => Err("Say home, device and a code, or nothing.".into()),
    }
}

async fn start_home(relay: Option<Relay>) -> Home {
    let setup = HomeSetup {
        keys: Keys::new(),
        name: "The example's home".into(),
        record: HomeRecord::default(),
        relay,
        listen: Listen::Network,
        save: Box::new(|record| {
            println!("home:   to save: {} device(s), port {:?}", record.devices.len(), record.port);
            Ok(())
        }),
    };
    let home = Home::start(setup).await;
    let links = home.clone();
    tokio::spawn(async move {
        while let Some(link) = links.next().await {
            println!("home:   a device connected: {} {:?}", link.who(), link.route());
            tokio::spawn(shout_back(link));
        }
    });
    home
}

async fn shout_back(link: Link) {
    while let Some(frame) = link.receive().await {
        println!("home:   got {frame:?}");
        if let Frame::Json(Value::String(text)) = frame {
            let _ = link.send(Frame::Json(text.to_uppercase().into())).await;
        }
    }
    println!("home:   the link ended");
}

async fn start_device(ticket: &Ticket, relay: Option<Relay>) -> Result<Device, Box<dyn Error>> {
    let (keys, me) = (Keys::new(), Me { name: "The example's device".into(), platform: Platform::here() });
    let known = join(&keys, &me, ticket, relay.as_ref()).await?;
    println!("device: joined {} at {:?}, relay {:?}", known.card.name, known.card.addresses, known.card.relay);
    let device = Device::start(keys, me, known, |home| {
        println!("device: to save: {:?}", home.card);
        Ok(())
    });
    let mut standing = device.standing();
    tokio::spawn(async move {
        while standing.changed().await.is_ok() {
            println!("device: {}", serde_json::to_string(&*standing.borrow_and_update()).unwrap());
        }
    });
    Ok(device)
}

async fn both(relay: Option<Relay>) -> Done {
    let home = start_home(relay.clone()).await;
    let invite = home.invite().await?;
    println!("home:   the code is {}, and the link in its QR code {}", invite.code, invite.link);
    let device = start_device(&invite.link.parse()?, relay).await?;
    let link = device.next().await.ok_or("no link")?;
    link.send(Frame::Json("hello from the device".into())).await?;
    println!("device: got {:?}", link.receive().await);
    let id = home.here().borrow().devices[0].device.id;
    home.remove(&id)?;
    println!("home:   removed the device");
    println!("device: got {:?}", link.receive().await);
    device.standing().wait_for(|standing| matches!(standing, Standing::Refused { .. })).await?;
    Ok(())
}

async fn home(relay: Option<Relay>) -> Done {
    let home = start_home(relay).await;
    let mut lines = BufReader::new(stdin()).lines();
    loop {
        let invite = home.invite().await?;
        println!("home:   the code is {}, until {}\nhome:   or {}", invite.code, invite.until, invite.link);
        loop {
            match lines.next_line().await?.as_deref() {
                Some("/code") => break,
                Some("/remove") => {
                    let devices = home.here().borrow().devices.clone();
                    devices.iter().try_for_each(|seen| home.remove(&seen.device.id))?;
                }
                Some("/quit") | None => return Ok(()),
                Some(_) => println!("home:   /code, /remove or /quit"),
            }
        }
    }
}

async fn device(ticket: &Ticket, relay: Option<Relay>) -> Done {
    let device = start_device(ticket, relay).await?;
    let mut lines = BufReader::new(stdin()).lines();
    while let Some(link) = device.next().await {
        loop {
            tokio::select! {
                frame = link.receive() => match frame {
                    Some(frame) => println!("device: got {frame:?}"),
                    None => break,
                },
                line = lines.next_line() => match line?.as_deref() {
                    Some("/wake") => device.wake(),
                    Some("/quit") | None => return Ok(()),
                    Some(line) => link.send(Frame::Json(line.into())).await?,
                },
            }
        }
    }
    println!("device: the home removed this device");
    Ok(())
}
