//! The real microphone and speakers.

mod devices;
mod echo;
pub mod resampler;
mod speaker;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, Sender, channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub use self::devices::may_listen;
use self::{
    devices::{Device, Devices, Lost, Real},
    echo::Cleaner,
    speaker::Speaker,
};
use super::{BEFORE, Heard, Line};
#[cfg(debug_assertions)]
use super::{RATE, level};

/// How often it looks whether the devices changed and still work. Not every system tells about everything.
const CHECK: Duration = Duration::from_secs(1);
/// Working devices ask for or bring sound many times a second.
const STALL: Duration = Duration::from_secs(3);
/// Open speakers keep the computer awake.
const REST: Duration = Duration::from_secs(180);
/// Headsets on Bluetooth have slower microphones than this. While one is open, all they play sounds like a phone
/// call, so it's only opened when it's needed.
const HELD_RATE: u32 = 44_100;

/// Don't call `listen` or `stop_listening` from within `heard`: they wait for it to be done.
pub struct DeviceLine {
    shared: Arc<Mutex<Shared>>,
    asks: Sender<Ask>,
}

#[derive(Default)]
struct Shared {
    speaker: Speaker,
    /// Whether the keeper knows there's something to play.
    is_awake: bool,
    /// In a call, whoever removes the echo also gets what's played.
    echo: Option<Sender<Sound>>,
}

enum Ask {
    /// Something may have changed.
    Look,
    Listen {
        is_call: bool,
        heard: Heard,
        done: Sender<Result<Vec<f32>, String>>,
    },
    StopListening {
        done: Sender<()>,
    },
    StandBy(bool),
    End,
}

enum Sound {
    Played(Vec<f32>, u32),
    Heard(Vec<f32>, u32),
    /// Someone listens from now on, and first gets what was heard just before.
    Listen(Heard, Sender<Vec<f32>>),
    /// Nobody listens until then.
    Rest(Sender<()>),
    End,
}

impl DeviceLine {
    pub fn new() -> Self {
        Self::with(Real, CHECK, STALL, REST)
    }

    fn with(devices: impl Devices, check: Duration, stall: Duration, rest: Duration) -> Self {
        let (asks, asked) = channel();
        let shared = Arc::<Mutex<Shared>>::default();
        let (to_shared, to_asks) = (shared.clone(), asks.clone());
        // Opening a device can take seconds, so one thread does that and nobody else waits for it.
        thread::spawn(move || {
            let keeper = Keeper {
                devices,
                shared: to_shared,
                asks: to_asks,
                speakers: None,
                failures: 0,
                used: Instant::now(),
                listener: None,
                stands_by: false,
                tried: None,
                check,
                stall,
                rest,
            };
            keeper.run(asked)
        });
        Self { shared, asks }
    }
}

impl Drop for DeviceLine {
    fn drop(&mut self) {
        _ = self.asks.send(Ask::End);
    }
}

impl Line for DeviceLine {
    fn listen(&self, is_call: bool, heard: Heard) -> Result<Vec<f32>, String> {
        let (done, result) = channel();
        _ = self.asks.send(Ask::Listen { is_call, heard, done });
        result.recv().unwrap_or_else(|_| Err("I couldn't open the microphone.".into()))
    }

    fn stop_listening(&self) {
        let (done, result) = channel();
        _ = self.asks.send(Ask::StopListening { done });
        _ = result.recv();
    }

    fn stand_by(&self, is_on: bool) {
        _ = self.asks.send(Ask::StandBy(is_on));
    }

    fn play(&self, sound: &[f32], rate: u32, sentence: usize) {
        if sound.is_empty() || rate == 0 {
            return;
        }
        let sound = sound.to_vec();
        let mut shared = self.shared.lock().unwrap();
        shared.speaker.add(sound, rate, sentence);
        if !std::mem::replace(&mut shared.is_awake, true) {
            _ = self.asks.send(Ask::Look);
        }
    }

    fn stop_playing(&self) {
        self.shared.lock().unwrap().speaker.stop();
    }

    fn set_low(&self, is_low: bool) {
        self.shared.lock().unwrap().speaker.is_low = is_low;
    }

    fn is_playing(&self) -> bool {
        self.shared.lock().unwrap().speaker.is_playing(Instant::now())
    }

    fn reached(&self) -> Option<usize> {
        self.shared.lock().unwrap().speaker.reached(Instant::now())
    }
}

