//! The encrypted link between a device and its home, and how they find each other. It knows nothing of bots.
//!
//! `docs/homes.md` says what it promises, and `examples/link.rs` shows it at work. A computer that others join is a
//! [`Home`]. A device calls [`join`] once, saves the [`KnownHome`] it gets, and keeps a [`Device`] from then on. Both hand
//! out a [`Link`] whenever there's one. An [`Account`] is optional: it lists the user's homes, and asks one of them for a
//! code. Nothing here saves anything: keys and lists are plain values for the holder.

mod about;
mod account;
mod code;
mod device;
mod error;
mod frame;
mod home;
mod keys;
mod link;
mod noise;
mod pipe;
mod relay;

pub use about::{Card, KnownHome, Me, Platform};
pub use account::{
    Account, Answer, Ask, Asked, Doorbell, Heard, HomeTicket, Listed, ListedHome, Membership, SaveMembership, SentCode, SignedIn,
    can_sign_in, send_code,
};
pub use code::{Code, Ticket};
pub use device::{Device, Standing, join};
pub use error::{Error, Result};
pub use frame::{Frame, MOST_IN_A_FRAME, Packed};
pub use home::{Guest, Here, Home, HomeRecord, HomeSetup, Invite, Listen, SaveHome, Seen};
pub use keys::{HomeId, Keys, PublicKey};
pub use link::{Link, Route};
pub use relay::{RELAY, Relay};
