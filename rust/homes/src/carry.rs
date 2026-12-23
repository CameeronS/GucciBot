//! Carries a link's frames to and from the one task that thinks about them.

use std::{future::pending, sync::Arc};

use guccibot_link::{Error, Frame, Link, MOST_IN_A_FRAME, Route};
use log::warn;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::say;

/// The most bytes a picture or a file can have, with room for its name.
pub const MOST_BYTES: usize = MOST_IN_A_FRAME - 1024 * 1024;
/// How many frames may wait to be looked at. The other side sends no more after that.
pub const WAITING: usize = 8;

/// A frame, with the number of the link it came on. Nothing when that link is over.
pub type Arrived = (u64, Option<Frame>);

/// The way out of a link. What came before still arrives after this is dropped.
pub struct Line {
    pub number: u64,
    pub route: Route,
    out: mpsc::UnboundedSender<Out>,
}

enum Out {
    Json(Value),
    Bytes { id: u64, what: String, data: Arc<[u8]> },
}

impl Line {
    /// Never waits, so whoever sends can go on receiving. They see to it that not too much piles up.
    pub fn say(&self, word: &impl Serialize) {
        let _ = self.out.send(Out::Json(serde_json::to_value(word).expect("it's plain JSON")));
    }

    pub fn give(&self, id: u64, what: String, data: Arc<[u8]>) {
        let _ = self.out.send(Out::Bytes { id, what, data });
    }
}

/// Takes over the link. `arrived` gets each of its frames, and is told when it's over.
pub fn carry(link: Link, number: u64, arrived: mpsc::Sender<Arrived>) -> Line {
    let (out, to_send) = mpsc::unbounded_channel();
    let route = link.route();
    tokio::spawn(async move {
        let receive = async {
            while let Some(frame) = link.receive().await {
                if arrived.send((number, Some(frame))).await.is_err() {
                    return;
                }
            }
        };
        tokio::select! {
            () = receive => {}
            () = send_all(&link, to_send) => {}
        }
        drop(link);
        let _ = arrived.send((number, None)).await;
    });
    Line { number, route, out }
}

/// Ends only with the link, as there may be more to receive.
async fn send_all(link: &Link, mut to_send: mpsc::UnboundedReceiver<Out>) {
    while let Some(out) = to_send.recv().await {
        let (frame, id) = match out {
            Out::Json(word) => {
                let id = word["answer"]["id"].as_u64();
                (Frame::Json(word), id)
            }
            Out::Bytes { id, what, data } => (Frame::Bytes { id, what, data: data.to_vec() }, Some(id)),
        };
        match link.send(frame).await {
            Err(Error::TooBig) => {
                warn!("Something was too big to send");
                if let Some(id) = id {
                    let _ = link.send(Frame::Json(json!({"answer": {"id": id, "problem": say::TOO_BIG}}))).await;
                }
            }
            Err(_) => break,
            Ok(()) => {}
        }
    }
    pending().await
}
