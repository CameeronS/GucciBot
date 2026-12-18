use std::path::PathBuf;

use futures_util::future::BoxFuture;

use super::{Agent, Found, Opening, Permission, Session};
use crate::Result;

/// The Claude Code the user has installed.
#[derive(Debug, Clone)]
pub struct Claude {
    executable: PathBuf,
}

impl Claude {
    /// Finds the `claude` command, or uses the one given.
    pub fn new(_executable: Option<PathBuf>) -> Result<Self> {
        todo!()
    }
}

impl Agent for Claude {
    fn permissions(&self) -> &'static [Permission] {
        &[Permission::Ask, Permission::AcceptEdits, Permission::Plan, Permission::Auto]
    }

    fn check(&self) -> BoxFuture<'_, Result<Found>> {
        todo!("{:?}", self.executable)
    }

    fn open(&self, _opening: Opening) -> BoxFuture<'_, Result<Session>> {
        todo!()
    }
}
