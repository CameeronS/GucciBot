//! Carries a link's frames to and from the one task that thinks about them.

use std::future::pending;

use guccibot_link::{Frame, Link, MOST_IN_A_FRAME, Packed, Route};
use log::warn;
use serde::Serialize;
use tokio::sync::{mpsc, watch};

/// The most bytes a picture or a file can have, with room for its name.
pub const MOST_BYTES: usize = MOST_IN_A_FRAME - 1024 * 1024;
/// So much of what a device asked for may be going on, in bytes. A device has no more on its way, and a home does no more.
pub const MOST_OPEN: usize = 3 * MOST_IN_A_FRAME;
/// How many frames may wait to be looked at. The other side sends no more after that.
pub const WAITING: usize = 1;
/// So many bytes may wait for a link to take them. It's more than [`MOST_OPEN`], for what's said besides.
const MOST_WAITING: usize = 5 * MOST_IN_A_FRAME;
/// A line with more than this is busy. There's room left for the answers to what arrived before that, and for what can't
/// wait.
const BUSY: usize = 2 * MOST_IN_A_FRAME;
/// Stands for a line that was hung up.
const GONE: usize = usize::MAX;

/// A frame, with the number of the link it came on. Nothing when that link is over.
pub type Arrived = (u64, Option<Frame>);

/// The way out of a link. What came before still arrives after this is dropped.
pub struct Line {
    pub number: u64,
    pub route: Route,
    out: mpsc::UnboundedSender<Packed>,
    /// How many bytes wait. Nothing does once the link is over.
    waiting: watch::Sender<usize>,
}

impl Line {
    /// Never waits, so whoever sends can go on receiving. When no more fits, the other side has taken nothing for long.
    /// The link then ends, as nothing may be missing in the middle. The next one begins with how things are by then.
    pub fn send(&self, frame: Packed) {
        let size = frame.size();
        let fits = self.waiting.send_if_modified(|waiting| {
            let fits = waiting.saturating_add(size) <= MOST_WAITING;
            *waiting += if fits { size } else { 0 };
            fits
        });
        if !fits {
            warn!("The other side takes too little of what it's sent");
            self.hang_up();
        } else if self.out.send(frame).is_err() {
            self.waiting.send_replace(0);
        }
    }

    /// The same for what's never too big for a frame.
    pub fn say(&self, word: &impl Serialize) {
        match Packed::json(word) {
            Ok(frame) => self.send(frame),
            Err(error) => warn!("Something wasn't sent: {error}"),
        }
    }

    /// Ends the link at once, with what waits.
    pub fn hang_up(&self) {
        if !self.out.is_closed() {
            self.waiting.send_replace(GONE);
        }
    }

    /// While the line is busy, waits until it isn't any more. Whoever can send later does so then.
    pub fn until_free(&self) -> Option<impl Future<Output = ()> + use<>> {
        let is_busy = *self.waiting.borrow() > BUSY;
        is_busy.then(|| free(self.waiting.subscribe()))
    }
}

async fn free(mut waiting: watch::Receiver<usize>) {
    _ = waiting.wait_for(|waiting| *waiting <= BUSY).await;
}

/// When the other side is heard.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hearing {
    Always,
    /// Not while the line is busy, as the answers to what it asks for would pile up. Only one of the two sides may do this,
    /// or each could wait for the other.
    WhenFree,
}

/// Takes over the link. `arrived` gets each of its frames, and is told when it's over.
pub fn carry(link: Link, number: u64, hearing: Hearing, arrived: mpsc::Sender<Arrived>) -> Line {
    let (out, to_send) = mpsc::unbounded_channel();
    let (route, waiting) = (link.route(), watch::Sender::new(0));
    let line = Line { number, route, out, waiting: waiting.clone() };
    tokio::spawn(async move {
        let mut hung_up = waiting.subscribe();
        let receive = async {
            while let Some(frame) = link.receive().await {
                if hearing == Hearing::WhenFree {
                    free(waiting.subscribe()).await;
                }
                if arrived.send((number, Some(frame))).await.is_err() {
                    return;
                }
            }
        };
        tokio::select! {
            () = receive => {}
            () = send_all(&link, to_send, &waiting) => {}
            _ = hung_up.wait_for(|waiting| *waiting == GONE) => link.break_off(),
        }
        drop(link);
        waiting.send_replace(0);
        let _ = arrived.send((number, None)).await;
    });
    line
}

/// Ends only with the link, as there may be more to receive.
async fn send_all(link: &Link, mut to_send: mpsc::UnboundedReceiver<Packed>, waiting: &watch::Sender<usize>) {
    while let Some(frame) = to_send.recv().await {
        let size = frame.size();
        if link.send_packed(frame).await.is_err() {
            // Nothing waits for a link that's over. Whoever waits until the line is free would never hear the end of it.
            drop(to_send);
            waiting.send_replace(0);
            break;
        }
        waiting.send_modify(|waiting| *waiting -= if *waiting == GONE { 0 } else { size });
    }
    pending().await
}