/// Opens and closes the devices.
struct Keeper<D: Devices> {
    devices: D,
    shared: Arc<Mutex<Shared>>,
    asks: Sender<Ask>,
    speakers: Option<Open<D::Stream>>,
    /// How many times in a row the speakers didn't work.
    failures: u32,
    /// When the speakers were last needed.
    used: Instant,
    listener: Option<Listener<D::Stream>>,
    /// Whether the microphone stays open while nobody listens.
    stands_by: bool,
    /// When it last tried to open the microphone for that, and couldn't.
    tried: Option<Instant>,
    check: Duration,
    stall: Duration,
    rest: Duration,
}

struct Open<S> {
    device: Device,
    since: Instant,
    pulse: Arc<Pulse>,
    _stream: S,
}

/// Whether an open device still works.
struct Pulse {
    start: Instant,
    /// How many milliseconds after the start it last did something, or 0 when it never did.
    last: AtomicU64,
    is_lost: AtomicBool,
}

/// Whoever hears the microphone, also while it's being replaced by another one.
struct Listener<S> {
    is_call: bool,
    /// Nobody listens right now.
    is_resting: bool,
    sounds: Sender<Sound>,
    thread: JoinHandle<()>,
    microphone: Option<Open<S>>,
}

impl Pulse {
    fn new() -> Arc<Self> {
        Arc::new(Self { start: Instant::now(), last: AtomicU64::new(0), is_lost: AtomicBool::new(false) })
    }

    fn beat(&self) {
        self.last.store((self.start.elapsed().as_millis() as u64).max(1), Relaxed);
    }
}

impl<S> Open<S> {
    fn new((device, stream): (Device, S), pulse: Arc<Pulse>) -> Self {
        Self { device, since: Instant::now(), pulse, _stream: stream }
    }

    fn is_stalled(&self, stall: Duration) -> bool {
        let last = self.pulse.start + Duration::from_millis(self.pulse.last.load(Relaxed));
        last.max(self.since).elapsed() > stall
    }
}

impl<D: Devices> Keeper<D> {
    fn run(mut self, asked: Receiver<Ask>) {
        loop {
            let has_nothing = self.speakers.is_none() && self.listener.is_none() && !self.stands_by;
            let is_resting = has_nothing && !self.shared.lock().unwrap().is_awake;
            let ask =
                if is_resting { asked.recv().unwrap_or(Ask::End) } else { asked.recv_timeout(self.check).unwrap_or(Ask::Look) };
            match ask {
                Ask::Look => {}
                Ask::Listen { is_call, heard, done } => _ = done.send(self.listen(is_call, heard)),
                Ask::StopListening { done } => {
                    self.stop_listening();
                    _ = done.send(());
                }
                Ask::StandBy(is_on) => (self.stands_by, self.tried) = (is_on, None),
                Ask::End => return self.let_go(),
            }
            self.look_after_standby();
            self.look_after_microphone();
            self.look_after_speakers();
        }
    }

    /// Returns what was heard just before, when the microphone was open already.
    fn listen(&mut self, is_call: bool, heard: Heard) -> Result<Vec<f32>, String> {
        // A call takes the bot's voice out of what it hears, which starts with the microphone.
        let ready = self.listener.as_mut().filter(|it| !is_call && it.is_resting);
        if let Some(listener) = ready
            && listener.microphone.as_ref().is_some_and(|it| !it.pulse.is_lost.load(Relaxed) && !it.is_stalled(self.stall))
        {
            let (done, before) = channel();
            listener.is_resting = false;
            _ = listener.sounds.send(Sound::Listen(heard, done));
            return Ok(before.recv().unwrap_or_default());
        }
        self.open(is_call, Some(heard))?;
        Ok(vec![])
    }

    fn open(&mut self, is_call: bool, heard: Option<Heard>) -> Result<(), String> {
        self.let_go();
        let (sounds, coming) = channel();
        let microphone = self.open_microphone(&sounds)?;
        let (shared, is_resting) = (self.shared.clone(), heard.is_none());
        let thread = thread::spawn(move || follow(coming, is_call, heard, &shared));
        self.shared.lock().unwrap().echo = is_call.then(|| sounds.clone());
        self.listener = Some(Listener { is_call, is_resting, sounds, thread, microphone: Some(microphone) });
        Ok(())
    }

    fn stop_listening(&mut self) {
        match &mut self.listener {
            Some(listener) if self.stands_by && !listener.is_call => {
                let (done, rests) = channel();
                listener.is_resting = true;
                _ = listener.sounds.send(Sound::Rest(done));
                _ = rests.recv();
            }
            _ => self.let_go(),
        }
    }

