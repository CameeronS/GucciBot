//! Carries a link's frames to and from the one task that thinks about them.

use std::future::pending;

use guccibot_link::{Frame, Link, MOST_IN_A_FRAME, Packed, Route};
use log::warn;
use serde::Serialize;
use tokio::sync::mpsc;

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
    out: mpsc::UnboundedSender<Packed>,
}

impl Line {
    /// Never waits, so whoever sends can go on receiving. They see to it that not too much piles up.
    pub fn send(&self, frame: Packed) {
        let _ = self.out.send(frame);
    }

    /// The same for what's never too big for a frame.
    pub fn say(&self, word: &impl Serialize) {
        match Packed::json(word) {
            Ok(frame) => self.send(frame),
            Err(error) => warn!("Something wasn't sent: {error}"),
        }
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
async fn send_all(link: &Link, mut to_send: mpsc::UnboundedReceiver<Packed>) {
    while let Some(frame) = to_send.recv().await {
        if link.send_packed(frame).await.is_err() {
            break;
        }
    }
    pending().await
}
