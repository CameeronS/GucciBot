//! The same bots on every device of the user: what a home and its devices say to each other over `guccibot-link`, and the
//! homes that a device knows, as `docs/homes.md` says.
//!
//! The computer with the bots is a [`Host`], which gives each device a seat of its [`Engine`]. Whatever shows the pages
//! keeps [`Homes`], which joins homes, shows the one in use and brings it what the user does. The desktop app has both, a
//! server only the first. Nothing here has a window or a place to save things.

mod carry;
mod engine;
mod fit;
mod here;
mod homes;
mod host;
mod kept;
pub mod moving;
mod patch;
mod say;
mod table;
mod voice;
mod words;

pub use engine::{Change, Engine, File, Hears, Outcome, Picture, Say, Seat, Sound, Talk, Tell};
pub use guccibot_link as link;
pub use here::{Here, Knock, Machine, ShownInvite};
pub use homes::{Current, Homes, HomesSetup, Told};
pub use host::{Host, HostSetup};
pub use kept::{HomesFile, HomesSecrets, HostFile, HostSecrets, Move, Save};
pub use say::ELSEWHERE;
pub use table::{Asking, Gap, TABLE, Way, way};
pub use words::VERSION;
