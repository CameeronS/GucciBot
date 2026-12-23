//! The bots, their chats and their Rounds. It has no window: whoever starts them hands over what a device does for them.

pub mod bot;
pub mod elevenlabs;
mod engine;
pub mod kept;
#[cfg(feature = "direct")]
pub mod mail;
pub mod notion;
mod speech;
pub mod stand_in;
#[cfg(all(test, target_os = "macos"))]
#[expect(dead_code, reason = "the app's, for the tests of taking over from the Swift app")]
#[path = "../../app/src/swift.rs"]
mod swift;
pub mod usage;
pub mod vault;
pub mod view;
pub mod voice;

pub use speech::JoinedSound;

/// Runs heavy work without holding up anything else.
pub(crate) async fn elsewhere<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|stopped| std::panic::resume_unwind(stopped.into_panic()))
}
