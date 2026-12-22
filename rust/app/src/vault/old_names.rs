//! Secrets were saved under the app's old identifier. This copies them to the names used now, at startup, until it has
//! worked once. The old items stay, so an older version still finds them.

use std::{fs, path::Path};

use guccibot_core::roster::FIRST_ID;

use super::{Item, store};

const OLD: &str = "dev.t3bot.app";
const NEW: &str = "dev.guccibot.app";
/// In the app's folder once everything is copied, so a secret forgotten later doesn't come back.
const DONE: &str = "secrets-renamed";

pub fn copy_over(support: &Path) {
    let done = support.join(DONE);
    if done.exists() {
        return;
    }
    // Every bot may have a Notion connection of its own.
    let mut bots = crate::bot::saved_ids(support);
    if !bots.iter().any(|id| id == FIRST_ID) {
        bots.push(FIRST_ID.into());
    }
    match copy(OLD, NEW, &bots) {
        Ok(()) => {
            if fs::create_dir_all(support).and_then(|()| fs::write(done, "")).is_err() {
                log::warn!("Couldn't note that the saved secrets were copied");
            }
        }
        Err(reason) => log::warn!("Not every saved secret was copied, so it's tried again next time: {reason}"),
    }
}

/// Goes on past a failure, so one item the system won't hand over doesn't hold back the rest.
fn copy(old: &str, new: &str, bots: &[String]) -> Result<(), &'static str> {
    let mut result = Ok(());
    // The Vault's secrets, which bots they're linked to and their approved destinations: many items under one service.
    for kind in ["vault", "vault.links", "vault.destinations"] {
        let (from, to) = (format!("{old}.{kind}"), format!("{new}.{kind}"));
        let item = |service: &str, name: &str| Item {
            service: service.into(),
            account: name.into(),
            target: format!("{service}/{name}"),
        };
        match store::accounts(&from) {
            Ok(names) => {
                for name in names {
                    result = result.and(copy_item(&item(&from, &name), &item(&to, &name)));
                }
            }
            Err(reason) => result = Err(reason),
        }
    }
    // The app's own items: one under each service.
    let own = [("gmail".to_string(), "gmail"), ("elevenlabs".to_string(), "api-key")];
    let notion = bots.iter().map(|bot| (format!("notion.{bot}"), "connection"));
    for (kind, account) in own.into_iter().chain(notion) {
        let item = |prefix: &str| {
            let service = format!("{prefix}.{kind}");
            Item { target: service.clone(), service, account: account.into() }
        };
        result = result.and(copy_item(&item(old), &item(new)));
    }
    result
}

/// Never over what's there already, which is newer.
fn copy_item(from: &Item, to: &Item) -> Result<(), &'static str> {
    if store::read(to)?.is_some() {
        return Ok(());
    }
    match store::read(from)? {
        Some(mut value) => {
            let written = store::write(to, &value);
            value.fill(0);
            written
        }
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{System, Vault};

    #[test]
    fn copies_what_is_under_the_old_name_and_never_over_newer() {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let (old, new) = (format!("dev.guccibot.test.old{id}"), format!("dev.guccibot.test.new{id}"));
        let item =
            |prefix: &str, kind: &str, account| System { service: format!("{prefix}.{kind}"), account, problem: "problem" };
        let notion = format!("notion.{FIRST_ID}");
        item(&old, "gmail", "gmail").write(b"fake-mail").unwrap();
        item(&old, &notion, "connection").write(b"fake-notion").unwrap();
        item(&old, "elevenlabs", "api-key").write(b"fake-older").unwrap();
        item(&new, "elevenlabs", "api-key").write(b"fake-newer").unwrap();

        let copied = copy(&old, &new, &[FIRST_ID.to_string()]);
        let kinds = [("gmail", "gmail"), (notion.as_str(), "connection"), ("elevenlabs", "api-key")];
        let found = kinds.map(|(kind, account)| item(&new, kind, account).read());
        for prefix in [&old, &new] {
            for (kind, account) in kinds {
                item(prefix, kind, account).delete().unwrap();
            }
        }

        assert_eq!(copied, Ok(()));
        assert_eq!(found, [b"fake-mail".to_vec(), b"fake-notion".to_vec(), b"fake-newer".to_vec()].map(Ok));
    }
}
