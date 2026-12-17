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
    #[error("{0}")]
    Other(String),
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Error::Other(message.into())
    }
}
