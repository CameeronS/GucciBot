use std::path::Path;

use jiff::Timestamp;
use url::Url;

use crate::{Result, connection::T3Connection};

/// T3 Code's approval for this app to connect directly. The user grants it once in the browser;
/// it lasts 30 days and can be revoked in T3 Code's Settings, Sharing & access.
#[derive(Clone, PartialEq, Eq)]
pub struct T3Credential {
    pub(crate) token: String,
    pub(crate) expires: Timestamp,
}

impl T3Credential {
    /// Nothing when there is none, or it has expired.
    pub fn load(_file: &Path) -> Option<Self> {
        todo!()
    }

    /// Only this user account can read the file, the way command line tools keep their sign-ins.
    pub fn save(&self, _file: &Path) -> Result<()> {
        todo!()
    }

    pub fn connection(&self) -> Option<T3Connection> {
        todo!()
    }
}

/// Where T3 Code, whose folder is `t3_home`, is listening on this computer.
pub fn local_server(_t3_home: &Path) -> Option<Url> {
    todo!()
}

/// Has `open` show T3 Code's approval page at `server` and waits for the answer.
pub async fn run(_server: &Url, _open: impl FnOnce(&Url)) -> Result<T3Credential> {
    todo!()
}

/// One field of a form, escaped.
pub fn form(_fields: &[(&str, &str)]) -> String {
    todo!()
}
