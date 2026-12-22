//! GucciBot's home on a computer without a screen, such as a VM. It runs the bots in `guccibot-home` with no sound,
//! hotkey or window. See docs/homes.md and docs/home-server.md.
#![cfg(target_os = "linux")]

pub mod commands;
mod engine;
mod link;
mod run;
mod service;
mod socket;
