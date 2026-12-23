use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use serde::Serialize;
use tokio::{
    sync::{Mutex, OwnedSemaphorePermit, Semaphore, mpsc, oneshot},
    time::{Instant, sleep_until},
};

use crate::{Error, Frame, Packed, Result, frame::MOST_IN_A_FRAME, keys::PublicKey, noise::Cipher, pipe::Pipe};

/// A side that has nothing to say says so this often.
const HERE_EVERY: Duration = Duration::from_secs(6);
/// After hearing nothing for this long, the other side is gone.
const GONE_AFTER: Duration = Duration::from_secs(18);
/// The same when it was asked to answer at once.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);
/// A link that's hung up still brings what was sent before, for this long.
const LEAVE_WITHIN: Duration = Duration::from_secs(5);
/// A longer frame goes in parts of this size.
const PART: usize = 32 * 1024;
/// How many parts may be on their way. Without a limit, a slow device's would pile up in the relay. An answer to
/// [`Kind::Ask`] waits behind them, so together they have to fit through a slow line in less than [`ANSWER_WITHIN`].
const WINDOW: usize = 8;
/// So many frames may wait to be sent, and so many bytes of them. [`Link::send`] waits when there are more.
const QUEUE: usize = 64;
const MOST_UNSENT: usize = MOST_IN_A_FRAME;
/// So many bytes may have arrived before the app receives them. The other side sends no more after that.
const MOST_UNREAD: usize = MOST_IN_A_FRAME;

/// How a link reaches the other side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    Local,
    Relay,
}

/// One end of the encrypted connection between a device and its home. Dropping it hangs up, after what was sent.
///
/// Receive in a task of its own: both sides may wait to send until the other one receives.
pub struct Link {
    who: PublicKey,
    route: Route,
    outbox: mpsc::Sender<Unsent>,
    /// A permit for each byte that may still wait.
    room: Arc<Semaphore>,
    /// The frames with their size.
    inbox: Mutex<mpsc::UnboundedReceiver<(Frame, usize)>>,
    news: mpsc::UnboundedSender<News>,
    cut: Cut,
}

/// It has its room until all of it is sent.
type Unsent = (Packed, OwnedSemaphorePermit);

/// What a [`Link`] tells its task.
enum News {
    /// The app received a frame of this size, so the other side may send more.
    Received(usize),
    BreakOff,
}

/// Set when the home removes a device. All links of that device share it, also one that's just ending or whose last
/// frames wait to be received, so nothing of a removed device is heard anymore.
#[derive(Clone, Default)]
pub struct Cut(Arc<AtomicBool>);

impl Cut {
    pub fn set(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Link").field("who", &self.who).field("route", &self.route).finish_non_exhaustive()
    }
}

impl Link {
    /// Returns once the frame is on its way, not once it's there.
    pub async fn send(&self, frame: Frame) -> Result<()> {
        self.send_packed(frame.pack()?).await
    }

    /// The same. It never fails for being too big.
    pub async fn send_packed(&self, frame: Packed) -> Result<()> {
        if self.cut.is_set() {
            return Err(Error::Ended);
        }
        let size = frame.size().try_into().map_err(|_| Error::TooBig)?;
        let room = self.room.clone().acquire_many_owned(size).await.map_err(|_| Error::Ended)?;
        self.outbox.send((frame, room)).await.map_err(|_| Error::Ended)
    }

    /// Hangs up at once. What was sent and still waits here gets lost.
    pub fn break_off(&self) {
        let _ = self.news.send(News::BreakOff);
    }

    /// The next frame, or nothing when the link is over.
    pub async fn receive(&self) -> Option<Frame> {
        let (frame, size) = self.inbox.lock().await.recv().await?;
        let _ = self.news.send(News::Received(size));
        // Whoever was removed isn't heard anymore, even if it spoke before.
        (!self.cut.is_set()).then_some(frame)
    }

    pub fn who(&self) -> PublicKey {
        self.who
    }

    pub fn route(&self) -> Route {
        self.route
    }
}

