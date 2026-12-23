//! Moves the bots from one home to another.
//!
//! The new home first gets everything and says that it has saved it. Until then the old one changes nothing, so whatever
//! goes wrong ends the move there. Then the old home gives its bots away, which it does in one save, and only after that
//! the new one lets them live there. So they never live in both, and no round runs twice.
//!
//! In between they live in neither. `homes.json` says so from before that until it's over, and this goes on asking both
//! homes until each has said how it ended, also after a restart.

use std::{
    sync::{Arc, Weak},
    time::Duration,
};

use futures_util::{
    FutureExt,
    future::{BoxFuture, join, ready},
};
use guccibot_link::HomeId;
use log::info;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::time::sleep;

use super::{
    Current, Inside,
    state::{Moving, Progress, Standing, Task},
    visit::{Reply, What},
};
use crate::{
    engine::Outcome,
    kept::Move,
    moving::{Look, Opened, Packed, Step},
    say,
};

/// How long to wait before a home that didn't answer is asked again.
const AGAIN: Duration = Duration::from_secs(3);

/// Who goes on with a move. The homes can end while it does, so it only borrows them.
struct Mover {
    homes: Weak<Inside>,
    a_move: Move,
}

fn read<T: DeserializeOwned>(answer: Value) -> Outcome<T> {
    serde_json::from_value(answer).map_err(|_| say::FAILED.into())
}

fn place(id: Option<HomeId>) -> Current {
    id.map_or(Current::This, Current::Home)
}

impl Inside {
    /// Has a home do this. It's asked right away, whether or not this is awaited.
    fn step(&self, home: Option<HomeId>, step: &Step) -> BoxFuture<'static, Outcome> {
        let Some(id) = home else {
            let Some(host) = &self.host else { return ready(Err(say::NOT_A_HOME.into())).boxed() };
            return host.step(step.clone());
        };
        let (answer, name) = (self.order(id, What::Ask("move_step".into(), json!(step), true)), self.place_name(home));
        async move {
            match answer.await {
                Ok(Reply::Json(answer)) => Ok(answer),
                Ok(Reply::Bytes(_)) => Err(say::FAILED.into()),
                Err(why) if why == say::NOT_KNOWN => Err(say::update_to_move(&name)),
                Err(why) => Err(why),
            }
        }
        .boxed()
    }

    fn place_name(&self, home: Option<HomeId>) -> String {
        match home {
            Some(id) => self.name_of(id).unwrap_or_else(|| "your home".into()),
            None => self.me().name,
        }
    }

    /// The homes that the page means.
    fn ends(&self, with: &Value) -> Outcome<(Option<HomeId>, Option<HomeId>)> {
        let end = |name: &str| match with[name].as_str().ok_or(say::NOT_WHOLE)? {
            "this" => self.host.as_ref().map(|_| None).ok_or_else(|| say::NOT_A_HOME.to_string()),
            id => {
                let id: HomeId = id.parse().map_err(|_| say::FORGOTTEN)?;
                self.lock().find(&id).map(|_| Some(id)).ok_or_else(|| say::FORGOTTEN.into())
            }
        };
        let (from, to) = (end("from")?, end("to")?);
        if from == to { Err(say::NOT_WHOLE.into()) } else { Ok((from, to)) }
    }

    /// What the page tells the user before they decide.
    pub(super) async fn look_at_move(&self, with: &Value) -> Outcome {
        let (from, to) = self.ends(with)?;
        let (old, new) = join(self.step(from, &Step::Look), self.step(to, &Step::Look)).await;
        let (mut old, new) = (read::<Look>(old?)?, read::<Look>(new?)?);
        old.services.retain(|service| !new.ready.contains(service));
        let mut look = json!(old);
        look["otherClock"] = json!(old.has_rounds && old.clock != new.clock);
        Ok(look)
    }

    /// Begins a move. How it goes is told in `moving`.
    pub(super) fn move_bots(&self, with: &Value) -> Outcome<()> {
        let (from, to) = self.ends(with)?;
        if self.file.get().moving.is_some() {
            return Err(say::MOVE_GOING.into());
        }
        let number = || getrandom::u64().expect("the system has random numbers");
        let a_move = Move { id: format!("{:016x}{:016x}", number(), number()), from, to };
        let partly = with["partly"] == true;
        self.change(|state| {
            if state.moving.as_ref().is_some_and(|moving| !moving.progress.is_over()) {
                return Err(say::MOVE_GOING.into());
            }
            let mover = Mover { homes: self.this.clone(), a_move: a_move.clone() };
            state.moving =
                Some(Moving { a_move, progress: Progress::Packing, _task: Task(tokio::spawn(mover.run(partly)).abort_handle()) });
            Ok(())
        })
    }

    /// Goes on with a move from before the app was closed.
    pub(super) fn go_on_moving(&self, state: &mut super::State, a_move: Move) {
        let mover = Mover { homes: self.this.clone(), a_move: a_move.clone() };
        let task = tokio::spawn(async move { mover.settle(say::MOVE_CLOSED.into()).await });
        state.moving = Some(Moving { a_move, progress: Progress::Finishing, _task: Task(task.abort_handle()) });
    }

    /// The user has read how it ended, or doesn't want it any more. After the bots left it can't be stopped.
    pub(super) fn end_move(&self) -> Outcome<()> {
        let stopped = self.change(|state| match &state.moving {
            Some(moving) if matches!(moving.progress, Progress::Finishing | Progress::Waiting { .. }) => {
                Err(say::MOVE_FINISHING.to_string())
            }
            _ => Ok(state.moving.take()),
        })?;
        if let Some(moving) = stopped.filter(|moving| !moving.progress.is_over()) {
            tokio::spawn(self.end_both(&moving.a_move));
        }
        Ok(())
    }

    fn end_both(&self, a_move: &Move) -> impl Future<Output = ()> + use<> {
        let end = Step::End { id: a_move.id.clone(), moved: false };
        let ends = join(self.step(a_move.to, &end), self.step(a_move.from, &end));
        async { _ = ends.await }
    }

    /// The user forgets this home. Bots that were on their way there and never said that they arrived stay here.
    pub(super) async fn give_up_move(&self, home: HomeId) -> Outcome<()> {
        let moving = self.lock().moving.as_ref().map(|moving| moving.a_move.clone());
        let Some(a_move) = moving.filter(|it| it.from == Some(home) || it.to == Some(home)) else { return Ok(()) };
        // A home that can be reached soon says how it ended. This is for one that's gone for good.
        let is_there = self.lock().find(&home).is_some_and(|entry| matches!(entry.standing, Standing::Connected { .. }));
        let has_left = self.file.get().moving.is_some();
        if has_left && (is_there || a_move.from.is_some()) {
            return Err(say::MOVE_FINISHING.into());
        }
        // Whoever goes on with it stops first, so that it can't open them there any more.
        self.change(|state| state.moving = None);
        self.step(a_move.from, &Step::End { id: a_move.id.clone(), moved: false }).await?;
        self.file.change(|file| file.moving = None)
    }
}

