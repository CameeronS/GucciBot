//! The devices the bots are used from. Each has a seat with what is only its own: the chat it has open, what's typed
//! there and not sent yet, its call, and how its user likes things. The seat stays when the device leaves.

use std::{
    cell::{Ref, RefCell, RefMut},
    collections::HashMap,
    mem,
    ops::Deref,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    rc::Rc,
    sync::{Arc, Mutex},
};

use guccibot_core::{Error, Result, overview::Contact, speed::Speed};
use jiff::Timestamp;
use serde_json::Value;
use tokio::{
    sync::mpsc,
    task::{AbortHandle, yield_now},
};

use super::{
    Bots, Change, Chat, Doing, FarWord, Work,
    listening::{Call, Listener},
    phase::seen,
    senses::{NOTHING_HERE, Senses},
    settings::Likes,
    shortcut,
};
use crate::{
    speech::{Far, Near, Silent, Speech, Take},
    view::{Activity, AskId, Draft, Glance, Phase, View},
};

const NOT_READY: &str = "I'm still getting ready.";

/// The same for a device each time it sits down.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DeviceId {
    /// The computer that the home is on.
    Home,
    /// Another one, by the id that the home knows it by.
    Linked(String),
}

/// A device's place, for as long as the home runs.
pub(super) struct Sitting {
    pub id: DeviceId,
    own: RefCell<Own>,
    /// One that hears, says and shows nothing while the device is gone.
    device: RefCell<Rc<Device>>,
    /// What the device hears and says.
    speech: RefCell<Rc<dyn Speech>>,
}

/// The device itself, from when it sits down until it leaves.
pub(super) struct Device {
    pub senses: Senses,
    tell: Box<dyn Fn(Change)>,
    /// What it shows, for any thread to look at. None once it's gone.
    shown: Option<Arc<Mutex<View>>>,
    /// Held while changing the hotkey, so that happens one change after the other.
    pub keys: tokio::sync::Mutex<()>,
}

/// What a seat has that no other one sees.
pub(super) struct Own {
    /// The bot its user talks to.
    pub current: String,
    pub glance: Option<Glance>,
    /// For the bot they talk to, and the thread it's for.
    pub draft: Draft,
    pub contact: Option<Contact>,
    /// The same for the other bots.
    pub drafts: HashMap<String, (Draft, Option<Contact>)>,
    pub problem: Option<String>,
    /// Whether the chat window is in front, so the user sees what the bot says.
    pub is_looking: bool,
    /// These two and the bot's work make up the phase. See `phase`.
    pub doing: Option<Doing>,
    /// The number of that.
    pub turn: u64,
    /// Whether the call has the microphone, so they can start talking.
    pub is_on_the_line: bool,
    /// What the user listens to, or imports. A turn is its bot's.
    pub task: Option<AbortHandle>,
    /// Gets the rest ready once there's a voice and ears.
    pub preparing: Option<AbortHandle>,
    /// What the user records with the hotkey or for the draft, until its words are there.
    pub recording: Option<Take>,
    /// Goes on alongside every reply.
    pub call: Option<Call>,
    pub last_take: Take,
    pub is_hands_free: bool,
    pub is_muted: bool,
    /// Changes only by [`Here::hears_them`] and [`Here::hears_nobody`].
    is_hearing_speech: bool,
    pub is_locked: bool,
    /// Whether the device can make out words, or why not. The same goes for the mouth.
    pub ears: Result<()>,
    pub mouth: Result<()>,
    /// How the bot they talk to sounds.
    pub voice: String,
    pub speed: Speed,
    pub has_microphone: bool,
    /// Whether they talk to the bots of another home, which takes the microphone for that.
    pub is_elsewhere: bool,
    pub has_hotkey: bool,
    pub launch_at_login: bool,
    /// The bot the user asked for, once the current one is done talking.
    pub put_through: Option<String>,
    /// What a bot last asked them here: aloud, or on the screen as they began to talk. What they say can only answer that.
    pub asked: Option<AskId>,
    /// What to say in a call about the news other bots got, with the bot.
    pub mentions: Vec<(String, String)>,
    pub round_speech: Vec<(String, String, String)>,
    /// When the user last picked whom they talk to.
    pub last_passed_on: Timestamp,
    pub likes: Likes,
}

