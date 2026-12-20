//! A bot's question for the user, on a card by the message box. Only the user answers it, by clicking, typing or
//! saying what they pick. See `guccibot_core::question`.

use std::rc::Rc;

use guccibot_core::{
    brain::{Heard, Kind},
    question::{Picked, Question},
};

use super::{Answer, Bots};
use crate::view::Asking;

impl Bots {
    /// Shows the card until the user answers or cancels.
    pub(super) fn ask_question(&self, bot: &str, question: Question) {
        log::info!("A bot asks the user a question");
        self.change().view.question = Some(Asking { bot: bot.into(), question });
        self.save();
    }

    /// Send, with what the user picked, or Cancel on the card.
    pub(super) fn answer_question(self: &Rc<Self>, bot: &str, picked: Option<Picked>) -> Result<(), String> {
        let state = self.now();
        let Some(asking) = state.view.question.clone().filter(|asking| asking.bot == bot && state.current() == bot) else {
            return Err("This question is no longer open.".into());
        };
        drop(state);
        let picked = picked.map(|picked| asking.question.check(picked)).transpose()?;
        self.close_question(&asking, picked.as_ref());
        self.speak_up_when_quiet();
        Ok(())
    }

    /// Puts the card away. The chat keeps a note of the answer, and the bot hears it once it's quiet. Without a pick it
    /// was cancelled.
    pub(super) fn close_question(&self, asking: &Asking, picked: Option<&Picked>) {
        let Asking { bot, question } = asking;
        let (note, text) = match picked {
            Some(picked) => {
                let answer = question.answer(picked);
                (format!("Answered: {answer}"), format!("The user answered your question “{}”: {answer}.", question.text))
            }
            None => {
                let text = format!("The user cancelled your question “{}” without answering.", question.text);
                ("Question cancelled.".into(), text)
            }
        };
        {
            let state = &mut *self.change();
            state.view.question = None;
            if state.current() == bot {
                state.add_line(Kind::Note, &note, vec![]);
            }
            state.answers.add(Answer { to: bot.clone(), from: "GucciBot".into(), text, heard: Heard::Question });
        }
        self.save();
    }
}