/// What a message on a link is. It's the first byte inside the encryption.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    /// A part of a frame that goes on in the next one, and the last part.
    Part = 0,
    Last = 1,
    /// How many parts were taken in, so as many more may come.
    Taken = 2,
    Here = 3,
    /// Wants an [`Answer`](Kind::Answer) at once.
    Ask = 4,
    Answer = 5,
    /// The home's name and where to find it, as JSON.
    Card = 6,
    /// The device's name, as JSON. It's the first message, and makes this handshake the one the device chose.
    Begin = 7,
    /// No more frames follow. With [`REMOVED`], because the home removed the device.
    Bye = 8,
}

pub const REMOVED: &[u8] = &[1];

impl Kind {
    fn parse(byte: u8) -> Result<Self> {
        use Kind::*;
        let all = [Part, Last, Taken, Here, Ask, Answer, Card, Begin, Bye];
        all.into_iter().find(|kind| *kind as u8 == byte).ok_or(Error::Ended)
    }
}

/// A connection on which both sides have proven who they are.
pub struct Line {
    pub pipe: Pipe,
    pub cipher: Cipher,
    pub who: PublicKey,
    pub route: Route,
}

impl Line {
    pub fn say(&mut self, kind: Kind, body: &[u8]) -> Result<()> {
        self.pipe.send(self.cipher.seal(&[&[kind as u8], body].concat())?)
    }

    pub async fn hear(&mut self) -> Result<(Kind, Vec<u8>)> {
        let message = self.pipe.next().await?;
        self.open(&message)
    }

    fn open(&mut self, message: &[u8]) -> Result<(Kind, Vec<u8>)> {
        let mut text = self.cipher.open(message)?;
        let kind = Kind::parse(*text.first().ok_or(Error::Ended)?)?;
        text.remove(0);
        Ok((kind, text))
    }
}

/// How a home or a device holds on to a link whose [`Link`] is elsewhere. Letting go ends it, after what was sent.
pub struct Cord {
    orders: mpsc::UnboundedSender<Order>,
}

enum Order {
    Tell(Vec<u8>),
    Probe,
    /// To notice the [`Cut`] now rather than at the next message.
    Look,
}

impl Cord {
    pub fn tell(&self, card: Vec<u8>) {
        let _ = self.orders.send(Order::Tell(card));
    }

    /// Finds out at once whether the other side is still there.
    pub fn probe(&self) {
        let _ = self.orders.send(Order::Probe);
    }

    /// Ends the link at once, after its [`Cut`] was set.
    pub fn look(&self) {
        let _ = self.orders.send(Order::Look);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// One side hung up.
    Done,
    /// The connection broke, or the other side didn't keep to the protocol.
    Lost,
    Removed,
}

/// Turns the line into a link that keeps itself going. `cards` gets what a home says of itself.
pub fn open(line: Line, cards: mpsc::UnboundedSender<Vec<u8>>, cut: Cut) -> (Link, Cord, oneshot::Receiver<End>) {
    let (outbox, to_send) = mpsc::channel(QUEUE);
    let (arrived, inbox) = mpsc::unbounded_channel();
    let (news, to_hear) = mpsc::unbounded_channel();
    let (orders, ordered) = mpsc::unbounded_channel();
    let (ended, end) = oneshot::channel();
    let room = Arc::new(Semaphore::new(MOST_UNSENT));
    let link = Link { who: line.who, route: line.route, outbox, room, inbox: Mutex::new(inbox), news, cut: cut.clone() };
    let now = Instant::now();
    let keeper = Keeper {
        line,
        outbox: to_send,
        inbox: arrived,
        news: to_hear,
        orders: ordered,
        held: true,
        cards,
        cut,
        sending: None,
        window: WINDOW,
        untold: 0,
        owed: 0,
        held_back: 0,
        unread: 0,
        parts: vec![],
        heard: now,
        said: now,
        answer_by: None,
        leaving: None,
    };
    tokio::spawn(async move {
        let end = keeper.run().await;
        let _ = ended.send(end);
    });
    (link, Cord { orders }, end)
}

/// The task behind a [`Link`]. It never waits for one thing alone, so a slow app or a slow line can't stop it from
/// noticing the rest.
struct Keeper {
    line: Line,
    outbox: mpsc::Receiver<Unsent>,
    inbox: mpsc::UnboundedSender<(Frame, usize)>,
    news: mpsc::UnboundedReceiver<News>,
    orders: mpsc::UnboundedReceiver<Order>,
    /// Whether anyone still has the [`Cord`].
    held: bool,
    cards: mpsc::UnboundedSender<Vec<u8>>,
    cut: Cut,
    /// The frame that's being sent, and how much of it was.
    sending: Option<(Unsent, usize)>,
    /// How many more parts may be sent before the other side took some in.
    window: usize,
    /// How many parts came that the other side doesn't know were taken in. It sends no more than [`WINDOW`] of them.
    untold: usize,
    /// So many of them were taken in.
    owed: usize,
    /// How many parts arrived that don't count as taken in until the app received enough of what's before them.
    held_back: usize,
    /// How many bytes wait for the app.
    unread: usize,
    /// The start of a frame that's arriving.
    parts: Vec<u8>,
    heard: Instant,
    said: Instant,
    answer_by: Option<Instant>,
    leaving: Option<Leaving>,
}

struct Leaving {
    by: Instant,
    said_bye: bool,
    heard_bye: bool,
}

impl Keeper {
    async fn run(mut self) -> End {
        loop {
            if self.cut.is_set() {
                let _ = self.say(Kind::Bye, REMOVED);
                return End::Removed;
            }
            if self.leaving.as_ref().is_some_and(|leaving| leaving.said_bye && leaving.heard_bye) {
                return End::Done;
            }
            match self.step().await {
                Ok(None) => {}
                Ok(Some(end)) => return end,
                Err(_) => return End::Lost,
            }
        }
    }