impl Own {
    fn new(current: String, likes: Likes) -> Self {
        Self {
            current,
            glance: None,
            draft: Draft::default(),
            contact: None,
            drafts: HashMap::new(),
            problem: None,
            is_looking: false,
            doing: None,
            turn: 0,
            is_on_the_line: false,
            task: None,
            preparing: None,
            recording: None,
            call: None,
            last_take: 0,
            is_hands_free: false,
            is_muted: false,
            is_hearing_speech: false,
            is_locked: false,
            ears: Err(Error::new(NOT_READY)),
            mouth: Err(Error::new(NOT_READY)),
            voice: String::new(),
            speed: Speed::default(),
            has_microphone: true,
            is_elsewhere: false,
            has_hotkey: true,
            launch_at_login: false,
            put_through: None,
            asked: None,
            mentions: vec![],
            round_speech: vec![],
            last_passed_on: Timestamp::MIN,
            likes,
        }
    }

    /// The bot whose chat its window shows. During a call the user can be talking to another one.
    pub fn shown(&self) -> &str {
        self.glance.as_ref().map_or(&self.current, |glance| &glance.bot)
    }

    pub fn shows(&self, bot: &str) -> bool {
        self.current == bot || self.shown() == bot
    }

    /// Whether someone is talking in the call, and the bot listens to them.
    pub fn is_hearing_speech(&self) -> bool {
        self.is_hearing_speech
    }

    /// Whether the user is on the phone with this bot, so that they hear what it says.
    pub fn talks_with(&self, bot: &str) -> bool {
        self.is_hands_free && self.current == bot
    }

    pub fn draft_of(&mut self, bot: &str) -> Option<&mut Draft> {
        if bot == self.current { Some(&mut self.draft) } else { self.drafts.get_mut(bot).map(|(draft, _)| draft) }
    }

    pub fn all_drafts(&mut self) -> impl Iterator<Item = &mut Draft> {
        self.drafts.values_mut().map(|(draft, _)| draft).chain([&mut self.draft])
    }

    /// Opens this bot's chat here, with what was typed there before.
    pub fn turn_to(&mut self, bot: &str) {
        let (draft, contact) = self.drafts.remove(bot).unwrap_or_default();
        let (draft, before) = (mem::replace(&mut self.draft, draft), mem::replace(&mut self.contact, contact));
        // Remember which thread a draft is for, but don't go back to one without a draft.
        let destination = before.filter(|_| !draft.is_empty() || draft.is_importing());
        let old = mem::replace(&mut self.current, bot.into());
        self.drafts.insert(old, (draft, destination));
        (self.put_through, self.problem, self.glance) = (None, None, None);
    }

    /// Nothing is going on, apart from a call.
    pub fn rests(&mut self) {
        self.stops_doing();
        self.is_on_the_line = self.call.is_some();
    }

    /// Getting ready goes on, whatever the user does meanwhile.
    pub fn stops_doing(&mut self) {
        self.doing.take_if(|doing| !matches!(doing, Doing::Loading(_)));
    }
}

impl Sitting {
    pub fn new(id: DeviceId, current: String, likes: Likes) -> Self {
        Self {
            id,
            own: RefCell::new(Own::new(current, likes)),
            device: RefCell::new(Rc::new(Device::gone())),
            speech: RefCell::new(Rc::new(Silent)),
        }
    }

    pub fn own(&self) -> Ref<'_, Own> {
        self.own.borrow()
    }

    pub fn change_own(&self) -> RefMut<'_, Own> {
        self.own.borrow_mut()
    }

    /// Only for right now. It should end when the device leaves.
    pub fn speech(&self) -> Rc<dyn Speech> {
        self.speech.borrow().clone()
    }

    /// Whether that's this one, and no other took its place.
    fn has_speech(&self, far: &Rc<Far>) -> bool {
        ptr::addr_eq(Rc::as_ptr(&self.speech.borrow()), Rc::as_ptr(far))
    }

    pub fn is_here(&self) -> bool {
        self.device.borrow().shown.is_some()
    }
}

impl Device {
    fn new(senses: Senses, tell: Box<dyn Fn(Change)>, shown: Option<Arc<Mutex<View>>>) -> Self {
        Self { senses, tell, shown, keys: Default::default() }
    }