    /// Closes the microphone.
    fn let_go(&mut self) {
        let Some(listener) = self.listener.take() else { return };
        self.shared.lock().unwrap().echo = None;
        drop(listener.microphone);
        _ = listener.sounds.send(Sound::End);
        _ = listener.thread.join();
    }

    fn open_microphone(&self, sounds: &Sender<Sound>) -> Result<Open<D::Stream>, String> {
        let (pulse, sounds) = (Pulse::new(), sounds.clone());
        let beating = pulse.clone();
        let hear = move |sound: &[f32], rate: u32| {
            beating.beat();
            _ = sounds.send(Sound::Heard(sound.to_vec(), rate));
        };
        Ok(Open::new(self.devices.open_microphone(Box::new(hear), self.lost(&pulse))?, pulse))
    }

    fn open_speakers(&self) -> Result<Open<D::Stream>, String> {
        let (pulse, shared) = (Pulse::new(), self.shared.clone());
        let beating = pulse.clone();
        let fill = move |piece: &mut [f32], rate: u32, delay: Duration| {
            beating.beat();
            let mut shared = shared.lock().unwrap();
            shared.speaker.fill(piece, rate, delay, Instant::now());
            if let Some(echo) = &shared.echo {
                _ = echo.send(Sound::Played(piece.to_vec(), rate));
            }
        };
        Ok(Open::new(self.devices.open_speakers(Box::new(fill), self.lost(&pulse))?, pulse))
    }

    fn lost(&self, pulse: &Arc<Pulse>) -> Lost {
        let (pulse, asks) = (pulse.clone(), self.asks.clone());
        Box::new(move || {
            if !pulse.is_lost.swap(true, Relaxed) {
                _ = asks.send(Ask::Look);
            }
        })
    }

    /// Whether another device should take its place.
    fn is_over(&self, open: &Open<D::Stream>, current: Result<Device, String>) -> bool {
        // A device that breaks right away gets a little time, so they don't replace each other all the time.
        let is_lost = open.pulse.is_lost.load(Relaxed) && open.since.elapsed() >= self.check;
        is_lost || current.is_ok_and(|it| it != open.device)
    }

    /// Keeps the microphone open between recordings. An open one also keeps the computer awake, so not while the
    /// user is away.
    fn look_after_standby(&mut self) {
        if self.listener.as_ref().is_some_and(|it| !it.is_resting) {
            return;
        }
        let may_hold = self.stands_by && !self.devices.is_user_away();
        let is_wanted = may_hold && self.devices.microphone().is_ok_and(|it| it.rate >= HELD_RATE);
        if !is_wanted {
            self.let_go();
        } else if self.listener.is_none() && self.tried.is_none_or(|it| it.elapsed() > self.rest) {
            self.tried = self.open(false, None).is_err().then(Instant::now);
        }
    }

    fn look_after_microphone(&mut self) {
        let Some(mut listener) = self.listener.take() else { return };
        listener.microphone =
            listener.microphone.filter(|it| !self.is_over(it, self.devices.microphone()) && !it.is_stalled(self.stall));
        if listener.microphone.is_none() {
            // Without one, it tries again at the next look.
            listener.microphone = self.open_microphone(&listener.sounds).ok();
        }
        self.listener = Some(listener);
    }

    fn look_after_speakers(&mut self) {
        let is_playing = self.shared.lock().unwrap().speaker.is_playing(Instant::now());
        if is_playing || self.listener.as_ref().is_some_and(|it| it.is_call) {
            self.used = Instant::now();
        }
        if let Some(open) = &self.speakers {
            let is_stalled = is_playing && open.is_stalled(self.stall);
            if is_stalled || self.used.elapsed() > self.rest || self.is_over(open, self.devices.speakers()) {
                let has_worked = open.pulse.last.load(Relaxed) > 0;
                self.speakers = None;
                if has_worked { self.failures = 0 } else { self.failed() }
            }
        }
        if self.speakers.is_none() && self.has_more_to_play() {
            match self.open_speakers() {
                Ok(open) => self.speakers = Some(open),
                Err(error) => {
                    log::warn!("GucciBot has no speakers: {error}");
                    self.failed();
                }
            }
        }
    }

