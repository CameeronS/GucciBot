//! GucciBot's logic: talking to T3 Code, the bots, their messages and the sign-in. No sound and no windows.
//!
//! It answers exactly as the Swift code in `Sources/GucciBotCore` does. `rust/parity` holds it to that.

pub mod activity;
mod agreement;
pub mod brain;
pub mod brain_model;
pub mod bundle;
pub mod chat_image;
pub mod client;
pub mod connection;
pub mod deletion;
#[cfg(feature = "direct")]
pub mod direct;
pub mod environments;
pub mod error;
pub mod handoff;
pub mod label;
pub mod lean_workspace;
pub mod manners;
pub mod notes;
pub mod orders;
pub mod overview;
pub mod pending;
pub mod permissions;
pub mod place;
pub mod provider;
pub mod question;
pub mod remote;
pub mod replies;
pub mod roster;
pub mod rounds;
pub mod rounds_pr;
pub mod rules;
pub mod shelf;
pub mod sign_in;
pub mod speech_text;
pub mod speed;
pub mod sync;
pub mod tag;
pub mod vault;
pub mod voices;
pub mod watcher;

pub use error::{Error, Result};