    fn gone() -> Self {
        Self::new(Senses::none(), Box::new(|_| ()), None)
    }

    pub fn tell(&self, change: Change) {
        (self.tell)(change);
    }
}

/// The home as one device uses it. Work that no device asked for has only the [`Bots`].
#[derive(Clone)]
pub(super) struct Here {
    pub bots: Rc<Bots>,
    pub seat: Rc<Sitting>,
}

impl Deref for Here {
    type Target = Rc<Bots>;

    fn deref(&self) -> &Rc<Bots> {
        &self.bots
    }
}

impl Here {
    /// For looking. Never keep this, or what `change_own` gives, across an await.
    pub fn own(&self) -> Ref<'_, Own> {
        self.seat.own()
    }

    /// For changing something, which the device's screens then show.
    pub fn change_own(&self) -> RefMut<'_, Own> {
        self.changed.notify_one();
        self.seat.change_own()
    }

    pub fn current(&self) -> String {
        self.own().current.clone()
    }

    pub fn device(&self) -> Rc<Device> {
        self.seat.device.borrow().clone()
    }

    /// Only this device hears of it.
    pub fn tell(&self, change: Change) {
        self.device().tell(change);
    }

    /// Shows this trouble here, and on no other device.
    pub fn problem(&self, why: impl Into<String>) {
        self.change_own().problem = Some(why.into());
    }

    pub fn is(&self, other: &Rc<Sitting>) -> bool {
        Rc::ptr_eq(&self.seat, other)
    }

    /// Whether its user talks to this bot now. They may have gone on to another one since they asked for something.
    pub fn is_at(&self, bot: &str) -> bool {
        self.own().current == bot
    }

    pub fn phase(&self) -> Phase {
        let (state, own) = (self.now(), self.own());
        seen(&state.start, state.work_of(&own.current), own.doing.as_ref(), own.is_on_the_line)
    }

    /// Whether neither the user nor the bot is doing anything.
    pub fn is_quiet(&self) -> bool {
        let phase = self.phase();
        let own = self.own();
        phase == Phase::Ready || phase == Phase::Listening && own.is_on_the_line && !own.is_hearing_speech && own.doing.is_none()
    }

    /// Someone began to talk in the call.
    pub fn hears_them(&self) {
        self.change_own().is_hearing_speech = true;
    }

    /// They're done talking, or can't be heard any more. However that comes about, it goes through here, and then whatever
    /// waited for it goes on. That's after what the caller does next, such as having the bot reply.
    pub fn hears_nobody(&self) {
        if !self.own().is_hearing_speech {
            return;
        }
        self.change_own().is_hearing_speech = false;
        let bots = self.bots.clone();
        self.spawn(async move { bots.speak_up_when_quiet() });
    }

    /// The other devices with this bot's chat open.
    pub fn others_at(&self, bot: &str) -> Vec<Here> {
        self.seats_at(bot).into_iter().filter(|here| !here.is(&self.seat)).collect()
    }

    /// Whether another device waits for what this bot does in its chat now.
    pub fn is_for_another(&self, bot: &str) -> bool {
        let state = self.now();
        let turn = state.chats.get(bot).filter(|chat| chat.work.is_some()).and_then(|chat| chat.turn.as_ref());
        turn.is_some_and(|turn| !turn.is_stopped.get() && !self.is(&turn.seat) && turn.seat.own().current == bot)
    }

    /// The bot does this in its chat, for this device. Another one there sees it too.
    pub fn works(&self, bot: &str, work: Work) {
        if self.is_at(bot) {
            self.change_own().doing.take_if(|doing| matches!(doing, Doing::MakingOut | Doing::Speaking));
        }
        self.change().chat(bot).work = Some(work);
    }

    pub fn does(&self, doing: Doing) {
        let own = &mut *self.change_own();
        if own.doing.replace(doing).is_none() {
            own.turn = self.next_turn();
        }
    }

    /// The number of what Stop would end here.
    pub fn turn_now(&self) -> Option<u64> {
        let (state, own) = (self.now(), self.own());
        let chat = state.chats.get(&own.current).filter(|chat| chat.work.is_some());
        let turn = chat.and_then(|chat| chat.turn.as_ref()).map(|turn| turn.number);
        turn.or_else(|| own.doing.is_some().then_some(own.turn)).or_else(|| state.turn_followed(&own.current))
    }

    /// Whether the turn that the user saw is still the one here.
    pub fn goes_on(&self, turn: Option<u64>) -> bool {
        turn.is_some() && turn == self.turn_now()
    }

    /// The bot is done with that. Whatever has been waiting for it comes next.
    pub fn finish(&self, bot: &str) {
        self.change().chat(bot).work = None;
        if self.own().current == bot {
            self.settle();
        }
        self.others_at(bot).iter().filter(|here| here.is_quiet()).for_each(Here::settle);
    }

    /// Shows the device what changed since the last time. Returns whether anything did.
    pub fn show(&self) -> bool {
        self.seat.speech().know(self.moment());
        let device = self.device();
        let Some(shown) = &device.shown else { return false };
        let view = self.draw();
        let before = mem::replace(&mut *shown.lock().unwrap(), view.clone());
        if view == before {
            return false;
        }
        super::trace::changes(&before, &view);
        device.tell(Change::View(Box::new(view)));
        true
    }

    /// Windows that open later still get it, but nobody hears of it.
    pub fn note_typed(&self, text: &str) {
        if let Some(shown) = &self.device().shown {
            shown.lock().unwrap().draft.text = text.into();
        }
    }

    /// What this device should show now.
    pub fn draw(&self) -> View {
        let (phase, turn) = (self.phase(), self.turn_now());
        let state = &mut *self.state.borrow_mut();
        let own = &*self.own();
        let mut home = state.view.clone();
        home.roster.choose(&own.current);
        for (id, chat) in state.chats.iter().filter(|(_, chat)| chat.work == Some(Work::Thinking) || chat.is_typing()) {
            if *id != own.current {
                home.activity.entry(id.clone()).or_insert(Activity::Working);
                home.steps.extend(chat.step.map(|step| (id.clone(), step)));
            }
            if chat.is_typing() {
                let activity = home.activity.entry(id.clone()).or_insert(Activity::Typing);
                *activity = (*activity).max(Activity::Typing);
            }
        }
        for id in state.hearing.keys().chain(state.followed.keys()).filter(|id| state.is_followed(id)) {
            home.activity.entry(id.clone()).or_insert(Activity::Working);
        }
        let asking = state.chats.iter().filter(|(_, chat)| chat.asked.is_some() || chat.provider_question.is_some());
        for id in asking.map(|(id, _)| id).chain(state.secrets.iter().map(|request| &request.card.bot)) {
            home.activity.insert(id.clone(), Activity::Waiting);
        }
        let (model, models) = state.models_for(&own.current);
        let mut view = View {
            earlier: state.earlier(own.shown()),
            home,
            phase,
            lines: vec![],
            glance: own.glance.clone(),
            problem: own.problem.clone(),
            draft: own.draft.clone(),
            contact: own.contact.clone(),
            models,
            model,
            shortcut: shortcut::labels(&own.likes.shortcut).unwrap_or_default(),
            has_microphone: own.has_microphone,
            has_hotkey: own.has_hotkey,
            is_hands_free: own.is_hands_free,
            is_muted: own.is_muted,
            is_hearing_speech: own.is_hearing_speech,
            is_locked: own.is_locked,
            keeps_ready: own.likes.keeps_ready,
            can_steer: false,
            turn,
            current_step: None,
            pause: own.likes.pause,
            launch_at_login: own.launch_at_login,
            round_history: vec![],
            speaks_up: own.likes.speaks_up,
            shows_in_tray: own.likes.shows_in_tray,
            theme: own.likes.theme,
            app_icon: own.likes.app_icon,
            provider_question: None,
            secret: None,
            #[cfg(feature = "direct")]
            notion: None,
            proposed: None,
            asked: None,
        };
        state.show_chats(&mut view);
        state.show_reports(&self.setup, &mut view);
        view
    }

    /// The device left. What its user typed stays, and so does what its bot does for them.
    fn leave(&self) {
        let glance = self.lose_speech();
        self.change_own().is_looking = false;
        *self.seat.device.borrow_mut() = Rc::new(Device::gone());
        self.go_back_to(glance);
    }

    /// The device is on another computer, and hears and speaks there for as long as `words` can come.
    pub fn hear_afar(&self, say: impl Fn(Value) + 'static, mut words: mpsc::UnboundedReceiver<FarWord>) {
        let glance = self.lose_speech();
        self.go_back_to(glance);
        let far = Rc::new(Far::new(say));
        self.seat.speech.replace(far.clone());
        // Its app knows its keys, and says which they are.
        self.change_own().has_hotkey = false;
        if self.now().knows_models() {
            self.prepare();
        }
        let this = self.clone();
        self.spawn(async move {
            while let Some((word, _room)) = words.recv().await {
                if !this.seat.has_speech(&far) {
                    return;
                }
                let hear = || far.hear(word).into_iter().for_each(|word| this.came(word));
                if catch_unwind(AssertUnwindSafe(hear)).is_err() {
                    this.break_down();
                }
                // A slow link can bring several at once. Whoever waited for this one goes on before the next, as they
                // would have here.
                yield_now().await;
            }
            if this.seat.has_speech(&far) {
                let glance = this.lose_speech();
                this.go_back_to(glance);
            }
        });
    }

    /// Ends the call and what's being recorded, said or got ready. Returns what they saw during the call.
    fn lose_speech(&self) -> Option<Glance> {
        if self.phase().is_dictating() {
            self.discard_dictation();
        }
        self.stop_doing();
        self.leave_call();
        self.stop_talking();
        let glance = {
            let own = &mut *self.change_own();
            if let Some(preparing) = own.preparing.take() {
                preparing.abort();
            }
            (own.is_hands_free, own.is_muted, own.is_locked) = (false, false, false);
            (own.doing, own.is_on_the_line) = (None, false);
            (own.ears, own.mouth) = (Err(Error::new(NOT_READY)), Err(Error::new(NOT_READY)));
            own.glance.take()
        };
        self.seat.speech.replace(Rc::new(Silent));
        glance
    }

    /// The call is over, so they come back to the chat they saw. The bot they talked to may still be at it.
    fn go_back_to(&self, glance: Option<Glance>) {
        if let Some(glance) = glance.filter(|_| self.now().work_of(&self.current()).is_none()) {
            _ = self.choose(&glance.bot);
        }
        // Something may have waited until they were done talking.
        self.speak_up_when_quiet();
    }
}

