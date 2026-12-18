//! How fast a bot talks, as a multiple of its voice's usual pace. Only a few steps are offered: past them, voices
//! stop sounding natural.

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

/// Hundredths of the usual pace, always one of `STEPS`. Written as the multiple itself, such as 1.15.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "f64", try_from = "f64")]
pub struct Speed(u8);

const STEPS: [u8; 6] = [70, 85, 100, 115, 130, 150];

impl Speed {
    pub const NORMAL: Self = Self(100);

    pub fn steps() -> impl Iterator<Item = Self> {
        STEPS.into_iter().map(Self)
    }

    pub fn get(self) -> f32 {
        f32::from(self.0) / 100.0
    }

    /// The step closest to this multiple, or none when it's too far from any.
    pub fn nearest(multiple: f64) -> Option<Self> {
        if !(0.6..=1.6).contains(&multiple) {
            return None;
        }
        let distance = |step: &u8| (f64::from(*step) - multiple * 100.0).abs();
        STEPS.iter().min_by(|a, b| distance(a).total_cmp(&distance(b))).map(|step| Self(*step))
    }
}

impl Default for Speed {
    fn default() -> Self {
        Self::NORMAL
    }
}

impl From<Speed> for f64 {
    fn from(speed: Speed) -> Self {
        f64::from(speed.0) / 100.0
    }
}

impl TryFrom<f64> for Speed {
    type Error = String;

    fn try_from(multiple: f64) -> Result<Self, String> {
        Self::nearest(multiple).ok_or_else(|| format!("{multiple} is no speed. They go from 0.7 to 1.5."))
    }
}

/// "1.3", "1.3x", "1.3×" or "normal".
impl FromStr for Speed {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.eq_ignore_ascii_case("normal") {
            return Ok(Self::NORMAL);
        }
        let number = text.trim_end_matches(['x', 'X', '×']).trim_end();
        number.parse::<f64>().map_err(|_| format!("{text} is no speed. They go from 0.7 to 1.5.")).and_then(Self::try_from)
    }
}

/// The multiple, such as 1.3 or 0.85.
impl fmt::Display for Speed {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(to, "{}", f64::from(*self))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_snap_to_the_nearest_step_and_are_written_as_multiples() {
        assert_eq!("1.3".parse(), Ok(Speed(130)));
        assert_eq!("1.3x".parse(), Ok(Speed(130)));
        assert_eq!(" 1.3 × ".parse(), Ok(Speed(130)));
        assert_eq!("Normal".parse(), Ok(Speed::NORMAL));
        assert_eq!("1.2".parse(), Ok(Speed(115)));
        assert_eq!("0.6".parse(), Ok(Speed(70)));
        assert_eq!("1.6".parse(), Ok(Speed(150)));
        for wrong in ["2", "0.5", "fast", "NaN", "inf", ""] {
            assert!(wrong.parse::<Speed>().is_err(), "{wrong}");
        }
        assert_eq!(serde_json::to_string(&Speed(115)).unwrap(), "1.15");
        assert_eq!(serde_json::from_str::<Speed>("0.85").unwrap(), Speed(85));
        assert_eq!(serde_json::from_str::<Speed>("1").unwrap(), Speed::NORMAL);
        assert!(serde_json::from_str::<Speed>("3").is_err());
        for speed in Speed::steps() {
            assert_eq!(serde_json::from_str::<Speed>(&serde_json::to_string(&speed).unwrap()).unwrap(), speed);
            assert_eq!(speed.to_string().parse(), Ok(speed));
        }
        assert_eq!(Speed::steps().map(|it| it.to_string()).collect::<Vec<_>>(), ["0.7", "0.85", "1", "1.15", "1.3", "1.5"]);
    }
}