    /// Does the next thing there is to do.
    async fn step(&mut self) -> Result<Option<End>> {
        let give_up = [self.answer_by, self.leaving.as_ref().map(|leaving| leaving.by)];
        let give_up = give_up.into_iter().flatten().fold(self.heard + GONE_AFTER, Instant::min);
        let said_bye = self.leaving.as_ref().is_some_and(|leaving| leaving.said_bye);
        tokio::select! {
            order = self.orders.recv(), if self.held => match order {
                Some(Order::Tell(card)) => self.say(Kind::Card, &card)?,
                Some(Order::Probe) => {
                    self.answer_by.get_or_insert(Instant::now() + ANSWER_WITHIN);
                    self.say(Kind::Ask, &[])?;
                }
                Some(Order::Look) => {}
                None => {
                    self.held = false;
                    self.leave();
                }
            },
            message = self.line.pipe.next() => return self.hear(&message?),
            () = sleep_until(give_up) => return Ok(Some(if self.leaving.is_some() { End::Done } else { End::Lost })),
            () = sleep_until(self.said + HERE_EVERY) => self.say(Kind::Here, &[])?,
            frame = self.outbox.recv(), if self.sending.is_none() && !said_bye => match frame {
                Some(frame) => self.sending = Some((frame, 0)),
                None => {
                    self.leave().said_bye = true;
                    self.say(Kind::Bye, &[])?;
                }
            },
            () = std::future::ready(()), if self.sending.is_some() && self.window > 0 => self.send_part()?,
            Some(news) = self.news.recv() => match news {
                News::Received(size) => {
                    self.unread -= size;
                    self.held_back += 1;
                    self.let_more_come()?;
                }
                News::BreakOff => {
                    let _ = self.say(Kind::Bye, &[]);
                    return Ok(Some(End::Done));
                }
            },
        }
        Ok(None)
    }

    fn say(&mut self, kind: Kind, body: &[u8]) -> Result<()> {
        self.said = Instant::now();
        self.line.say(kind, body)
    }

    fn send_part(&mut self) -> Result<()> {
        let Some(((frame, room), sent)) = self.sending.take() else { return Ok(()) };
        let end = frame.size().min(sent + PART);
        let is_last = end == frame.size();
        self.window -= 1;
        self.say(if is_last { Kind::Last } else { Kind::Part }, frame.part(sent, end))?;
        self.sending = (!is_last).then_some(((frame, room), end));
        Ok(())
    }

