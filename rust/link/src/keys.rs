use std::{fmt, str::FromStr};

use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

/// 32 bytes that anyone may see, written as 64 hex digits.
macro_rules! public_bytes {
    ($(#[$about:meta])* $name:ident) => {
        $(#[$about])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(pub(crate) [u8; 32]);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str(&hex(&self.0))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
                write!(f, "{}({}…)", stringify!($name), hex(&self.0[..4]))
            }
        }

        impl FromStr for $name {
            type Err = &'static str;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                unhex(text).map(Self).ok_or("not 64 hex digits")
            }
        }

        impl TryFrom<String> for $name {
            type Error = &'static str;

            fn try_from(text: String) -> Result<Self, Self::Error> {
                text.parse()
            }
        }

        impl From<$name> for String {
            fn from(bytes: $name) -> String {
                bytes.to_string()
            }
        }
    };
}

public_bytes! {
    /// A computer's or phone's X25519 key, which is also what a home knows its devices by.
    PublicKey
}
public_bytes! {
    /// Where the relay finds a home: the SHA-256 of the home's Ed25519 key.
    HomeId
}

/// This computer's lasting keys: one for links, and one to take its place at the relay. The holder keeps
/// [`to_secret`](Self::to_secret) where it keeps secrets. A computer can be a home and a device with the same keys.
#[derive(Clone)]
pub struct Keys {
    link: StaticSecret,
    relay: SigningKey,
}

/// Leaves out what's private.
impl fmt::Debug for Keys {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Keys").field("public", &self.public()).finish_non_exhaustive()
    }
}

impl Keys {
    /// New ones, for the first start.
    #[expect(clippy::new_without_default, reason = "every call makes other keys")]
    pub fn new() -> Self {
        Self::from_parts(&random(), &random())
    }

    pub fn from_secret(text: &str) -> Option<Self> {
        let (link, relay) = text.trim().split_at_checked(64)?;
        Some(Self::from_parts(&Zeroizing::new(unhex(link)?), &Zeroizing::new(unhex(relay)?)))
    }

    pub fn to_secret(&self) -> Zeroizing<String> {
        let (link, relay) = (Zeroizing::new(hex(self.link.as_bytes())), Zeroizing::new(hex(self.relay.as_bytes())));
        Zeroizing::new([link.as_str(), relay.as_str()].concat())
    }

    pub fn public(&self) -> PublicKey {
        PublicKey(x25519_dalek::PublicKey::from(&self.link).to_bytes())
    }

    pub fn home_id(&self) -> HomeId {
        HomeId(Sha256::digest(self.relay.verifying_key().as_bytes()).into())
    }

    pub(crate) fn private(&self) -> &[u8; 32] {
        self.link.as_bytes()
    }

    /// The public key and the signature, as the relay wants them.
    pub(crate) fn sign_for_relay(&self, said: &[u8]) -> Vec<u8> {
        [self.relay.verifying_key().as_bytes().as_slice(), &self.relay.sign(said).to_bytes()].concat()
    }

    fn from_parts(link: &[u8; 32], relay: &[u8; 32]) -> Self {
        Self { link: (*link).into(), relay: SigningKey::from_bytes(relay) }
    }
}

pub(crate) fn random<const N: usize>() -> Zeroizing<[u8; N]> {
    let mut bytes = Zeroizing::new([0; N]);
    getrandom::fill(bytes.as_mut_slice()).expect("the system has random numbers");
    bytes
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.extend([byte >> 4, byte & 15].map(|digit| char::from_digit(digit.into(), 16).unwrap()));
    }
    text
}

fn unhex(text: &str) -> Option<[u8; 32]> {
    let digits: Vec<u32> = text.chars().map(|digit| digit.to_digit(16)).collect::<Option<_>>()?;
    let bytes: Vec<u8> = digits.as_chunks().0.iter().map(|[high, low]| (high << 4 | low) as u8).collect();
    if digits.len() == 64 { bytes.try_into().ok() } else { None }
}
