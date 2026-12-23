use std::{fmt, sync::Arc};

use serde::Serialize;
use serde_json::Value;

use crate::{Error, Result};

/// The most one frame can be. A picture straight from a camera fits.
pub const MOST_IN_A_FRAME: usize = 16 * 1024 * 1024;

const JSON: u8 = 0;
const BYTES: u8 = 1;

/// One message between a device and its home, of any length up to [`MOST_IN_A_FRAME`].
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Json(Value),
    Bytes { id: u64, what: String, data: Vec<u8> },
}

/// A frame that's ready to be sent, so it's known to fit. Cloning it takes no more memory.
#[derive(Clone, PartialEq)]
pub struct Packed(Arc<Vec<u8>>);

impl fmt::Debug for Packed {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Packed({} bytes)", self.size())
    }
}

impl Packed {
    /// A [`Frame::Json`] with this. It has to be something that can be JSON.
    pub fn json(word: &impl Serialize) -> Result<Self> {
        let mut bytes = vec![JSON];
        serde_json::to_writer(&mut bytes, word).expect("JSON can be written");
        Self::new(bytes)
    }

    /// A [`Frame::Bytes`].
    pub fn bytes(id: u64, what: &str, data: &[u8]) -> Result<Self> {
        let length = u16::try_from(what.len()).map_err(|_| Error::TooBig)?;
        Self::new([&[BYTES], &id.to_be_bytes()[..], &length.to_be_bytes(), what.as_bytes(), data].concat())
    }

    fn new(bytes: Vec<u8>) -> Result<Self> {
        if bytes.len() > MOST_IN_A_FRAME { Err(Error::TooBig) } else { Ok(Self(Arc::new(bytes))) }
    }

    /// How much memory it takes, and how many bytes go over the link.
    pub fn size(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn part(&self, from: usize, to: usize) -> &[u8] {
        &self.0[from..to]
    }
}

impl Frame {
    pub fn pack(&self) -> Result<Packed> {
        match self {
            Frame::Json(value) => Packed::json(value),
            Frame::Bytes { id, what, data } => Packed::bytes(*id, what, data),
        }
    }

    /// Nothing when it isn't a frame.
    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let (kind, rest) = bytes.split_first()?;
        match *kind {
            JSON => serde_json::from_slice(rest).ok().map(Frame::Json),
            BYTES => {
                let (id, rest) = rest.split_first_chunk()?;
                let (length, rest) = rest.split_first_chunk()?;
                let (what, data) = rest.split_at_checked(u16::from_be_bytes(*length).into())?;
                let what = str::from_utf8(what).ok()?.into();
                Some(Frame::Bytes { id: u64::from_be_bytes(*id), what, data: data.into() })
            }
            _ => None,
        }
    }
}