    fn hear(&mut self, message: &[u8]) -> Result<Option<End>> {
        let (kind, body) = self.line.open(message)?;
        self.heard = Instant::now();
        match kind {
            Kind::Part | Kind::Last => self.arrive(kind, &body)?,
            Kind::Taken => {
                self.window += usize::from(*body.first().ok_or(Error::Ended)?);
                if self.window > WINDOW {
                    return Err(Error::Ended);
                }
            }
            Kind::Here => {}
            Kind::Ask => self.say(Kind::Answer, &[])?,
            Kind::Answer => self.answer_by = None,
            Kind::Card => _ = self.cards.send(body),
            Kind::Begin => return Err(Error::Ended),
            Kind::Bye if body == REMOVED => return Ok(Some(End::Removed)),
            Kind::Bye => self.leave().heard_bye = true,
        }
        Ok(None)
    }

    fn arrive(&mut self, kind: Kind, part: &[u8]) -> Result<()> {
        self.untold += 1;
        if self.untold > WINDOW || self.parts.len() + part.len() > MOST_IN_A_FRAME {
            return Err(Error::Ended);
        }
        self.parts.extend_from_slice(part);
        if kind == Kind::Part {
            self.held_back += 1;
            return self.let_more_come();
        }
        let parts = std::mem::take(&mut self.parts);
        let (size, frame) = (parts.len(), Frame::decode(&parts).ok_or(Error::Ended)?);
        drop(parts);
        // The last part counts as taken in once the app received the frame, so frames it doesn't want can't pile up.
        if self.inbox.send((frame, size)).is_err() {
            return self.take_in(1);
        }
        self.unread += size;
        Ok(())
    }

    /// Unless the app is too far behind. A frame alone always has room.
    fn let_more_come(&mut self) -> Result<()> {
        if self.unread + self.parts.len() > MOST_UNREAD {
            return Ok(());
        }
        let parts = std::mem::take(&mut self.held_back);
        self.take_in(parts)
    }

    fn take_in(&mut self, parts: usize) -> Result<()> {
        self.owed += parts;
        // Saying it for each part would double the messages.
        if self.owed >= WINDOW / 2 {
            let owed = std::mem::take(&mut self.owed);
            self.untold -= owed;
            self.say(Kind::Taken, &[owed as u8])?;
        }
        Ok(())
    }

