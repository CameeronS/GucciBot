use super::Bots;
use crate::{
    notion::{self, Proposal},
    view::{Attention, Phase},
};
use guccibot_core::brain::Kind;
use std::rc::Rc;

impl Bots {
    pub(super) async fn ask_notion(self: &Rc<Self>, bot: &str, ask: &str, aloud: bool) {
        self.change().view.phase = Phase::Thinking;
        let run = async {
            let reader = notion::reader(self.setup.claude.clone()).await?;
            let proposal = Proposal::prepare(&self.setup.notion, bot, ask, &reader).await?;
            if proposal.is_write() {
                self.change().view.notion = Some(proposal);
                self.notice(bot, Attention::Question);
                return Ok("Review the change in chat and approve it there.".to_owned());
            }
            proposal.execute(&self.setup.notion, &reader, || self.now().current() == bot).await
        };
        let answer = run.await.unwrap_or_else(|why| why);
        self.notion_answer(bot, &answer, aloud);
    }

    pub(super) fn decide_notion(self: &Rc<Self>, id: &str, approve: bool) {
        let bot = self.now().current().to_owned();
        let pending = self.change().view.notion.take_if(|p| p.bot == bot && p.id == id);
        let Some(proposal) = pending else { return };
        if !approve {
            self.notion_answer(&bot, "Cancelled. Nothing changed in Notion.", false);
            return;
        }
        let this = self.clone();
        self.spawn(async move {
            let run = async {
                let reader = notion::reader(this.setup.claude.clone()).await?;
                proposal.execute(&this.setup.notion, &reader, || this.now().current() == bot).await
            };
            let answer = run.await.unwrap_or_else(|why| why);
            let aloud = this.now().view.phase == Phase::Listening && !this.now().view.is_hearing_speech;
            this.notion_answer(&bot, &answer, aloud);
        });
    }

    fn notion_answer(self: &Rc<Self>, bot: &str, words: &str, aloud: bool) {
        if self.now().current() != bot {
            return;
        }
        self.change().add_line(Kind::Found, words, vec![]);
        if aloud && self.now().view.is_hands_free {
            self.say_private(words);
        }
    }
}
