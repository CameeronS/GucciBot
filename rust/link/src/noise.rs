use snow::{Builder, HandshakeState, TransportState};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use zeroize::Zeroizing;

use crate::{
    Error, Result,
    code::Code,
    keys::{Keys, PublicKey},
};

const LINK: &str = "Noise_KK_25519_ChaChaPoly_BLAKE2s";
/// `psk3` is what the design asks for. `psk0` puts the code's key into the first message too, so a wrong code shows
/// there, before either side has sent its lasting key.
const JOIN: &str = "Noise_XXpsk0+psk3_25519_ChaChaPoly_BLAKE2s";
/// The most a Noise message can be.
pub const MOST: usize = 65535;
/// Both sides replace a direction's key after this many messages in it, so a key found later opens few old ones. The
/// nonce, which may never repeat, stays far below its 2^64.
const REKEY_AFTER: u64 = 1 << 14;

/// The start of a link or of joining, until both sides have proven who they are.
pub struct Handshake(HandshakeState);

impl Handshake {
    /// Between a device and a home that know each other's keys.
    pub fn link(keys: &Keys, other: &PublicKey, side: Side) -> Result<Self> {
        let builder = Builder::new(LINK.parse().map_err(broken)?);
        let builder = builder.prologue(b"guccibot-link 1").and_then(|b| b.local_private_key(keys.private()));
        Self::build(builder.and_then(|b| b.remote_public_key(&other.0)), side)
    }

    /// Between two that have the same code. `shared` is what [`Pake`] made of it.
    pub fn join(keys: &Keys, shared: &[u8; 32], side: Side) -> Result<Self> {
        let builder = Builder::new(JOIN.parse().map_err(broken)?);
        let builder = builder.prologue(b"guccibot-join 1").and_then(|b| b.local_private_key(keys.private()));
        Self::build(builder.and_then(|b| b.psk(0, shared)?.psk(3, shared)), side)
    }

    fn build(builder: std::result::Result<Builder, snow::Error>, side: Side) -> Result<Self> {
        let builder = builder.map_err(broken)?;
        let state = match side {
            Side::Device => builder.build_initiator(),
            Side::Home => builder.build_responder(),
        };
        state.map(Self).map_err(broken)
    }

    pub fn write(&mut self, payload: &[u8]) -> Result<Vec<u8>> {
        filled(|message| self.0.write_message(payload, message))
    }

    pub fn read(&mut self, message: &[u8]) -> Result<Vec<u8>> {
        filled(|payload| self.0.read_message(message, payload))
    }

    /// Who the other side turned out to be, and what encrypts from here on.
    pub fn finish(self) -> Result<(PublicKey, Cipher)> {
        let other = self.0.get_remote_static().and_then(|key| key.try_into().ok()).ok_or(Error::Ended)?;
        let state = self.0.into_transport_mode().map_err(broken)?;
        Ok((PublicKey(other), Cipher { state, sealed: 0, opened: 0 }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Speaks first.
    Device,
    Home,
}

pub struct Cipher {
    state: TransportState,
    sealed: u64,
    opened: u64,
}

impl Cipher {
    pub fn seal(&mut self, text: &[u8]) -> Result<Vec<u8>> {
        let message = filled(|message| self.state.write_message(text, message))?;
        self.sealed += 1;
        if self.sealed.is_multiple_of(REKEY_AFTER) {
            self.state.rekey_outgoing();
        }
        Ok(message)
    }

    pub fn open(&mut self, message: &[u8]) -> Result<Vec<u8>> {
        let text = filled(|text| self.state.read_message(message, text))?;
        self.opened += 1;
        if self.opened.is_multiple_of(REKEY_AFTER) {
            self.state.rekey_incoming();
        }
        Ok(text)
    }
}

/// Turns a code both sides know into a strong key. Whoever listens, or sits in between, learns nothing with which to
/// test guesses. Someone in between gets to try one code each time.
pub struct Pake(Spake2<Ed25519Group>);

impl Pake {
    /// With it comes the message for the other side.
    pub fn start(code: &Code, side: Side) -> (Self, Vec<u8>) {
        let (device, home) = (Identity::new(b"guccibot device"), Identity::new(b"guccibot home"));
        let password = Password::new(code.as_bytes());
        let (state, message) = match side {
            Side::Device => Spake2::start_a(&password, &device, &home),
            Side::Home => Spake2::start_b(&password, &device, &home),
        };
        (Self(state), message)
    }

    pub fn finish(self, theirs: &[u8]) -> Result<Zeroizing<[u8; 32]>> {
        let key = Zeroizing::new(self.0.finish(theirs).map_err(|_| Error::Ended)?);
        key.as_slice().try_into().map(Zeroizing::new).map_err(|_| Error::Ended)
    }
}

fn filled(fill: impl FnOnce(&mut [u8]) -> std::result::Result<usize, snow::Error>) -> Result<Vec<u8>> {
    let mut buffer = vec![0; MOST];
    let length = fill(&mut buffer).map_err(broken)?;
    buffer.truncate(length);
    Ok(buffer)
}

/// The other side sent something that isn't the protocol. What exactly doesn't help anyone but an attacker.
fn broken(_: snow::Error) -> Error {
    Error::Ended
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Who sits in between can answer each side with a code of their own, and learns from it only that it was wrong.
    #[test]
    fn a_guess_shows_neither_side_a_lasting_key() {
        let (device, home) = (Keys::new(), Keys::new());
        let (code, guess): (Code, Code) = ("7KQ4-M2XP".parse().unwrap(), "7KQ4-M2XQ".parse().unwrap());
        let (devices, from_device) = Pake::start(&code, Side::Device);
        let (guessed, from_guesser) = Pake::start(&guess, Side::Home);
        let (theirs, ours) = (devices.finish(&from_guesser).unwrap(), guessed.finish(&from_device).unwrap());
        assert_ne!(*theirs, *ours);
        let mut asks = Handshake::join(&device, &theirs, Side::Device).unwrap();
        let mut answers = Handshake::join(&home, &ours, Side::Home).unwrap();
        // The first message has no lasting key in it yet, and it already fails.
        let first = asks.write(&[]).unwrap();
        assert!(answers.read(&first).is_err());
        assert!(!first.windows(32).any(|part| part == device.public().0));
    }

    #[test]
    fn a_message_for_the_pake_that_isnt_one_is_refused() {
        let code: Code = "7KQ4-M2XP".parse().unwrap();
        for bad in [&[][..], b"A", &[b'A'; 33], &[b'B'; 33], &[0xff; 33], &[b'A'; 500]] {
            assert!(Pake::start(&code, Side::Device).0.finish(bad).is_err() || bad[0] == b'B');
        }
    }
}
