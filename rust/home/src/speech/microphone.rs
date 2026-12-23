//! The microphone, which one recording or call has at a time.

use std::{
    cell::{Cell, RefCell},
    mem,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use guccibot_core::{Error, Result};
use tokio::sync::{Notify, mpsc as queue, oneshot};

use super::{Take, Use};
use crate::voice::{Heard, Line, RATE};

/// Anything shorter is a key hit by accident, or half of a double tap.
pub const TOO_SHORT: usize = RATE * 3 / 10;
/// With a microphone that stopped by itself, nobody would ever end the recording.
pub const LOST: &str = "I lost the microphone. Try again.";

/// Opens and closes the microphone one after the other on a thread of its own, because that can take a while.
pub struct Microphone {
    asks: mpsc::Sender<Ask>,
    /// How many private sentences are being said.
    private_playback: Arc<AtomicUsize>,
    /// The last one, which may be over.
    recording: RefCell<Rc<Recording>>,
    /// When the key was last let go right after it was pressed.
    tapped: Cell<Option<Instant>>,
}

/// The microphone hears nothing for as long as this is kept.
pub struct Hush(Arc<AtomicUsize>);

impl Drop for Hush {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
}

enum Ask {
    Open { is_call: bool, heard: Heard, done: oneshot::Sender<Result<Vec<f32>>> },
    Close,
}

/// One use of the microphone, from before it opens.
pub struct Recording {
    pub take: Take,
    pub to: Use,
    pub is_open: Cell<bool>,
    since: Instant,
    /// The key was pressed right after a tap.
    pub is_second: bool,
    /// It goes on without the key.
    pub is_locked: Cell<bool>,
    /// How many samples there are since the key was pressed.
    count: Arc<AtomicUsize>,
    /// How many there were when the key was let go, and when that was. It then goes on for a moment.
    pub let_go: Cell<Option<(usize, Instant)>>,
    pub changed: Notify,
}

/// What an open microphone hears, until it's closed.
pub struct Sound {
    pub recording: Rc<Recording>,
    coming: queue::UnboundedReceiver<Vec<f32>>,
    piece: Vec<f32>,
    /// How many samples are from before the key was pressed.
    pub before: usize,
}

impl Recording {
    fn new(take: Take, to: Use, is_second: bool) -> Rc<Self> {
        Rc::new(Self {
            take,
            to,
            is_open: Cell::new(false),
            since: Instant::now(),
            is_second,
            is_locked: Cell::new(false),
            count: Arc::default(),
            let_go: Cell::new(None),
            changed: Notify::new(),
        })
    }

    /// The microphone may take a moment to open, so a press counts for as long as either of them says.
    pub fn is_tap(&self, second: Duration) -> bool {
        self.count.load(SeqCst) <= TOO_SHORT && self.since.elapsed() <= second * 3 / 10
    }
}

impl Sound {
    /// The next tenth of a second. It loses nothing when it's stopped half way.
    pub async fn next(&mut self) -> Option<Vec<f32>> {
        while self.piece.len() < RATE / 10 {
            let Some(more) = self.coming.recv().await else { break };
            self.piece.extend(more);
        }
        Some(mem::take(&mut self.piece)).filter(|piece| !piece.is_empty())
    }
}

impl Microphone {
    pub fn new(line: Arc<dyn Line>) -> Self {
        let (asks, asked) = mpsc::channel();
        let work = move || {
            for ask in asked {
                match ask {
                    Ask::Open { is_call, heard, done } => _ = done.send(line.listen(is_call, heard).map_err(Error::new)),
                    Ask::Close => line.stop_listening(),
                }
            }
            line.stop_listening();
        };
        thread::Builder::new().name("microphone".into()).spawn(work).expect("a thread for the microphone");
        Self {
            asks,
            private_playback: Arc::default(),
            recording: RefCell::new(Recording::new(0, Use::Talk, false)),
            tapped: Cell::default(),
        }
    }

    pub fn now(&self) -> Rc<Recording> {
        self.recording.borrow().clone()
    }

    /// Starts a recording, which `open` then opens the microphone for. They may let go of the key before that.
    pub fn begin(&self, take: Take, to: Use, second: Duration) -> Rc<Recording> {
        let is_second = to == Use::Talk && self.tapped.take().is_some_and(|at| at.elapsed() <= second * 3 / 10);
        let new = Recording::new(take, to, is_second);
        // The line closes the microphone for the one before by itself.
        self.recording.replace(new.clone()).is_open.set(false);
        new
    }

    pub async fn open(&self, recording: Rc<Recording>) -> Result<Sound> {
        let is_call = recording.to == Use::Call;
        let (feed, coming) = queue::unbounded_channel();
        let count = recording.count.clone();
        let private = self.private_playback.clone();
        let heard = move |sound: &[f32]| {
            count.fetch_add(sound.len(), SeqCst);
            // Discard at capture, before queued samples can outlive playback.
            _ = feed.send(if private.load(SeqCst) == 0 { sound.to_vec() } else { vec![0.0; sound.len()] });
        };
        let (done, result) = oneshot::channel();
        recording.is_open.set(true);
        _ = self.asks.send(Ask::Open { is_call, heard: Box::new(heard), done });
        match result.await {
            Ok(Ok(piece)) => Ok(Sound { recording, coming, before: piece.len(), piece }),
            Ok(Err(error)) => {
                recording.is_open.set(false);
                Err(error)
            }
            Err(_) => Err(Error::new(LOST)),
        }
    }

    /// Returns whether it was open.
    pub fn close(&self) -> bool {
        self.now().is_open.replace(false) && self.asks.send(Ask::Close).is_ok()
    }

    /// The recording goes on until the last word is in.
    pub fn let_go(&self) {
        let now = self.now();
        now.let_go.set(Some((now.count.load(SeqCst), Instant::now())));
        now.changed.notify_one();
    }

    /// The key was let go right after it was pressed.
    pub fn tapped(&self) {
        self.tapped.set(Some(Instant::now()));
    }

    pub fn hush(&self) -> Hush {
        self.private_playback.fetch_add(1, SeqCst);
        Hush(self.private_playback.clone())
    }
}
