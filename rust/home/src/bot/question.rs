//! A bot's question for the user, on a card by the message box. Only the user answers it, by clicking, typing or
//! saying what they pick. See `guccibot_core::question`.

use guccibot_core::{
    brain::{Heard, Kind},
    question::{Picked, Question},
};

use super::{Answer, Bots, seats::Here};
use crate::view::{AskId, Asking};

impl Bots {
    /// Shows the card until the user answers or cancels.
    pub(super) fn ask_question(&self, bot: &str, question: Question) -> AskId {
        log::info!("A bot asks the user a question");
        let id = AskId::fresh();
        self.change().view.question = Some(Asking { id, bot: bot.into(), question });
        self.save();
        id
    }

    /// Puts the card away. The chat keeps a note of the answer, and the bot hears it once it's quiet. Without a pick it
    /// was cancelled.
    pub(super) fn close_question(&self, asking: &Asking, picked: Option<&Picked>) {
        let Asking { bot, question, .. } = asking;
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
            if self.is_open(bot) {
                state.add_line(bot, Kind::Note, &note, vec![]);
            }
            state.answers.add(Answer::new(bot, "GucciBot", text, Heard::Question));
        }
        self.save();
    }
}

impl Here {
    /// Send, with what the user picked, or Cancel on the card.
    pub(super) fn answer_question(&self, id: AskId, picked: Option<Picked>) -> Result<(), String> {
        let asking = self.now().view.question.clone().filter(|asking| asking.id == id);
        let asking = asking.ok_or("This question is no longer open.")?;
        let picked = picked.map(|picked| asking.question.check(picked)).transpose()?;
        self.asks(&asking.bot);
        self.close_question(&asking, picked.as_ref());
        self.speak_up_when_quiet();
        Ok(())
    }

    pub(super) fn reply_to_provider(&self, bot: &str, request: &str, picked: Option<Picked>) {
        let state = &mut *self.change();
        let connection = state.connection();
        let chat = state.chat(bot);
        let Some(card) = chat.provider_question.as_ref().filter(|card| card.request == request) else { return };
        let Some(picked) = picked else {
            chat.provider_question = None;
            return self.problem("The question is still open in T3 Code.");
        };
        let Ok(picked) = card.question.check(picked) else { return };
        let answer = picked.other.unwrap_or_else(|| card.question.options[picked.options[0]].clone());
        let Some((thread, _)) = chat.turn.as_ref().and_then(|turn| turn.following.clone()) else { return };
        let Some(connection) = connection else { return };
        let card = chat.provider_question.take().unwrap();
        let this = self.clone();
        self.spawn(async move {
            if connection.answer(&thread, &card.request, &card.id, &answer).await.is_err() {
                this.problem_at(&card.bot, "Check T3 Code to see if your answer arrived.");
            }
        });
    }
}