    /// A headset that comes or goes can need a second try. After that the sound is dropped, so nobody waits for
    /// speakers that aren't there.
    fn failed(&mut self) {
        self.failures += 1;
        if self.failures == 2 {
            self.failures = 0;
            let mut shared = self.shared.lock().unwrap();
            shared.speaker.stop();
            shared.is_awake = false;
        }
    }

    /// With the speakers closed: whether to open them again for what wasn't heard yet.
    fn has_more_to_play(&self) -> bool {
        let mut shared = self.shared.lock().unwrap();
        let now = Instant::now();
        shared.speaker.rewind(now);
        shared.is_awake = shared.speaker.is_playing(now);
        shared.is_awake
    }
}

/// Passes on what the microphone hears until it's told to stop. While nobody listens it only remembers the last bit.
fn follow(sounds: Receiver<Sound>, is_call: bool, mut heard: Option<Heard>, shared: &Mutex<Shared>) {
    let (mut cleaner, mut last) = (Cleaner::new(is_call), vec![]);
    for sound in sounds {
        match sound {
            Sound::Played(sound, rate) => cleaner.played(&sound, rate),
            Sound::Heard(sound, rate) => {
                let mut clean = cleaner.heard(&sound, rate);
                if !is_call {
                    // The bot's last words must not end up in the user's, who may press the key to cut in.
                    let (speaker, now) = (&mut shared.lock().unwrap().speaker, Instant::now());
                    if speaker.is_fading(now) || heard.is_none() && speaker.is_playing(now) {
                        clean.fill(0.0);
                    }
                }
                match &mut heard {
                    _ if clean.is_empty() => {}
                    Some(heard) => heard(&clean),
                    None => {
                        last.extend(clean);
                        last.drain(..last.len().saturating_sub(BEFORE));
                    }
                }
            }
            Sound::Listen(new, done) => {
                heard = Some(new);
                _ = done.send(std::mem::take(&mut last));
            }
            Sound::Rest(done) => {
                heard = None;
                _ = done.send(());
            }
            Sound::End => return,
        }
    }
}

