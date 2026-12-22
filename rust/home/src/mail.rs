//! The user's own mail and calendar: signing in, searching, reading, and sending or adding what's finished. Gmail and
//! Outlook each have a module, and what they share is here. Tokens, addresses and mail never reach a log from here.

mod browser;
mod draft;
mod drawer;
mod event;
pub(crate) mod gmail;
mod letter;
pub(crate) mod outlook;
mod web;

use std::ops::{Index, IndexMut};

pub use guccibot_core::orders::Service;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::view::Watched;

pub use self::{
    draft::Draft,
    drawer::Drawer,
    event::{Appointment, Days, NewEvent},
    letter::{Heading, Letter},
};

/// How far back to look for new mail, in seconds, since a service can be late to list a letter.
const OVERLAP: i64 = 900;

/// A `Debug` that only names the type, since what's inside must never reach a log.
macro_rules! hush {
    ($($secret:ident),+) => {$(
        impl std::fmt::Debug for $secret {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.debug_struct(stringify!($secret)).finish_non_exhaustive()
            }
        }
    )+};
}
use hush;

/// One for each service.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Both<T> {
    pub gmail: T,
    pub outlook: T,
}

impl<T> Index<Service> for Both<T> {
    type Output = T;

    fn index(&self, service: Service) -> &T {
        match service {
            Service::Gmail => &self.gmail,
            Service::Outlook => &self.outlook,
        }
    }
}

impl<T> IndexMut<Service> for Both<T> {
    fn index_mut(&mut self, service: Service) -> &mut T {
        match service {
            Service::Gmail => &mut self.gmail,
            Service::Outlook => &mut self.outlook,
        }
    }
}

/// What the app may do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Access {
    #[default]
    Read,
    /// Send mail and add events too, once the user clicks.
    Write,
}

/// What went wrong, in words that never hold mail, addresses, searches or tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// The service no longer accepts the sign-in.
    SignedOut,
    /// The service said no, and did nothing.
    Refused,
    /// It did nothing either, as there were too many requests.
    Busy,
    /// The request never got to the service.
    Unreachable,
    /// There's no telling whether the service did it.
    NoAnswer,
    /// The user chose to only let the app read.
    ReadOnly,
    /// The user said no in the browser.
    Declined,
    /// The user left out a permission in the browser.
    Unticked,
    /// The user never finished in the browser.
    TooLate,
    /// This computer wouldn't let us wait for the browser.
    NoPort,
}

impl Trouble {
    pub fn words(self, service: Service) -> String {
        let company = service.company();
        match self {
            Self::SignedOut => format!("{service} is signed out. Choose Reconnect in Plugins."),
            Self::Refused => format!("{company} refused the request."),
            Self::Busy => format!("{service} had too many requests. Try again in a few minutes."),
            Self::Unreachable => format!("{company} couldn't be reached."),
            Self::NoAnswer => format!("{company} didn't give a clear answer."),
            Self::ReadOnly => format!("GucciBot may only read {service}. Allow changes in Plugins."),
            Self::Declined => format!("You didn't let GucciBot use {service}."),
            Self::Unticked => match service {
                Service::Gmail => "GucciBot needs to both read and send mail. Sign in again and tick both boxes.".into(),
                Service::Outlook => {
                    "GucciBot didn't get every permission it asked for. Sign in again and accept them all.".into()
                }
            },
            Self::TooLate => format!("The {company} sign-in timed out. Try again."),
            Self::NoPort => "I couldn't wait for the browser's answer.".into(),
        }
    }
}

/// New mail the user wants to hear about.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Watch {
    pub what: Watched,
    /// In milliseconds, as letters have it. What's older isn't new.
    pub since: i64,
}

impl Watch {
    /// Where to start looking after a look at `checked`, both in seconds.
    fn start(&self, checked: i64) -> i64 {
        checked.max(self.since / 1000) - OVERLAP
    }
}

