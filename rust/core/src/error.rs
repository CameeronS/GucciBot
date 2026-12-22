pub type Result<T> = std::result::Result<T, Error>;

/// What went wrong, in words the user can be shown.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// T3 Code no longer accepts the sign-in, so the user has to connect again.
    #[error("T3 Code needs you to connect again.")]
    SignedOut,
    /// The thread isn't there, so trying again won't help. Anything else, such as T3 Code being closed, may pass.
    #[error("{0}")]
    MissingThread(String),
    /// T3 Code went quiet or couldn't be understood, so what was asked may have happened all the same.
    #[error("{0}")]
    NoAnswer(String),
    /// The agent with this name is there, but the user has to sign in to it.
    #[error("{0} isn't signed in.")]
    NotSignedIn(&'static str),
    /// The bot's conversation is on another of the user's computers, and that one can't be reached now.
    #[error("{0}")]
    Unreachable(String),
    /// The bot's conversation on another of the user's computers was closed there, or isn't there yet, and this
    /// one doesn't know of the new one yet.
    #[error("{0}")]
    Closed(String),
    /// Another of the user's computers doesn't accept the secret it's linked with.
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Other(String),
}

impl Error {
    pub(crate) fn no_answer(message: impl Into<String>) -> Self {
        Error::NoAnswer(message.into())
    }

    pub fn new(message: impl Into<String>) -> Self {
        Error::Other(message.into())
    }
}
