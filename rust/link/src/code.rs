use std::{
    fmt,
    net::{IpAddr, SocketAddr},
    str::FromStr,
};

use qrcode::{EcLevel, QrCode, render::svg};
use url::Url;

use crate::{Error, Relay, Result, keys::random};

/// Without 0, O, 1 and I, which look alike. There are 32, so 5 random bits pick one.
const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const LENGTH: usize = 8;
const ROOM: usize = 3;
/// More than a home has. A link may come from anywhere.
const MOST_ADDRESSES: usize = 8;

/// What the user types to join a device to a home.
///
/// The first 3 characters name the room where both meet at the relay, so the relay knows them. The other 5 are the
/// secret, one of 33,554,432. SPAKE2 lets nobody test a guess on their own, only by trying to join, and 5 tries are
/// a chance of 1 in 6.7 million.
#[derive(Clone, PartialEq, Eq)]
pub struct Code(String);

impl Code {
    pub(crate) fn new() -> Self {
        Self(random::<LENGTH>().iter().map(|byte| char::from(LETTERS[usize::from(byte & 31)])).collect())
    }

    pub(crate) fn room(&self) -> &str {
        &self.0[..ROOM]
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

/// As the user sees it: `7KQ4-M2XP`.
impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (start, end) = self.0.split_at(LENGTH / 2);
        write!(f, "{start}-{end}")
    }
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Code(…)")
    }
}

impl FromStr for Code {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let typed = text.chars().filter(|letter| !letter.is_whitespace() && *letter != '-');
        let code: String = typed.map(|letter| letter.to_ascii_uppercase()).collect();
        let is_code = code.len() == LENGTH && code.bytes().all(|letter| LETTERS.contains(&letter));
        if is_code { Ok(Self(code)) } else { Err(Error::NotACode) }
    }
}

/// A code, and what its QR code adds: the relay, and the home's addresses, with which joining works without a relay.
///
/// Parse what the user typed, pasted or scanned: a code, or a `guccibot://join/…` link. Such a link can come from any
/// website, so ask the user before joining with one that they didn't scan or paste in GucciBot itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub code: Code,
    pub(crate) relay: Option<Relay>,
    pub(crate) addresses: Vec<SocketAddr>,
}

impl Ticket {
    pub(crate) fn new(code: Code, relay: Option<Relay>, addresses: &[SocketAddr]) -> Self {
        Self { code, relay, addresses: addresses.iter().copied().take(MOST_ADDRESSES).collect() }
    }

    pub fn link(&self) -> String {
        let mut link = Url::parse("guccibot://join/").expect("it's a link");
        link.set_path(&self.code.0);
        for address in &self.addresses {
            link.query_pairs_mut().append_pair("at", &address.to_string());
        }
        if let Some(relay) = &self.relay {
            link.query_pairs_mut().append_pair("relay", &relay.to_string());
        }
        link.into()
    }

    /// The link as a QR code: an `<svg>` in black on white.
    pub fn qr(&self) -> String {
        let code = QrCode::with_error_correction_level(self.link(), EcLevel::M).expect("the link is short");
        let image = code.render::<svg::Color>().build();
        image[image.find("<svg").expect("it's an SVG")..].into()
    }
}

impl FromStr for Ticket {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let Some(link) = Url::parse(text.trim()).ok().filter(|link| link.scheme() == "guccibot") else {
            return Ok(Self::new(text.parse()?, None, &[]));
        };
        if link.host_str() != Some("join") {
            return Err(Error::NotACode);
        }
        let values = |name: &'static str| link.query_pairs().filter(move |(key, _)| key == name).map(|(_, value)| value);
        let addresses: Vec<SocketAddr> = values("at").filter_map(|at| at.parse().ok()).filter(is_near).collect();
        let relay = values("relay").next().map(|relay| relay.parse()).transpose()?;
        Ok(Self::new(link.path().trim_start_matches('/').parse()?, relay, &addresses))
    }
}

/// Whether it's an address on the user's own network, a VPN such as Tailscale or this computer. A link from elsewhere
/// can't make the app call anyone else.
pub(crate) fn is_near(address: &SocketAddr) -> bool {
    match address.ip() {
        IpAddr::V4(ip) => {
            let [first, second, ..] = ip.octets();
            ip.is_private() || ip.is_loopback() || (first == 100 && second & 0b1100_0000 == 64)
        }
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_loopback(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_code_however_its_typed() {
        for typed in ["7KQ4-M2XP", "7kq4m2xp", " 7KQ4 m2xp\n"] {
            assert_eq!(typed.parse::<Code>().unwrap().to_string(), "7KQ4-M2XP");
        }
        for wrong in ["", "7KQ4-M2X", "7KQ4-M2XPP", "7KQ4-M2X0", "7KQ4-M2X1", "7KQ4-M2XÉ", "ＡＢＣＤＥＦＧＨ"] {
            assert_eq!(wrong.parse::<Code>(), Err(Error::NotACode), "{wrong}");
        }
        for _ in 0..100 {
            let code = Code::new();
            assert_eq!(code.to_string().parse(), Ok(code));
        }
    }

    #[test]
    fn a_link_brings_the_relay_and_the_addresses() {
        let addresses = ["192.168.1.20:50123".parse().unwrap(), "[fd00::1]:50123".parse().unwrap()];
        let relay = "https://relay.example".parse().unwrap();
        let ticket = Ticket::new("7KQ4-M2XP".parse().unwrap(), Some(relay), &addresses);
        assert!(ticket.link().starts_with("guccibot://join/7KQ4M2XP?at="));
        assert_eq!(ticket.link().parse(), Ok(ticket));
    }

    #[test]
    fn a_link_cant_send_us_just_anywhere() {
        let link = "guccibot://join/7KQ4M2XP?at=8.8.8.8:53&at=169.254.169.254:80&at=0.0.0.0:1&at=nonsense&at=10.0.0.2:1";
        assert_eq!(link.parse::<Ticket>().unwrap().addresses, ["10.0.0.2:1".parse().unwrap()]);
        let many = format!("guccibot://join/7KQ4M2XP?{}", "at=10.0.0.2:1&".repeat(50));
        assert_eq!(many.parse::<Ticket>().unwrap().addresses.len(), MOST_ADDRESSES);
        for bad in ["http://relay.example", "https://me@relay.example", "https://relay.example/path", "file:///etc", "x"] {
            let link = format!("guccibot://join/7KQ4M2XP?relay={bad}");
            assert_eq!(link.parse::<Ticket>(), Err(Error::NotARelay), "{bad}");
        }
        for bad in ["guccibot://other/7KQ4M2XP", "guccibot://join/", "guccibot:7KQ4M2XP", "https://join/7KQ4M2XP"] {
            assert_eq!(bad.parse::<Ticket>(), Err(Error::NotACode), "{bad}");
        }
    }
}