impl Bots {
    /// Has a device sit down, in the seat it had if it was here before. Returns where its view will be.
    pub(super) fn sit(self: &Rc<Self>, id: DeviceId, senses: Senses, tell: impl Fn(Change) + 'static) -> Arc<Mutex<View>> {
        let here = self.seat(&id).unwrap_or_else(|| self.new_seat(id));
        if here.seat.is_here() {
            here.leave();
        }
        {
            let notice = self.state.borrow_mut().notice.take();
            let own = &mut *here.change_own();
            own.launch_at_login = senses.launch_at_login.as_ref().is_some_and(|login| (login.is_on)());
            own.problem = notice.or(own.problem.take());
        }
        // Something to read while the home still starts.
        here.show_saved(&here.bot());
        if senses.load_voice.is_none() {
            here.change_own().mouth = Err(Error::new(NOTHING_HERE));
        }
        let near = Near::new(&senses, self.setup.models(), self.setup.second, Rc::new(Listener::new(&here)));
        here.seat.speech.replace(Rc::new(near));
        let shown = Arc::new(Mutex::new(here.draw()));
        *here.seat.device.borrow_mut() = Rc::new(Device::new(senses, Box::new(tell), Some(shown.clone())));
        if self.now().knows_models() {
            here.prepare();
        }
        if self.now().is_up() {
            here.open();
        }
        // The first look already says that it's getting ready.
        *shown.lock().unwrap() = here.draw();
        shown
    }