    /// Sends what's waiting, and nothing new.
    fn leave(&mut self) -> &mut Leaving {
        self.outbox.close();
        self.leaving.get_or_insert_with(|| Leaving { by: Instant::now() + LEAVE_WITHIN, said_bye: false, heard_bye: false })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio::time::timeout;

    use super::*;
    use crate::{
        keys::Keys,
        noise::{Handshake, Side},
        pipe::Carrier,
    };

    /// Two ends that know each other.
    fn pair() -> (Line, Line) {
        let (device, home) = (Keys::new(), Keys::new());
        let mut asks = Handshake::link(&device, &home.public(), Side::Device).unwrap();
        let mut answers = Handshake::link(&home, &device.public(), Side::Home).unwrap();
        answers.read(&asks.write(&[]).unwrap()).unwrap();
        asks.read(&answers.write(&[]).unwrap()).unwrap();
        let ((one, one_end), (two, two_end)) = (Pipe::new(), Pipe::new());
        join(one_end, two_end);
        let line = |pipe, handshake: Handshake| {
            let (who, cipher) = handshake.finish().unwrap();
            Line { pipe, cipher, who, route: Route::Local }
        };
        (line(one, asks), line(two, answers))
    }

    fn join(one: Carrier, two: Carrier) {
        for (mut from, to) in [(one.out, two.into), (two.out, one.into)] {
            tokio::spawn(async move {
                while to.send(from.recv().await?).await.is_ok() {}
                Some(())
            });
        }
    }

    type Attack = Box<dyn FnOnce(&mut Line)>;

    async fn end_after(attack: impl FnOnce(&mut Line)) -> (End, Option<Frame>) {
        let (mut bad, good) = pair();
        let (link, _cord, end) = open(good, mpsc::unbounded_channel().0, Cut::default());
        attack(&mut bad);
        let end = timeout(Duration::from_secs(5), end).await.expect("the link ends").unwrap();
        (end, link.receive().await)
    }

    #[tokio::test]
    async fn bad_input_ends_the_link() {
        let attacks: Vec<(&str, Attack)> = vec![
            ("not encrypted", Box::new(|line| line.pipe.send(vec![1; 40]).unwrap())),
            ("empty", Box::new(|line| line.pipe.send(vec![]).unwrap())),
            (
                "changed",
                Box::new(|line| {
                    let mut message = line.cipher.seal(&[Kind::Here as u8]).unwrap();
                    message[0] ^= 1;
                    line.pipe.send(message).unwrap();
                }),
            ),
            ("nothing inside", Box::new(|line| line.pipe.send(line.cipher.seal(&[]).unwrap()).unwrap())),
            ("no such kind", Box::new(|line| line.pipe.send(line.cipher.seal(&[99]).unwrap()).unwrap())),
            ("a second beginning", Box::new(|line| line.say(Kind::Begin, b"{}").unwrap())),
            ("more taken than sent", Box::new(|line| line.say(Kind::Taken, &[1]).unwrap())),
            ("how much was taken?", Box::new(|line| line.say(Kind::Taken, &[]).unwrap())),
            ("an empty frame", Box::new(|line| line.say(Kind::Last, &[]).unwrap())),
            ("no such frame", Box::new(|line| line.say(Kind::Last, &[7, 7]).unwrap())),
            ("not JSON", Box::new(|line| line.say(Kind::Last, b"\0{\"a\":").unwrap())),
            ("very deep JSON", Box::new(|line| line.say(Kind::Last, &[&[0][..], &[b'['; 30_000]].concat()).unwrap())),
            ("bytes without a length", Box::new(|line| line.say(Kind::Last, &[1; 9]).unwrap())),
            ("a length past the end", Box::new(|line| line.say(Kind::Last, &[1, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 1]).unwrap())),
            ("a name that isn't text", Box::new(|line| line.say(Kind::Last, &[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 255]).unwrap())),
        ];
        for (what, attack) in attacks {
            assert_eq!(end_after(attack).await, (End::Lost, None), "{what}");
        }
        // Something good, for comparison.
        let good = end_after(|line| {
            line.say(Kind::Last, b"\0\"hello\"").unwrap();
            line.say(Kind::Bye, &[]).unwrap();
        });
        assert_eq!(good.await, (End::Done, Some(Frame::Json(json!("hello")))));
    }

    #[tokio::test]
    async fn a_message_sent_twice_ends_the_link() {
        let end = end_after(|line| {
            let message = line.cipher.seal(&[Kind::Here as u8]).unwrap();
            line.pipe.send(message.clone()).unwrap();
            line.pipe.send(message).unwrap();
        });
        assert_eq!(end.await, (End::Lost, None));
    }

    /// What the app doesn't receive would pile up here otherwise.
    #[tokio::test]
    async fn frames_that_nobody_said_could_come_end_the_link() {
        let (mut bad, good) = pair();
        let (link, _cord, mut end) = open(good, mpsc::unbounded_channel().0, Cut::default());
        for _ in 0..WINDOW {
            bad.say(Kind::Last, b"\0\"hello\"").unwrap();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(end.try_recv().is_err(), "so many may come");
        bad.say(Kind::Last, b"\0\"hello\"").unwrap();
        assert_eq!(timeout(Duration::from_secs(5), end).await.expect("the link ends").unwrap(), End::Lost);
        assert_eq!(link.receive().await, Some(Frame::Json(json!("hello"))));
    }

    #[tokio::test]
    async fn a_frame_without_end_ends_the_link() {
        let (mut bad, good) = pair();
        let (_link, _cord, mut end) = open(good, mpsc::unbounded_channel().0, Cut::default());
        let mut sent = 0;
        while end.try_recv().is_err() {
            assert!(sent <= MOST_IN_A_FRAME + 64 * PART, "it takes all of it");
            if bad.say(Kind::Part, &[0; PART]).is_ok() {
                sent += PART;
            }
            tokio::task::yield_now().await;
        }
        assert!(sent > MOST_IN_A_FRAME);
    }
}
