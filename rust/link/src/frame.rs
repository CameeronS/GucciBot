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

impl Frame {
    pub(crate) fn encode(&self) -> Result<Vec<u8>> {
        let bytes = match self {
            Frame::Json(value) => {
                let mut bytes = vec![JSON];
                serde_json::to_writer(&mut bytes, value).expect("JSON can be written");
                bytes
            }
            Frame::Bytes { id, what, data } => {
                let length = u16::try_from(what.len()).map_err(|_| Error::TooBig)?;
                [&[BYTES], &id.to_be_bytes()[..], &length.to_be_bytes(), what.as_bytes(), data].concat()
            }
        };
        if bytes.len() > MOST_IN_A_FRAME { Err(Error::TooBig) } else { Ok(bytes) }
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