    /// `shown` tells it from the same device that sat down again meanwhile.
    pub(super) fn leave(self: &Rc<Self>, id: &DeviceId, shown: &Arc<Mutex<View>>) {
        let here = self.seat(id).filter(|here| here.device().shown.as_ref().is_some_and(|now| Arc::ptr_eq(now, shown)));
        if let Some(here) = here {
            here.leave();
        }
    }

    pub(super) fn seat(self: &Rc<Self>, id: &DeviceId) -> Option<Here> {
        self.seats().into_iter().find(|here| here.seat.id == *id)
    }

    fn new_seat(self: &Rc<Self>, id: DeviceId) -> Here {
        let (bot, likes) = {
            let state = self.now();
            let saved = state.seat_saved(&id);
            let roster = &state.view.roster;
            let bot = saved.bot.filter(|bot| roster.get(bot).is_some()).unwrap_or_else(|| roster.current().id.clone());
            (bot, saved.likes)
        };
        let seat = Rc::new(Sitting::new(id, bot, likes));
        self.seats.borrow_mut().push(seat.clone());
        Here { bots: self.clone(), seat }
    }

    pub(super) fn seats(self: &Rc<Self>) -> Vec<Here> {
        self.seats.borrow().iter().map(|seat| Here { bots: self.clone(), seat: seat.clone() }).collect()
    }

