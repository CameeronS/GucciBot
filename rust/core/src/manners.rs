//! The small judgments people make without thinking on a phone call.

/// Whether they've stopped in the middle of a thought, so it's better to wait a little longer.
pub fn sounds_unfinished(_text: &str) -> bool {
    todo!()
}

/// Whether it's enough to stop talking for.
pub fn is_cutting_in(_text: &str) -> bool {
    todo!()
}

/// Whether the microphone only heard the bot itself.
pub fn is_echo(_heard: &str, _spoken: &str) -> bool {
    todo!()
}
