//! Listens during a call: when someone begins to talk, whether they mean it, and when they're done.

use std::{mem, rc::Rc, sync::Arc, time::Duration};

use guccibot_core::{Error, Result, manners};
use jiff::{SignedDuration, Timestamp};
use tokio::time::timeout;

use super::{
    Moment, QUIET_CALL, Report, Stage,
    microphone::{LOST, Recording},
    mouth::Mouth,
    near::{Inside, NOT_READY, make_out},
};
use crate::{
    elsewhere,
    view::Pause,
    voice::{BLOCK, ENOUGH_VOICE, Ears, RATE, Step, TurnDetector},
};

/// Two minutes is plenty for one turn, and stops a noisy room from going on forever.
const TOO_LONG: usize = RATE * 120;

/// What the words so far are to the bot.
enum Meant {
    Nothing,
    /// Only something if the bot is done by now. The seat on the other computer knows.
    Perhaps(String),
    Surely(String),
}

/// What someone is saying in a call.
struct Words {
    ears: Arc<dyn Ears>,
    mouth: Rc<Mouth>,
    text: String,
    /// Whether it's really someone talking to the bot.
    is_sure: bool,
    /// How much of their voice came while the bot talked.
    overlap: f32,
    /// How loud the last person to say something was.
    usual: f32,
}

impl Pause {
    fn seconds(self) -> f64 {
        match self {
            Pause::Short => 0.75,
            Pause::Normal => 1.0,
            Pause::Long => 2.0,
        }
    }
}

impl Moment {
    fn is(&self, stage: Stage) -> bool {
        self.stage == stage
    }

    /// Whether the bot goes on when someone says this. While it talks, words have to be worth stopping for.
    pub fn goes_on_after(&self, words: &str) -> bool {
        match self.stage {
            Stage::Speaking => !manners::is_cutting_in(words),
            Stage::Thinking => manners::is_nod(words),
            _ => false,
        }
    }
}

impl Inside {
    /// Listens for as long as the call goes on, also while the bot thinks and talks.
    pub(super) async fn follow(&self, recording: Rc<Recording>, ears: Arc<dyn Ears>) {
        let take = recording.take;
        self.tell(match self.follow_turns(recording, ears).await {
            Ok(()) => Report::Quiet(take),
            Err(error) => Report::Failed(take, error.to_string()),
        });
        // The seat has it done by now, unless it's on another computer.
        self.stop_listening(take);
    }

