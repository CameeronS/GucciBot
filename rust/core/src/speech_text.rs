//! Turns an agent's Markdown reply into sentences that sound right read aloud.

pub const CODE_NOTICE: &str = "I left some code in the thread.";

/// Markdown, links and code removed from one sentence. Empty when nothing is worth saying.
pub fn clean(_text: &str) -> String {
    todo!()
}

/// A whole reply the way it was read aloud.
pub fn spoken(_reply: &str) -> String {
    todo!()
}

/// Takes the whole reply so far, each time it grows, and gives back only the new full sentences.
#[derive(Debug, Default)]
pub struct SentenceFeed {}

impl SentenceFeed {
    pub fn feed(&mut self, _full_text: &str, _is_final: bool) -> Vec<String> {
        todo!()
    }
}
