pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What went wrong, in words the user can be shown.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("That's not a code. A code has 8 letters and digits, such as 7KQ4-M2XP.")]
    NotACode,
    #[error("No computer shows that code now. Check it, or get a new one.")]
    NoSuchCode,
    #[error("That code is wrong. Check it and try again.")]
    WrongCode,
    /// It was used, it's too old, or it was tried too often. The home doesn't say which.
    #[error("That code doesn't work anymore. Get a new one.")]
    CodeOver,
    #[error("There's no relay yet, so a typed code can't find the other computer. Scan its QR code on the same network.")]
    NoRelay,
    #[error("That's not the address of a relay. It starts with https://.")]
    NotARelay,
    #[error("Couldn't reach the other computer. Check that both are on and online.")]
    Unreachable,
    #[error("Couldn't reach the relay. Check your internet connection.")]
    RelayUnreachable,
    #[error("Too many tries. Wait a minute and try again.")]
    TooManyTries,
    /// Joining again is the only way back.
    #[error("The home removed this device. Join it again with a new code.")]
    Removed,
    /// This link is over. The next one comes from [`Device::next`](crate::Device::next) or [`Home::next`](crate::Home::next).
    #[error("The connection ended.")]
    Ended,
    #[error("That's too big to send.")]
    TooBig,
    #[error("Couldn't save the list of devices: {0}")]
    NotSaved(String),
    /// The relay has no way to send mail, or is an older one.
    #[error("Signing in isn't available.")]
    NoSignIn,
    #[error("That's not an email address.")]
    NotAnEmail,
    #[error("The mail couldn't be sent. Try again later.")]
    NotMailed,
    #[error("Too many codes were sent. Try again later.")]
    TooManyCodes,
    #[error("That computer was asked too often. Try again in an hour.")]
    TooManyAsks,
    /// Someone ended this sign-in, or the account is gone.
    #[error("You're signed out here. Sign in again.")]
    SignedOut,
    #[error("That computer isn't in your account anymore.")]
    NoSuchHome,
    #[error("Your account is full. Take a computer off it first.")]
    TooManyHomes,
    #[error("Couldn't reach your account. Check your internet connection.")]
    AccountUnreachable,
}
