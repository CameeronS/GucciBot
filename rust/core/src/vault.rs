//! The Vault: secrets such as API keys and passwords that bots use without seeing them. The app keeps them in the
//! system's credential store. A bot only ever knows their names, and shell commands ask before each use.

use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Auth {
    Bearer,
    ApiKey,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub id: String,
    pub name: SecretName,
    pub url: String,
    pub auth: Auth,
}

/// What a secret is called, as an environment variable would be: "GITHUB_TOKEN". It's the only way a name comes in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SecretName(String);

impl SecretName {
    /// A capital letter, then up to 63 capitals, digits and underscores.
    pub fn parse(text: &str) -> Option<Self> {
        let mut chars = text.chars();
        let is_named = chars.next().is_some_and(|first| first.is_ascii_uppercase())
            && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            && text.len() <= 64;
        is_named.then(|| Self(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SecretName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for SecretName {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        Self::parse(&text)
            .ok_or_else(|| format!("“{text}” can’t be a secret’s name. Use capitals, digits and _, such as GITHUB_TOKEN."))
    }
}

impl From<SecretName> for String {
    fn from(name: SecretName) -> Self {
        name.0
    }
}

/// A secret's value. It can't be printed, copied or saved anywhere by mistake, and is wiped from memory when dropped.
pub struct Secret(String);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// For the one place that needs it, such as the store or a command's environment.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(…)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // Volatile, so the compiler can't leave it out because nothing reads it afterwards.
        for byte in unsafe { self.0.as_bytes_mut() } {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

/// The text with every value in it replaced by `[secret NAME]`. The longest go first, so one that holds another is
/// hidden whole. Empty values are left out, as they'd match everywhere.
pub fn redact(text: &str, secrets: &[(SecretName, Secret)]) -> String {
    let mut known: Vec<_> = secrets.iter().filter(|(_, secret)| !secret.reveal().is_empty()).collect();
    known.sort_by_key(|(_, secret)| std::cmp::Reverse(secret.reveal().len()));
    let mut text = text.to_string();
    for (name, secret) in known {
        text = text.replace(secret.reveal(), &format!("[secret {name}]"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lent(pairs: &[(&str, &str)]) -> Vec<(SecretName, Secret)> {
        pairs.iter().map(|(name, value)| (SecretName::parse(name).unwrap(), Secret::new(value.to_string()))).collect()
    }

    #[test]
    fn a_name_is_written_like_an_environment_variable() {
        for good in ["A", "GITHUB_TOKEN", "API_KEY_2", &format!("A{}", "B".repeat(63))] {
            assert_eq!(SecretName::parse(good).map(String::from).as_deref(), Some(good));
        }
        for bad in ["", "github_token", "2FA", "_TOKEN", "MY TOKEN", "MY-TOKEN", "ÄPI", "$TOKEN", &"A".repeat(65)] {
            assert_eq!(SecretName::parse(bad), None, "{bad}");
        }
        assert!(serde_json::from_str::<SecretName>(r#""lower""#).is_err());
        assert_eq!(serde_json::to_string(&SecretName::parse("KEY").unwrap()).unwrap(), r#""KEY""#);
    }

    #[test]
    fn a_secret_never_shows_its_value() {
        let secret = Secret::new("guccibot-fake-secret-9f2c".into());
        assert_eq!(format!("{secret:?}"), "Secret(…)");
        assert_eq!(format!("{:?}", lent(&[("KEY", "guccibot-fake-secret-9f2c")])), r#"[(SecretName("KEY"), Secret(…))]"#);
    }

    #[test]
    fn every_value_is_replaced_by_its_name() {
        let secrets = lent(&[("TOKEN", "guccibot-fake-secret-9f2c"), ("PASSWORD", "hunter2"), ("EMPTY", "")]);
        let said = "token guccibot-fake-secret-9f2c, again guccibot-fake-secret-9f2c, then hunter2hunter2.";
        assert_eq!(
            redact(said, &secrets),
            "token [secret TOKEN], again [secret TOKEN], then [secret PASSWORD][secret PASSWORD]."
        );
        assert_eq!(redact("nothing here", &secrets), "nothing here");
    }

    #[test]
    fn a_value_inside_another_is_hidden_with_the_longer_one() {
        let secrets = lent(&[("SHORT", "abc"), ("LONG", "xabcx")]);
        assert_eq!(redact("xabcx abc", &secrets), "[secret LONG] [secret SHORT]");
    }
}