/// Records a few seconds and plays them back, to try the real devices.
#[cfg(debug_assertions)]
pub fn try_out() -> Result<(), String> {
    println!("Speakers: {:?}\nMicrophone: {:?}", Real.speakers(), Real.microphone());
    println!("May use the microphone: {}", tauri::async_runtime::block_on(may_listen()));
    let line = DeviceLine::new();
    let record = |is_call: bool| {
        let all = Arc::<Mutex<Vec<f32>>>::default();
        let (to, start) = (all.clone(), Instant::now());
        let before = line.listen(is_call, Box::new(move |sound| to.lock().unwrap().extend(sound)))?;
        let (took, before) = (start.elapsed(), before.len() * 1_000 / RATE);
        println!("The microphone was ready in {:.1} ms, with {before} ms from before.", took.as_secs_f64() * 1_000.0);
        Ok::<_, String>(all)
    };
    let recorded = record(false)?;
    println!("Say something. This records for 4 seconds.");
    thread::sleep(Duration::from_secs(4));
    line.stop_listening();
    let recorded = std::mem::take(&mut *recorded.lock().unwrap());
    println!("Heard {:.1} s with loudness {:.2}.", recorded.len() as f32 / RATE as f32, level(&recorded));

    line.stand_by(true);
    thread::sleep(Duration::from_secs(2));
    println!("The same while it's kept ready:");
    record(false)?;
    line.stop_listening();
    line.stand_by(false);

    println!("Now you should hear it, as in a call. Be quiet, to see how much of it the microphone still hears.");
    let echo = record(true)?;
    let start = Instant::now();
    line.play(&recorded, RATE as u32, 0);
    while line.reached().is_none() && line.is_playing() {
        thread::sleep(Duration::from_millis(1));
    }
    println!("The first sound was heard after {} ms.", start.elapsed().as_millis());
    while line.is_playing() {
        thread::sleep(Duration::from_millis(10));
    }
    println!("All of it was heard after {} ms.", start.elapsed().as_millis());
    line.stop_listening();
    println!("The microphone heard it with loudness {:.2}.", level(&echo.lock().unwrap()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{devices::*, *};
    use crate::voice::RATE;

    /// Made-up devices that can be changed, unplugged and broken. They only move when a test says so.
    #[derive(Clone, Default)]
    struct Desk(Arc<Mutex<State>>);

    #[derive(Default)]
    struct State {
        speakers: Option<Device>,
        microphone: Option<Device>,
        /// Opening the speakers fails, or they never ask for sound.
        is_broken: bool,
        fill: Option<(Fill, u32)>,
        hear: Option<(Hear, u32)>,
        lost: Vec<Lost>,
        is_user_away: bool,
        /// How often the speakers and the microphone were opened.
        opened: (usize, usize),
    }

    struct Plug(Desk, bool);

    impl Drop for Plug {
        fn drop(&mut self) {
            let mut state = self.0.0.lock().unwrap();
            if self.1 { state.fill = None } else { state.hear = None }
        }
    }

    impl Devices for Desk {
        type Stream = Plug;

        fn speakers(&self) -> Result<Device, String> {
            self.0.lock().unwrap().speakers.clone().ok_or("No speakers.".into())
        }

        fn microphone(&self) -> Result<Device, String> {
            self.0.lock().unwrap().microphone.clone().ok_or("No microphone.".into())
        }

        fn open_speakers(&self, fill: Fill, lost: Lost) -> Result<(Device, Plug), String> {
            let device = self.speakers()?;
            let mut state = self.0.lock().unwrap();
            state.opened.0 += 1;
            if state.is_broken {
                return Err("Broken.".into());
            }
            state.fill = Some((fill, device.rate));
            state.lost.push(lost);
            Ok((device, Plug(self.clone(), true)))
        }

        fn open_microphone(&self, hear: Hear, lost: Lost) -> Result<(Device, Plug), String> {
            let device = self.microphone()?;
            let mut state = self.0.lock().unwrap();
            state.opened.1 += 1;
            state.hear = Some((hear, device.rate));
            state.lost.push(lost);
            Ok((device, Plug(self.clone(), false)))
        }

        fn is_user_away(&self) -> bool {
            self.0.lock().unwrap().is_user_away
        }
    }

    const MS: Duration = Duration::from_millis(1);

    impl Desk {
        fn new() -> Self {
            let desk = Self::default();
            desk.plug_in(Some(("speakers", 48_000)), Some(("microphone", 48_000)));
            desk
        }

        fn plug_in(&self, speakers: Option<(&str, u32)>, microphone: Option<(&str, u32)>) {
            let device = |(id, rate): (&str, u32)| Device { id: id.into(), rate };
            let mut state = self.0.lock().unwrap();
            (state.speakers, state.microphone) = (speakers.map(device), microphone.map(device));
        }

        fn line(&self) -> DeviceLine {
            DeviceLine::with(self.clone(), MS * 10, MS * 300, MS * 100)
        }

        /// What the speakers play in this many milliseconds, once they're open at this rate.
        fn play(&self, count: usize, rate: u32) -> Vec<f32> {
            wait("the speakers", || self.0.lock().unwrap().fill.as_ref().is_some_and(|it| it.1 == rate));
            let mut piece = vec![0.0; count * rate as usize / 1_000];
            // Outside of the lock, as the real thing doesn't wait for anyone either.
            let (mut fill, rate) = self.0.lock().unwrap().fill.take().unwrap();
            fill(&mut piece, rate, Duration::ZERO);
            self.0.lock().unwrap().fill = Some((fill, rate));
            piece
        }

        /// Lets the microphone hear something, once it's open at this rate.
        fn say(&self, sound: &[f32], rate: u32) {
            wait("the microphone", || self.0.lock().unwrap().hear.as_ref().is_some_and(|it| it.1 == rate));
            let mut state = self.0.lock().unwrap();
            let (hear, rate) = state.hear.as_mut().unwrap();
            hear(sound, *rate);
        }

        fn opened(&self) -> (usize, usize) {
            self.0.lock().unwrap().opened
        }

        fn is_open(&self) -> (bool, bool) {
            let state = self.0.lock().unwrap();
            (state.fill.is_some(), state.hear.is_some())
        }
    }

    fn wait(what: &str, is_so: impl Fn() -> bool) {
        let start = Instant::now();
        while !is_so() {
            assert!(start.elapsed() < Duration::from_secs(5), "waited too long for {what}");
            thread::sleep(MS);
        }
    }

    /// Keeps everything it hears.
    fn ear() -> (Arc<Mutex<Vec<f32>>>, Heard) {
        let all = Arc::<Mutex<Vec<f32>>>::default();
        let to = all.clone();
        (all, Box::new(move |sound| to.lock().unwrap().extend(sound)))
    }

    fn loudness(sound: &[f32]) -> f32 {
        10.0 * (sound.iter().map(|it| it * it).sum::<f32>() / sound.len() as f32 + 1e-12).log10()
    }

    #[test]
    fn opens_the_speakers_for_the_first_sound_and_rests_after_a_while() {
        let desk = Desk::new();
        let line = desk.line();
        thread::sleep(MS * 30);
        assert_eq!(desk.opened(), (0, 0));
        line.play(&[0.5; 480], 24_000, 7);
        assert!(line.is_playing());
        assert_eq!(line.reached(), None);
        assert!(desk.play(20, 48_000).iter().any(|it| *it > 0.4));
        wait("the sound to be heard", || !line.is_playing());
        assert_eq!(line.reached(), Some(7));
        // A second sound needs nothing new.
        line.play(&[0.5; 480], 24_000, 8);
        desk.play(20, 48_000);
        wait("the sound to be heard", || line.reached() == Some(8) && !line.is_playing());
        assert_eq!(desk.opened(), (1, 0));
        wait("the speakers to close", || desk.is_open() == (false, false));
        line.play(&[0.5; 480], 24_000, 9);
        assert!(desk.play(20, 48_000).iter().any(|it| *it > 0.4));
    }

    #[test]
    fn stays_open_during_a_call() {
        let desk = Desk::new();
        let line = desk.line();
        line.listen(true, Box::new(|_| {})).unwrap();
        line.play(&[0.5; 480], 24_000, 0);
        desk.play(20, 48_000);
        for _ in 0..20 {
            desk.say(&[0.0; 480], 48_000);
            thread::sleep(MS * 10);
        }
        assert_eq!(desk.is_open(), (true, true));
        line.stop_listening();
        wait("the speakers to close", || desk.is_open() == (false, false));
    }

    #[test]
    fn carries_on_with_other_speakers() {
        let desk = Desk::new();
        let line = DeviceLine::with(desk.clone(), MS * 10, STALL, REST);
        let slope: Vec<f32> = (0..24_000).map(|it| it as f32 / 24_000.0).collect();
        line.play(&slope, 24_000, 0);
        assert!((desk.play(500, 48_000).last().unwrap() - 0.5).abs() < 0.01);
        thread::sleep(MS * 510);
        // The headset's microphone opened, so its speakers became slower ones.
        desk.plug_in(Some(("speakers", 16_000)), None);
        assert!((desk.play(250, 16_000).last().unwrap() - 0.75).abs() < 0.01);
        thread::sleep(MS * 260);
        // It was unplugged, and the system says so.
        desk.plug_in(Some(("built in", 44_100)), None);
        desk.0.lock().unwrap().lost.iter().for_each(|it| it());
        assert!(line.is_playing());
        assert!((desk.play(200, 44_100).last().unwrap() - 0.95).abs() < 0.01);
        assert_eq!(desk.opened().0, 3);
    }

    #[test]
    fn nobody_waits_for_speakers_that_are_not_there() {
        let desk = Desk::new();
        let line = desk.line();
        let drops = |why: &str| {
            line.play(&[0.5; 480], 24_000, 0);
            assert!(line.is_playing());
            wait(why, || !line.is_playing());
            assert_eq!(line.reached(), None);
        };
        desk.plug_in(None, None);
        drops("no speakers");
        desk.plug_in(Some(("speakers", 48_000)), None);
        desk.0.lock().unwrap().is_broken = true;
        drops("broken speakers");
        assert_eq!(desk.opened().0, 2);
        desk.0.lock().unwrap().is_broken = false;
        drops("speakers that never ask for sound");
        line.play(&[0.5; 480], 24_000, 1);
        assert!(desk.play(20, 48_000).iter().any(|it| *it > 0.4));
    }

    #[test]
    fn speakers_that_keep_breaking_are_not_opened_all_the_time() {
        let desk = Desk::new();
        let line = DeviceLine::with(desk.clone(), MS * 100, MS * 300, MS * 100);
        line.play(&[0.5; 24_000], 24_000, 0);
        let start = Instant::now();
        while line.is_playing() && start.elapsed() < MS * 2_000 {
            desk.0.lock().unwrap().lost.drain(..).for_each(|it| it());
            thread::sleep(MS);
        }
        assert!(!line.is_playing());
        assert!(desk.opened().0 <= 2, "{:?}", desk.opened());
    }

    #[test]
    fn listens_until_told_to_stop() {
        let desk = Desk::new();
        let line = desk.line();
        let ((first, to_first), (second, to_second)) = (ear(), ear());
        line.listen(false, to_first).unwrap();
        desk.say(&[0.5; 4_800], 48_000);
        line.listen(false, to_second).unwrap();
        assert_eq!(first.lock().unwrap().len(), 1_600);
        desk.say(&[0.5; 4_800], 48_000);
        // Another microphone takes over in the middle.
        desk.plug_in(None, Some(("headset", 16_000)));
        desk.say(&[0.5; 1_600], 16_000);
        line.stop_listening();
        assert_eq!((first.lock().unwrap().len(), second.lock().unwrap().len()), (1_600, 3_200));
        assert_eq!(desk.is_open(), (false, false));
        assert_eq!(Arc::strong_count(&second), 1);
    }

    /// Nothing but this, a tenth of a second long at 48 kHz.
    fn tenth(value: f32) -> Vec<f32> {
        vec![value; 4_800]
    }

    #[test]
    fn a_microphone_that_stands_by_is_ready_at_once() {
        let desk = Desk::new();
        let line = DeviceLine::with(desk.clone(), MS * 10, STALL, REST);
        line.stand_by(true);
        (0..10).for_each(|it| desk.say(&tenth(it as f32 / 10.0), 48_000));
        let (first, heard) = ear();
        let before = line.listen(false, heard).unwrap();
        // It has the last 450 ms from before, and goes on without a gap.
        assert_eq!(before.len(), BEFORE);
        assert!((before[400] - 0.5).abs() < 0.01 && (before[BEFORE - 100] - 0.9).abs() < 0.01, "{}", before[400]);
        desk.say(&tenth(0.9), 48_000);
        line.stop_listening();
        assert_eq!((first.lock().unwrap().len(), Arc::strong_count(&first)), (1_600, 1));
        // The next one has nothing of the last one.
        desk.say(&tenth(0.2), 48_000);
        let (second, heard) = ear();
        let before = line.listen(false, heard).unwrap();
        assert_eq!((before.len(), second.lock().unwrap().len(), desk.opened().1), (1_600, 0, 1));
        line.stop_listening();
        // A call starts anew, and afterwards it's kept ready again.
        assert_eq!(line.listen(true, Box::new(|_| {})), Ok(vec![]));
        assert_eq!(desk.opened().1, 2);
        line.stop_listening();
        wait("the microphone", || desk.opened().1 == 3 && desk.is_open().1);
        line.stand_by(false);
        wait("the microphone to close", || !desk.is_open().1);
        let (all, heard) = ear();
        assert_eq!(line.listen(false, heard), Ok(vec![]));
        desk.say(&tenth(0.5), 48_000);
        line.stop_listening();
        assert_eq!((all.lock().unwrap().len(), desk.is_open().1), (1_600, false));
    }

    #[test]
    fn a_microphone_only_stands_by_where_nobody_minds() {
        let desk = Desk::new();
        let line = desk.line();
        line.stand_by(true);
        wait("the microphone", || desk.is_open().1);
        // It would keep the computer awake.
        desk.0.lock().unwrap().is_user_away = true;
        wait("the microphone to close", || !desk.is_open().1);
        line.listen(false, Box::new(|_| {})).unwrap();
        thread::sleep(MS * 50);
        assert!(desk.is_open().1, "a recording goes on");
        line.stop_listening();
        wait("the microphone to close", || !desk.is_open().1);
        desk.0.lock().unwrap().is_user_away = false;
        wait("the microphone", || desk.is_open().1);
        // Over Bluetooth, music would sound like a phone call.
        desk.plug_in(None, Some(("headset", 24_000)));
        wait("the microphone to close", || !desk.is_open().1);
        let (all, heard) = ear();
        line.listen(false, heard).unwrap();
        desk.say(&[0.5; 2_400], 24_000);
        line.stop_listening();
        wait("the microphone to close", || !desk.is_open().1);
        assert_eq!(all.lock().unwrap().len(), 1_600);
    }

    #[test]
    fn cutting_in_leaves_out_what_the_bot_just_said() {
        let desk = Desk::new();
        let line = DeviceLine::with(desk.clone(), MS * 10, STALL, REST);
        line.stand_by(true);
        line.play(&[0.5; 24_000], 24_000, 0);
        desk.play(100, 48_000);
        (0..5).for_each(|_| desk.say(&tenth(0.5), 48_000));
        line.stop_playing();
        let (all, heard) = ear();
        let before = line.listen(false, heard).unwrap();
        assert_eq!((before.len(), loudness(&before) < -100.0), (BEFORE, true));
        // Its last sound is still on its way through the room.
        desk.say(&tenth(0.5), 48_000);
        thread::sleep(MS * 250);
        desk.say(&tenth(0.3), 48_000);
        line.stop_listening();
        let all = all.lock().unwrap();
        assert!(loudness(&all[..1_500]) < -100.0 && loudness(&all[1_700..]) > -12.0);
    }

    #[test]
    fn a_microphone_can_be_missing_or_come_back() {
        let desk = Desk::new();
        let line = desk.line();
        desk.plug_in(None, None);
        assert_eq!(line.listen(true, Box::new(|_| {})), Err("No microphone.".into()));
        line.stop_listening();
        desk.plug_in(None, Some(("headset", 16_000)));
        let (all, heard) = ear();
        line.listen(true, heard).unwrap();
        desk.plug_in(None, None);
        desk.0.lock().unwrap().lost.drain(..).for_each(|it| it());
        wait("the microphone to close", || !desk.is_open().1);
        desk.plug_in(None, Some(("built in", 48_000)));
        desk.say(&[0.5; 4_800], 48_000);
        line.stop_listening();
        assert_eq!(all.lock().unwrap().len(), 1_600);
    }

    #[test]
    #[ignore = "opens this computer's speakers, but only plays silence"]
    fn real_speakers_play_silence() {
        let (line, start) = (DeviceLine::new(), Instant::now());
        line.play(&[0.0; 12_000], 24_000, 3);
        wait("the first sound", || line.reached() == Some(3));
        println!("{:?}: first heard after {} ms", Real.speakers(), start.elapsed().as_millis());
        wait("the sound to be heard", || !line.is_playing());
        println!("all heard after {} ms", start.elapsed().as_millis());
        let start = Instant::now();
        line.play(&[0.0; 4_410], 44_100, 4);
        wait("the next sound", || line.reached() == Some(4));
        println!("first 44.1 kHz audio after {} ms", start.elapsed().as_millis());
        wait("the 44.1 kHz sound to finish", || !line.is_playing());
    }

    /// Something like speech: tones that glide and come in bursts.
    fn voice(seed: f32, seconds: usize, rate: usize) -> Vec<f32> {
        let mut turn = 0.0;
        let sample = |it: usize| {
            let time = it as f32 / rate as f32;
            let pitch = 130.0 * seed + 40.0 * (time * 2.3 * seed).sin();
            turn += pitch / rate as f32;
            let burst = (time * 3.1 * seed).sin().max(0.0) * (time * 11.0).sin().abs();
            (1..20).map(|tone| (turn * tone as f32 * std::f32::consts::TAU).sin() / tone as f32).sum::<f32>() * burst * 0.2
        };
        (0..seconds * rate).map(sample).collect()
    }

    #[test]
    fn a_call_does_not_hear_the_bot_but_does_hear_the_user() {
        let mut noise = 1_u32;
        let mut noise = move || {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            noise as f32 / u32::MAX as f32 - 0.5
        };
        let mut run = |is_call: bool, has_user: bool| {
            let mut cleaner = Cleaner::new(is_call);
            let (bot, user) = (voice(1.0, 8, 48_000), voice(1.7, 8, 48_000));
            let mut result = vec![];
            for at in 0..bot.len() / 480 {
                // The microphone starts before the speakers do.
                if at >= 50 {
                    cleaner.played(&bot[at * 480..][..480], 48_000);
                }
                let room = |it: usize| {
                    let echo = |after: usize, part: f32| if it >= after + 24_000 { bot[it - after].tanh() * part } else { 0.0 };
                    echo(2_880, 0.5) + echo(4_500, 0.15) + echo(6_900, 0.07)
                };
                let sound: Vec<f32> = (at * 480..at * 480 + 480)
                    .map(|it| room(it) + noise() * 0.004 + if has_user && it > 240_000 { user[it] * 0.5 } else { 0.0 })
                    .collect();
                result.extend(cleaner.heard(&sound, 48_000));
            }
            result.split_off(RATE * 5 + RATE / 10)
        };
        let (raw, clean) = (loudness(&run(false, false)), loudness(&run(true, false)));
        assert!(raw - clean > 25.0, "the bot got only {:.0} dB softer", raw - clean);
        let user = loudness(&run(true, true));
        assert!(user - clean > 15.0, "the user is only {:.0} dB louder than what's left of the bot", user - clean);
    }
}