/// The address in `Anna <anna@example.com>`. The last one is the real one: a name can look like an address too.
pub fn address_in(person: &str) -> &str {
    person.rsplit_once('<').map_or(person, |(_, address)| address.trim_end().trim_end_matches('>'))
}

/// Services find names too, and anyone can put another's address in theirs.
fn is_from(sender: &str, heading: &Heading) -> bool {
    let address = address_in(&heading.from).to_lowercase();
    let domain = address.rsplit_once('@').map_or("", |(_, domain)| domain);
    address == sender || domain == sender || domain.ends_with(&format!(".{sender}"))
}

/// A signed-in account.
#[derive(Debug, Clone)]
pub enum Account {
    Gmail(gmail::Account),
    Outlook(outlook::Account),
}

impl Account {
    pub fn id(&self) -> Uuid {
        match self {
            Self::Gmail(account) => account.id(),
            Self::Outlook(account) => account.id(),
        }
    }

    pub fn email(&self) -> &str {
        match self {
            Self::Gmail(account) => account.email(),
            Self::Outlook(account) => account.email(),
        }
    }

    pub fn access(&self) -> Access {
        match self {
            Self::Gmail(_) => Access::Write,
            Self::Outlook(account) => account.access(),
        }
    }

    /// Makes this the sign-in in the drawer.
    pub async fn keep(&self, drawer: &Drawer) -> Result<(), &'static str> {
        match self {
            Self::Gmail(account) => drawer.put(account.id(), account.saved()).await,
            Self::Outlook(account) => account.keep(drawer).await,
        }
    }

    /// The letters the service finds for `search`, newest first.
    pub async fn search(&self, search: &str, most: usize) -> Result<Vec<Letter>, Trouble> {
        match self {
            Self::Gmail(account) => account.search(search, most).await,
            Self::Outlook(account) => account.search(search, most).await,
        }
    }

    /// What came in for these since `checked`, in seconds. It can have the same letter twice, and ones from before then.
    pub async fn arrived(&self, watches: &[Watch], checked: i64) -> Result<Vec<Heading>, Trouble> {
        match self {
            Self::Gmail(account) => account.arrived(watches, checked).await,
            Self::Outlook(account) => account.arrived(watches, checked).await,
        }
    }

    /// Sends it once. After [`Trouble::NoAnswer`] it may have gone out, and after any other trouble it surely didn't.
    pub async fn send(&self, draft: &Draft) -> Result<(), Trouble> {
        match self {
            Self::Gmail(account) => account.send(draft).await,
            Self::Outlook(account) => account.send(draft).await,
        }
    }

    /// Has the service forget the sign-in, where it can be told.
    pub async fn revoke(&self) -> Result<(), Trouble> {
        match self {
            Self::Gmail(account) => account.revoke().await,
            Self::Outlook(_) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_watched_sender_is_the_address_and_not_the_name() {
        for (from, sender, expected) in [
            ("Anna <Anna@Example.com>", "anna@example.com", true),
            ("anna@example.com", "anna@example.com", true),
            ("anna@example.com <x@evil.net>", "anna@example.com", false),
            ("anna@example.com <>", "anna@example.com", false),
            ("News <news@mail.example.com>", "example.com", true),
            ("News <news@badexample.com>", "example.com", false),
            ("Anna <joanna@example.com>", "anna@example.com", false),
        ] {
            let heading = Heading { id: "1".into(), from: from.into(), subject: String::new(), at: 0 };
            assert_eq!(is_from(sender, &heading), expected, "{from}");
        }
    }

    #[test]
    fn trouble_names_the_right_service_and_says_what_to_do() {
        assert_eq!(Trouble::SignedOut.words(Service::Gmail), "Gmail is signed out. Choose Reconnect in Plugins.");
        assert_eq!(Trouble::SignedOut.words(Service::Outlook), "Outlook is signed out. Choose Reconnect in Plugins.");
        assert_eq!(Trouble::Refused.words(Service::Outlook), "Microsoft refused the request.");
        assert!(Trouble::ReadOnly.words(Service::Outlook).contains("in Plugins"));
    }
}
