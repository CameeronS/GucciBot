use std::sync::Arc;

use crate::Result;

/// How many images one message can carry.
pub const MAX_COUNT: usize = 8;

/// A picture as it was when it was attached, in a format and size T3 Code accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatImage {
    pub name: String,
    pub mime_type: &'static str,
    pub data: Arc<[u8]>,
}

impl ChatImage {
    pub fn new(_data: &[u8], _name: &str) -> Result<Self> {
        todo!()
    }
}