    /// Until nobody has said anything for a long time.
    async fn follow_turns(&self, recording: Rc<Recording>, ears: Arc<dyn Ears>) -> Result<()> {
        let take = recording.take;
        let mouth = self.mouth().ok_or_else(|| Error::new(NOT_READY))?;
        let mut sound = self.microphone.open(recording).await?;
        self.tell(Report::Listening(take));
        let start = ears.clone();
        let mut turns = elsewhere(move || TurnDetector::new(start.sense())).await;
        let mut words = Words { ears, mouth, text: String::new(), is_sure: false, overlap: 0.0, usual: 0.25 };
        let (mut last_heard, mut unread) = (Timestamp::now(), 0);
        // How much voice it takes before the next check.
        let mut check_at = ENOUGH_VOICE;
        loop {
            // A lost microphone is silent until there's another one, and the call still has to end by itself.
            let piece = match timeout(self.second, sound.next()).await {
                Ok(piece) => piece.ok_or_else(|| Error::new(LOST))?,
                Err(_) => vec![],
            };
            if !piece.is_empty() {
                self.show_level(&piece);
            }
            turns.push(&piece);
            unread += piece.len();
            while unread >= BLOCK {
                unread -= BLOCK;
                let step;
                (turns, step) = elsewhere(move || {
                    let step = turns.next();
                    (turns, step)
                })
                .await;
                let Some(step) = step else { break };
                if step == Step::Started {
                    (check_at, words.overlap) = (ENOUGH_VOICE, 0.0);
                }
                if words.mouth.is_talking() {
                    words.overlap = turns.voice;
                }
                match step {
                    Step::Silence => {}
                    Step::Started | Step::Talking => {
                        if !self.is_faint(&turns, &words) {
                            words.mouth.set_low(true);
                        }
                        // Keep checking, until it's clear that they mean it.
                        if !words.is_sure && turns.silence == 0.0 && turns.voice >= check_at {
                            check_at = turns.voice + 0.9;
                            words.is_sure = matches!(self.understand(&turns, &words).await?, Meant::Surely(_));
                        }
                    }
                    Step::Paused => match self.understand(&turns, &words).await? {
                        Meant::Surely(text) => (words.text, words.is_sure) = (text, true),
                        Meant::Perhaps(text) => words.text = text,
                        Meant::Nothing => {
                            forget(&mut turns, &mut words);
                            if self.above.moment().is_hearing {
                                self.tell(Report::Nobody(take));
                            }
                        }
                    },
                }
                let moment = self.above.moment();
                if words.is_sure && !moment.is_hearing {
                    last_heard = Timestamp::now();
                    if moment.is(Stage::Away) {
                        forget(&mut turns, &mut words);
                        continue;
                    }
                    self.tell(Report::SpokeUp(take));
                    // A seat on another computer needs a moment to say so.
                    words.mouth.stop();
                }
                // Wait longer when they stopped in the middle of a sentence.
                let extra = if manners::sounds_unfinished(&words.text) { 1.0 } else { 0.0 };
                let is_done = turns.silence >= moment.pause.seconds() + extra;
                let is_too_long = turns.turn.len() > TOO_LONG;
                let has_words = words.is_sure || !words.text.is_empty();
                if has_words && turns.is_talking && (is_done || is_too_long) {
                    if is_too_long {
                        words.text = match self.understand(&turns, &words).await? {
                            Meant::Surely(text) | Meant::Perhaps(text) => text,
                            Meant::Nothing => String::new(),
                        };
                    }
                    let (said, is_sure) = (mem::take(&mut words.text), words.is_sure);
                    if is_sure && !said.is_empty() {
                        words.usual = turns.loudness;
                    }
                    forget(&mut turns, &mut words);
                    self.tell(if is_sure { Report::Words(take, said) } else { Report::Aside(take, said) });
                }
            }
            let is_quiet = self.above.moment().is(Stage::Listening) && !turns.is_talking;
            if is_quiet && has_passed(last_heard, self.second * QUIET_CALL) {
                return Ok(());
            }
        }
    }

    /// While the bot thinks or talks, only a voice about as loud as the last person's can cut in. A TV across the
    /// room is quieter, and what leaks through of the bot's own voice is far quieter still. A yes from the TV must
    /// not delete anything either.
    fn is_faint(&self, turns: &TurnDetector, words: &Words) -> bool {
        let moment = self.above.moment();
        let is_busy = words.mouth.is_talking() || moment.is(Stage::Thinking) || moment.is(Stage::Speaking) || moment.is_asked;
        is_busy && turns.loudness < (words.usual * 0.7).max(0.08)
    }

    /// Words from someone other than the bot. While it talks, they also have to be worth stopping for.
    async fn understand(&self, turns: &TurnDetector, so_far: &Words) -> Result<Meant> {
        if self.is_faint(turns, so_far) {
            return Ok(Meant::Nothing);
        }
        let (mouth, moment) = (&so_far.mouth, self.above.moment());
        let was_talking = mouth.is_talking() || so_far.overlap > 0.0;
        let heard = make_out(&so_far.ears, turns.turn.clone()).await?;
        let recent = mouth.recent_words();
        let is_itself = if turns.voice - so_far.overlap < ENOUGH_VOICE {
            manners::is_echo(&heard, &recent)
        } else {
            (was_talking || moment.is(Stage::Speaking))
                && recent.to_lowercase().contains(&heard.to_lowercase())
                && heard.split_whitespace().count() >= 3
        };
        let is_talked_over = (was_talking || mouth.is_talking()) && !manners::is_cutting_in(&heard);
        Ok(if heard.is_empty() || is_itself || is_talked_over {
            Meant::Nothing
        } else if !moment.goes_on_after(&heard) {
            Meant::Surely(heard)
        } else if moment.is_late {
            Meant::Perhaps(heard)
        } else {
            Meant::Nothing
        })
    }
}

/// By the clock, so that a call doesn't outlast a night in which the computer slept.
fn has_passed(since: Timestamp, time: Duration) -> bool {
    Timestamp::now().duration_since(since) > SignedDuration::try_from(time).unwrap()
}

fn forget(turns: &mut TurnDetector, words: &mut Words) {
    turns.reset();
    words.text.clear();
    words.is_sure = false;
    words.mouth.set_low(false);
}