    /// The seats whose user talks to this bot. The ones in a call come first, and devices that left last.
    pub(super) fn seats_at(self: &Rc<Self>, bot: &str) -> Vec<Here> {
        let mut seats: Vec<_> = self.seats().into_iter().filter(|here| here.own().current == bot).collect();
        seats.sort_by_key(|here| (!here.own().is_hands_free, !here.seat.is_here()));
        seats
    }

    /// Forgets the seats of devices that aren't among these any more.
    pub(super) fn keep_only(self: &Rc<Self>, devices: &[String]) {
        let is_gone = |device: &String| !devices.contains(device);
        for here in self.seats() {
            if matches!(&here.seat.id, DeviceId::Linked(device) if is_gone(device)) {
                here.leave();
                self.seats.borrow_mut().retain(|seat| !here.is(seat));
            }
        }
        let is_saved = self.now().seats_saved.keys().any(is_gone);
        if is_saved {
            self.state.borrow_mut().seats_saved.retain(|device, _| !is_gone(device));
        }
        self.save();
    }

    /// The bot for what isn't about any one of them: the one the first device talks to.
    pub(super) fn first_open(&self) -> String {
        let first = self.seats.borrow().first().map(|seat| seat.own().current.clone());
        first.unwrap_or_else(|| self.now().view.roster.current().id.clone())
    }

    /// Whether anyone talks to this bot.
    pub(super) fn is_open(&self, bot: &str) -> bool {
        self.seats.borrow().iter().any(|seat| seat.own().current == bot)
    }

    /// Whether a window has this bot's chat open.
    pub(super) fn shows(&self, bot: &str) -> bool {
        self.seats.borrow().iter().any(|seat| seat.own().shows(bot))
    }

    /// Whether that chat has no turn of its own in it.
    pub(super) fn shows_at_rest(&self, bot: &str) -> bool {
        self.shows(bot) && matches!(self.now().work_of(bot), None | Some(Work::Opening))
    }

    /// Tells every device.
    pub(super) fn tell(&self, change: Change) {
        self.seats.borrow().iter().for_each(|seat| seat.device.borrow().tell(change.clone()));
    }

    /// Changes something at each of these seats.
    fn change_seats(&self, are_meant: impl Fn(&Own) -> bool, change: impl Fn(&mut Own)) {
        self.changed.notify_one();
        self.seats.borrow().iter().filter(|seat| are_meant(&seat.own())).for_each(|seat| change(&mut seat.own.borrow_mut()));
    }

    pub(super) fn change_all(&self, change: impl Fn(&mut Own)) {
        self.change_seats(|_| true, change);
    }

    /// At the seats whose user talks to this bot.
    pub(super) fn change_at(&self, bot: &str, change: impl Fn(&mut Own)) {
        self.change_seats(|own| own.current == bot, change);
    }

    /// For trouble that no single device asked for.
    pub(super) fn problem_everywhere(&self, why: impl Into<String>) {
        let why = why.into();
        self.change_all(|own| own.problem = Some(why.clone()));
    }

    /// For whoever has this bot's chat open.
    pub(super) fn problem_at(&self, bot: &str, why: impl Into<String>) {
        let why = why.into();
        self.change_at(bot, |own| own.problem = Some(why.clone()));
    }

    /// Lets go of the chats that nobody has open any more.
    pub(super) fn close_chats(&self) {
        let state = &mut *self.state.borrow_mut();
        state.chats.iter_mut().filter(|(bot, _)| !self.shows(bot)).for_each(|(_, chat)| Chat::close(chat));
    }
}
