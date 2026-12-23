//! What the user reads when something doesn't work.

use guccibot_link::Error;

pub const FAILED: &str = "That didn’t work. Try again.";
pub const NOT_KNOWN: &str = "This version of GucciBot can’t do that.";
pub const NOT_FROM_HERE: &str = "That can’t be done from another device.";
pub const NOT_SITTING: &str = "Your bots aren’t open on this device any more.";
pub const NOT_WHOLE: &str = "Something was missing in what the page sent. Try again.";
pub const TOO_BIG: &str = "That’s too big to send. It can be 15 MB at most.";
/// For words. A file is [`TOO_BIG`].
pub const TOO_LONG: &str = "That’s too long to send. Make it shorter and try again.";
pub const TOO_LONG_TO_COPY: &str = "That’s too long to copy from another computer. Copy it on the one your bots live on.";
pub const TOO_MUCH: &str = "That’s too much at once. Wait a moment and try again.";
pub const PICTURE_GONE: &str = "That picture isn’t there any more.";
pub const NOT_SHARED: &str = "Other devices can’t join this computer yet. Turn that on first.";
pub const NOT_A_HOME: &str = "No bots live on this device.";
pub const NO_HOME: &str = "This device hasn’t joined a home yet.";
pub const LIVE_HERE: &str = "Your bots live on this computer.";
/// For what the user did to the bots of another home than the one in use.
pub const ELSEWHERE: &str = "You just went to other bots. Try again.";
pub const FORGOTTEN: &str = "This device doesn’t know that home any more. Join it again with a new code.";
pub const THIS_COMPUTER: &str = "That’s the code of this computer. Enter it on another device.";
pub const NO_NAME: &str = "Enter a name first.";
pub const NOT_SIGNED_IN: &str = "Sign in first.";
pub const NO_SOUND: &str = "Talking doesn’t work on this device.";
pub const NO_TALK: &str = "Your bots can’t hear this device yet. Try again in a moment.";
pub const OLD_ASK: &str = "It doesn’t ask to join any more.";

pub const MOVE_GOING: &str = "Your bots are moving already. Wait until that’s done.";
pub const MOVE_CLOSED: &str = "GucciBot was closed before your bots had moved.";
pub const MOVE_FINISHING: &str = "Your bots have left already, so this can’t be stopped any more.";

/// For something that was never sent.
pub fn out_of_reach(home: &str) -> String {
    format!("Can’t reach {home} now, so nothing was changed. Try again when it’s back.")
}

/// For something that was sent, and nobody can tell what became of it.
pub fn unsure(home: &str) -> String {
    format!("The connection to {home} broke just then. Look whether it worked before you try again.")
}

pub fn update_here(home: &str) -> String {
    format!("{home} has a newer version. Update GucciBot on this device to see your bots.")
}

pub fn update_to_move(home: &str) -> String {
    format!("{home} has an older version. Update GucciBot there, then move your bots.")
}

pub fn update_home(home: &str) -> String {
    format!("{home} has an older version. Update GucciBot there to see your bots.")
}

/// The words of guccibot-link, without those that only its makers know.
pub fn why(error: &Error) -> String {
    match error {
        Error::NoRelay => "A typed code only works on some networks so far.".into(),
        Error::NotARelay => "That code can’t be used here. Get a new one.".into(),
        Error::RelayUnreachable => "Couldn’t reach the internet. Check your connection.".into(),
        Error::NotSaved(why) => format!("Couldn’t save that: {why}"),
        other => other.to_string(),
    }
}

/// Why joining failed. The link has the home's address, so it also works where the other computer can't be found by its code.
pub fn why_not_joined(error: &Error, is_typed: bool) -> String {
    let why = why(error);
    match error {
        Error::NoRelay | Error::RelayUnreachable | Error::NoSuchCode if is_typed => {
            format!("{why} If both computers are on the same network, copy the link there and paste it here instead.")
        }
        _ => why,
    }
}