impl Mover {
    fn homes(&self) -> Outcome<Arc<Inside>> {
        self.homes.upgrade().ok_or_else(|| say::FAILED.into())
    }

    fn step(&self, home: Option<HomeId>, step: &Step) -> BoxFuture<'static, Outcome> {
        match self.homes() {
            Ok(homes) => homes.step(home, step),
            Err(why) => ready(Err(why)).boxed(),
        }
    }

    /// Fails when the user stopped the move meanwhile.
    fn show(&self, progress: Progress) -> Outcome<()> {
        self.homes()?.change(|state| {
            let moving = state.moving.as_mut().filter(|moving| moving.a_move.id == self.a_move.id);
            moving.map(|moving| moving.progress = progress).ok_or_else(|| say::FAILED.into())
        })
    }

    async fn run(self, partly: bool) {
        if let Err(why) = self.hand_over(partly).await {
            info!("The bots weren't moved: {why}");
            if let Ok(end) = self.homes().map(|homes| homes.end_both(&self.a_move)) {
                end.await;
            }
            _ = self.show(Progress::Failed { why });
            return;
        }
        let Move { id, from, to } = self.a_move.clone();
        let Ok(name) = self.homes().map(|homes| homes.place_name(to)) else { return };
        let left = self.step(from, &Step::Leave { id, to: name }).await;
        self.settle(left.err().unwrap_or_else(|| say::FAILED.into())).await;
    }

    /// Brings all of it to the new home, and has it say that it's saved. Nothing has changed in the old one after this.
    async fn hand_over(&self, partly: bool) -> Outcome<()> {
        let Move { id, from, to } = self.a_move.clone();
        let packed: Packed = read(self.step(from, &Step::Pack { id: id.clone(), partly }).await?)?;
        let mut at = 0;
        while at < packed.size {
            self.show(Progress::Sending { part: at as f64 / packed.size as f64 })?;
            let text: String = read(self.step(from, &Step::Read { id: id.clone(), at }).await?)?;
            if text.is_empty() {
                return Err(say::FAILED.into());
            }
            let next = at + text.len();
            self.step(to, &Step::Write { id: id.clone(), at, text }).await?;
            at = next;
        }
        self.show(Progress::Sending { part: 1.0 })?;
        self.step(to, &Step::Save { id, packed }).await?;
        // From here on the user can't stop it, and it goes on after a restart.
        self.show(Progress::Finishing)?;
        self.homes()?.file.change(|file| file.moving = Some(self.a_move.clone()))
    }

    /// Asks until it's certain how it ended. `why` is for when the bots never left.
    async fn settle(&self, why: String) {
        let ended = loop {
            match self.try_to_settle(&why).await {
                Ok(ended) => break ended,
                Err(why) => {
                    if self.show(Progress::Waiting { why }).is_err() {
                        return;
                    }
                }
            }
            sleep(AGAIN).await;
        };
        let Ok(homes) = self.homes() else { return };
        if matches!(ended, Progress::Done { .. }) && homes.lock().current == place(self.a_move.from) {
            _ = homes.go(place(self.a_move.to));
        }
        _ = self.show(ended);
    }

    /// Fails while one of the homes doesn't answer.
    async fn try_to_settle(&self, why: &str) -> Outcome<Progress> {
        let Move { id, from, to } = self.a_move.clone();
        let end = |moved| Step::End { id: id.clone(), moved };
        let has_left: bool = read(self.step(from, &Step::HasLeft { id: id.clone() }).await?)?;
        let opened =
            if has_left { read(self.step(to, &Step::Open { id: id.clone() }).await?)? } else { Opened::Not { why: why.into() } };
        let ended = match opened {
            Opened::Here { missing } => {
                // They live there now. This only tidies up.
                _ = join(self.step(from, &end(true)), self.step(to, &end(true))).await;
                Progress::Done { missing }
            }
            Opened::Not { why } => {
                // The new home first, so that it can't open them once they live in the old one again.
                self.step(to, &end(false)).await?;
                self.step(from, &end(false)).await?;
                Progress::Failed { why }
            }
        };
        self.homes()?.file.change(|file| file.moving = None)?;
        Ok(ended)
    }
}

impl Serialize for Moving {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut shown = json!(self.progress);
        (shown["from"], shown["to"]) = (json!(place(self.a_move.from)), json!(place(self.a_move.to)));
        shown.serialize(to)
    }
}
