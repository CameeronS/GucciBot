//! The system's own store for secrets: the Keychain on a Mac and Credential Manager on Windows. It keeps the
//! ElevenLabs key and the Vault. Items stay on this computer, and only their names can be listed. Nothing here gives
//! a page a value.

pub(crate) mod https;
pub(crate) mod old_names;
#[cfg(not(any(windows, target_os = "macos")))]
mod store;

use guccibot_core::vault::{Auth, Grant, Secret, SecretName};
use std::sync::Mutex;
use tauri::{Manager, WebviewWindow};

use crate::bot::Bot;

static GRANTS: Mutex<()> = Mutex::new(());

const FAILED: &str = "Couldn't reach secure storage. Check your permissions and try again.";
const LINKED: &[u8] = b"linked";
/// The most Credential Manager keeps in one item.
const MOST: usize = 5 * 512;

/// Where one secret is kept: by service and account on a Mac, by target on Windows.
pub struct Item {
    #[cfg_attr(windows, expect(dead_code))]
    service: String,
    #[cfg_attr(windows, expect(dead_code))]
    account: String,
    #[cfg_attr(target_os = "macos", expect(dead_code))]
    target: String,
}

/// One item of the app's own, such as the ElevenLabs key or a bot's Notion connection.
pub trait Vault: Send + Sync {
    /// Empty when there's nothing.
    fn read(&self) -> Result<Vec<u8>, &'static str>;
    fn write(&self, key: &[u8]) -> Result<(), &'static str>;
    fn delete(&self) -> Result<(), &'static str>;
}

/// An item in the system's store of any length, by service and account on a Mac, and by service alone on Windows.
pub struct System {
    pub service: String,
    pub account: &'static str,
    pub problem: &'static str,
}

impl System {
    fn problem(&self, reason: &'static str) -> &'static str {
        if reason == FAILED { self.problem } else { reason }
    }

    fn item(&self) -> Item {
        Item { service: self.service.clone(), account: self.account.into(), target: self.service.clone() }
    }
}

impl Vault for System {
    fn read(&self) -> Result<Vec<u8>, &'static str> {
        long::read(&self.item()).map(Option::unwrap_or_default).map_err(|reason| self.problem(reason))
    }

    fn write(&self, key: &[u8]) -> Result<(), &'static str> {
        long::write(&self.item(), key).map_err(|reason| self.problem(reason))
    }

    fn delete(&self) -> Result<(), &'static str> {
        long::delete(&self.item()).map_err(|reason| self.problem(reason))
    }
}

/// The Vault: secrets for bots, each an item of its own under one service. Nothing else lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotVault {
    service: String,
}

impl BotVault {
    pub fn system() -> Self {
        Self::named(&crate::stand_in::secret("vault"))
    }

    /// A Vault of its own, for tests.
    pub fn named(service: &str) -> Self {
        Self { service: service.into() }
    }

    fn item(&self, name: &SecretName) -> Item {
        Item { service: self.service.clone(), account: name.to_string(), target: format!("{}/{name}", self.service) }
    }

    /// Read from the store's own list, without a single value.
    pub fn names(&self) -> Result<Vec<SecretName>, String> {
        let mut names: Vec<_> = store::accounts(&self.service)?.iter().filter_map(|name| SecretName::parse(name)).collect();
        names.sort();
        Ok(names)
    }

    /// Adds it, or replaces what it had.
    pub fn save(&self, name: &SecretName, value: &Secret) -> Result<(), String> {
        let value = value.reveal().as_bytes();
        if value.is_empty() {
            return Err("Enter a value to save.".into());
        }
        if cfg!(windows) && value.len() > MOST {
            return Err(format!("Windows keeps at most {MOST} bytes in one secret."));
        }
        let _lock = GRANTS.lock().unwrap();
        self.remove_links(|_, linked| linked == name)?;
        self.remove_matching(|_, grant| grant.name == *name)?;
        Ok(store::write(&self.item(name), value)?)
    }

    /// Adds or replaces the secret and links it to `bot` under the same lock.
    pub fn save_and_link(&self, bot: &str, name: &SecretName, value: &Secret) -> Result<(), String> {
        let value = value.reveal().as_bytes();
        if value.is_empty() {
            return Err("Enter a value to save.".into());
        }
        if cfg!(windows) && value.len() > MOST {
            return Err(format!("Windows keeps at most {MOST} bytes in one secret."));
        }
        let _lock = GRANTS.lock().unwrap();
        self.remove_links(|_, linked| linked == name)?;
        self.remove_matching(|_, grant| grant.name == *name)?;
        store::write(&self.item(name), value)?;
        store::write(&self.link(bot, name), LINKED)?;
        Ok(())
    }

    /// The values for one use, or why there are none.
    pub fn lend(&self, names: &[SecretName]) -> Result<Vec<(SecretName, Secret)>, String> {
        let lend = |name: &SecretName| {
            let missing = || format!("There's no {name} in the Vault. Ask the user for it with (secret {name}: why).");
            let bytes = store::read(&self.item(name))?.ok_or_else(missing)?;
            let value = String::from_utf8(bytes).map_err(|wrong| {
                wrong.into_bytes().fill(0);
                format!("{name} isn't text, so it can't be used.")
            })?;
            Ok((name.clone(), Secret::new(value)))
        };
        names.iter().map(lend).collect()
    }

    // A link is a marker, never a copy of the value. Secret names cannot contain '/'.
    fn link(&self, bot: &str, name: &SecretName) -> Item {
        let service = format!("{}.links", self.service);
        let account = format!("{name}/{bot}");
        Item { target: format!("{service}/{account}"), service, account }
    }

    fn links(&self) -> Result<Vec<(String, SecretName)>, String> {
        let accounts = store::accounts(&format!("{}.links", self.service))?;
        Ok(accounts
            .iter()
            .filter_map(|account| {
                let (name, bot) = account.split_once('/')?;
                Some((bot.to_owned(), SecretName::parse(name)?))
            })
            .collect())
    }

    fn remove_links(&self, matches: impl Fn(&str, &SecretName) -> bool) -> Result<(), String> {
        for (bot, name) in self.links()? {
            if matches(&bot, &name) {
                store::delete(&self.link(&bot, &name))?;
            }
        }
        Ok(())
    }

    pub fn linked(&self, bot: &str) -> Result<Vec<SecretName>, String> {
        let _lock = GRANTS.lock().unwrap();
        Ok(self.links()?.into_iter().filter(|(owner, _)| owner == bot).map(|(_, name)| name).collect())
    }

    pub fn set_link(&self, bot: &str, name: &SecretName, linked: bool) -> Result<(), String> {
        let _lock = GRANTS.lock().unwrap();
        let item = self.link(bot, name);
        if linked {
            if !self.names()?.contains(name) {
                return Err("Choose a saved secret.".into());
            }
            store::write(&item, LINKED)?;
        } else {
            store::delete(&item)?;
        }
        Ok(())
    }

    #[cfg(feature = "direct")]
    pub fn lend_linked(&self, bot: &str, names: &[SecretName]) -> Result<Vec<(SecretName, Secret)>, String> {
        // A link can be revoked while a command waits for approval.
        let _lock = GRANTS.lock().unwrap();
        let links = self.links()?;
        for name in names {
            if !links.iter().any(|(owner, linked)| owner == bot && linked == name) {
                return Err(format!("Link {name} to this bot in Bot settings → Vault."));
            }
        }
        self.lend(names)
    }

    fn destination_service(&self) -> String {
        format!("{}.destinations", self.service)
    }

    fn destination(&self, id: &str) -> Item {
        let service = self.destination_service();
        Item { target: format!("{service}/{id}"), service, account: id.into() }
    }

    fn all(&self) -> Result<Vec<(String, Grant)>, String> {
        let mut grants = vec![];
        for id in store::accounts(&self.destination_service())? {
            if let Some(data) = store::read(&self.destination(&id))? {
                grants.push(serde_json::from_slice(&data).map_err(|_| FAILED)?);
            }
        }
        Ok(grants)
    }

    fn remove_matching(&self, matches: impl Fn(&str, &Grant) -> bool) -> Result<(), String> {
        for (owner, grant) in self.all()? {
            if matches(&owner, &grant) {
                store::delete(&self.destination(&grant.id))?;
            }
        }
        Ok(())
    }

    pub fn forget_bot(&self, bot: &str) {
        let _lock = GRANTS.lock().unwrap();
        let links = self.remove_links(|owner, _| owner == bot);
        if self.remove_matching(|owner, _| owner == bot).is_err() || links.is_err() {
            log::warn!("Could not revoke a deleted bot’s Vault access.");
        }
    }

    pub fn grants(&self, bot: &str) -> Result<Vec<Grant>, String> {
        let _lock = GRANTS.lock().unwrap();
        Ok(self.all()?.into_iter().filter(|(owner, _)| owner == bot).map(|(_, grant)| grant).collect())
    }

    pub fn grant(&self, bot: &str, name: SecretName, url: String, auth: Auth) -> Result<Grant, String> {
        https::validate(&url)?;
        let _lock = GRANTS.lock().unwrap();
        if !self.names()?.contains(&name) {
            return Err("Choose a saved secret.".into());
        }
        for (owner, grant) in self.all()? {
            if owner == bot && grant.name == name && grant.url == url && grant.auth == auth {
                return Ok(grant);
            }
        }
        let grant = Grant { id: uuid::Uuid::new_v4().to_string(), name, url, auth };
        let bytes = serde_json::to_vec(&(bot, &grant)).map_err(|_| FAILED)?;
        if bytes.len() > MOST {
            return Err("Use a shorter URL.".into());
        }
        store::write(&self.destination(&grant.id), &bytes)?;
        Ok(grant)
    }

    pub fn revoke(&self, bot: &str, id: &str) -> Result<(), String> {
        let _lock = GRANTS.lock().unwrap();
        self.remove_matching(|owner, grant| owner == bot && grant.id == id)
    }

    #[cfg(feature = "direct")]
    pub fn for_destination(&self, bot: &str, grant: &Grant) -> Result<Secret, String> {
        let _lock = GRANTS.lock().unwrap();
        let denied = "This destination isn’t approved for this bot. Review access in Bot settings → Vault.";
        let data = store::read(&self.destination(&grant.id))?.ok_or(denied)?;
        let (owner, saved): (String, Grant) = serde_json::from_slice(&data).map_err(|_| denied)?;
        if owner != bot || saved != *grant {
            return Err(denied.into());
        }
        Ok(self.lend(std::slice::from_ref(&grant.name))?.remove(0).1)
    }

    pub fn forget(&self, name: &SecretName) -> Result<(), String> {
        let _lock = GRANTS.lock().unwrap();
        self.remove_links(|_, linked| linked == name)?;
        self.remove_matching(|_, grant| grant.name == *name)?;
        Ok(store::delete(&self.item(name))?)
    }
}

/// The Vault for Settings, which demos don't have.
fn settings_vault(window: &WebviewWindow) -> Result<BotVault, String> {
    if window.label() != "main" {
        return Err("Open Bot settings to change the Vault.".into());
    }
    window.try_state::<BotVault>().map(|vault| vault.inner().clone()).ok_or_else(|| "There's no Vault in demos.".into())
}

/// Away from the window, as the system may ask the user something first.
async fn away<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|_| FAILED.to_string())?
}

#[tauri::command]
pub async fn vault_names(window: WebviewWindow) -> Result<Vec<SecretName>, String> {
    let vault = settings_vault(&window)?;
    away(move || vault.names()).await
}

fn selected(window: &WebviewWindow, bot: &str) -> Result<BotVault, String> {
    let vault = settings_vault(window)?;
    let view = window.state::<Bot>().view();
    let current = view.roster.current();
    if current.id != bot || current.home.is_some() || view.remote_bots.contains(&current.id) {
        return Err("Open the bot on its home computer.".into());
    }
    Ok(vault)
}

#[tauri::command]
pub async fn vault_links(window: WebviewWindow, bot: String) -> Result<Vec<SecretName>, String> {
    let vault = selected(&window, &bot)?;
    away(move || vault.linked(&bot)).await
}

#[tauri::command]
pub async fn set_vault_link(
    window: WebviewWindow, bot: String, name: SecretName, linked: bool,
) -> Result<Vec<SecretName>, String> {
    let vault = selected(&window, &bot)?;
    if linked && window.state::<Bot>().view().roster.group_of(&bot).is_some_and(|group| group.is_team) {
        return Err("Only private bots can link secrets.".into());
    }
    away(move || {
        vault.set_link(&bot, &name, linked)?;
        vault.linked(&bot)
    })
    .await
}

#[tauri::command]
pub async fn vault_grants(window: WebviewWindow, bot: String) -> Result<Vec<Grant>, String> {
    let vault = selected(&window, &bot)?;
    away(move || vault.grants(&bot)).await
}

#[tauri::command]
pub async fn grant_destination(
    window: WebviewWindow, bot: String, name: SecretName, url: String, auth: Auth,
) -> Result<Vec<Grant>, String> {
    let vault = selected(&window, &bot)?;
    if !window.state::<Bot>().view().roster.group_of(&bot).is_some_and(|group| group.is_team) {
        return Err("For a private bot, link the secret in Bot settings → Vault.".into());
    }
    away(move || {
        vault.grant(&bot, name, url, auth)?;
        vault.grants(&bot)
    })
    .await
}

#[tauri::command]
pub async fn revoke_destination(window: WebviewWindow, bot: String, id: String) -> Result<Vec<Grant>, String> {
    let vault = selected(&window, &bot)?;
    away(move || {
        vault.revoke(&bot, &id)?;
        vault.grants(&bot)
    })
    .await
}

/// Adds a secret or replaces one, and returns what's there now. No command gives a value back.
#[tauri::command]
pub async fn save_secret(window: WebviewWindow, name: SecretName, value: String) -> Result<Vec<SecretName>, String> {
    let (vault, value) = (settings_vault(&window)?, Secret::new(value));
    away(move || {
        vault.save(&name, &value)?;
        log::info!("Saved the secret {name} in the Vault");
        vault.names()
    })
    .await
}

#[tauri::command]
pub async fn forget_secret(window: WebviewWindow, name: SecretName) -> Result<Vec<SecretName>, String> {
    let vault = settings_vault(&window)?;
    away(move || {
        vault.forget(&name)?;
        log::info!("Forgot the secret {name}");
        vault.names()
    })
    .await
}

/// Save securely or Cancel on the card in a bot's chat. Cancel has no value.
#[tauri::command]
pub async fn answer_secret(window: WebviewWindow, bot: String, name: SecretName, value: Option<String>) -> Result<(), String> {
    let bots = window.try_state::<Bot>().ok_or("GucciBot isn't ready yet.")?;
    let answered = bots.answer_secret(bot, name, value.map(Secret::new));
    answered.await
}

#[cfg(not(windows))]
use store as long;

/// Credential Manager keeps less in one item than Microsoft's tokens can need, so a longer secret goes in several. The
/// item itself then only says which.
#[cfg(windows)]
mod long {
    use serde::{Deserialize, Serialize};
    use sha2::{Digest, Sha256};
    use uuid::Uuid;

    use super::{FAILED, Item, MOST, store};

    /// What such an item starts with, and no secret does.
    const MARK: &[u8] = b"GucciBot parts ";

    #[derive(Serialize, Deserialize)]
    struct Parts {
        /// New each time, so parts of two secrets never mix.
        id: String,
        count: usize,
        sum: Vec<u8>,
    }

    /// One under `item`, by the name that `store::accounts` gives it.
    fn under(item: &Item, name: &str) -> Item {
        Item { service: item.target.clone(), account: name.into(), target: format!("{}/{name}", item.target) }
    }

    pub fn read(item: &Item) -> Result<Option<Vec<u8>>, &'static str> {
        let Some(found) = store::read(item)? else { return Ok(None) };
        let Some(parts) = found.strip_prefix(MARK) else { return Ok(Some(found)) };
        let whole = match serde_json::from_slice(parts) {
            Ok(parts) => joined(item, &parts)?,
            Err(_) => None,
        };
        if whole.is_none() {
            log::warn!("A saved secret isn't whole any more");
        }
        Ok(whole)
    }

    /// None when anything about it is wrong, so half a secret never passes for one.
    fn joined(item: &Item, parts: &Parts) -> Result<Option<Vec<u8>>, &'static str> {
        let mut whole = vec![];
        for number in 0..parts.count {
            let Some(part) = store::read(&under(item, &format!("{}-{number}", parts.id)))? else { return Ok(None) };
            whole.extend(part);
        }
        Ok(Some(whole).filter(|whole| Sha256::digest(whole).as_slice() == parts.sum))
    }

    /// The old secret stays until the new one is all there.
    pub fn write(item: &Item, value: &[u8]) -> Result<(), &'static str> {
        let old = store::accounts(&item.target)?;
        if value.len() <= MOST && !value.starts_with(MARK) {
            store::write(item, value)?;
        } else {
            let id = Uuid::new_v4().simple().to_string();
            let parts = value.chunks(MOST).enumerate().map(|(number, part)| (under(item, &format!("{id}-{number}")), part));
            let parts: Vec<_> = parts.collect();
            let list = Parts { id, count: parts.len(), sum: Sha256::digest(value).to_vec() };
            let list = [MARK, &serde_json::to_vec(&list).map_err(|_| FAILED)?].concat();
            let written = parts.iter().try_for_each(|(item, part)| store::write(item, part));
            if let Err(reason) = written.and_then(|()| store::write(item, &list)) {
                parts.iter().for_each(|(item, _)| _ = store::delete(item));
                return Err(reason);
            }
        }
        // What can't be removed now goes with the next one.
        old.iter().for_each(|name| _ = store::delete(&under(item, name)));
        Ok(())
    }

    pub fn delete(item: &Item) -> Result<(), &'static str> {
        let parts = store::accounts(&item.target)?;
        let gone = parts.iter().map(|name| store::delete(&under(item, name)));
        gone.fold(store::delete(item), Result::and)
    }
}

#[cfg(target_os = "macos")]
mod store {
    use core_foundation::{
        array::{CFArray, CFArrayRef},
        base::TCFType,
    };
    use security_framework::{
        item::{ItemClass, ItemSearchOptions, Limit, Reference, SearchResult},
        os::macos::keychain::SecKeychain,
    };

    use super::{FAILED, Item};

    /// errSecItemNotFound
    const NOT_FOUND: i32 = -25300;

    fn failure(operation: &str, code: i32) -> &'static str {
        log::warn!("Keychain {operation} failed with OSStatus {code}");
        match code {
            -128 | -25293 => "Keychain access wasn't granted. Try again and allow access when macOS asks.",
            -25308 => "Keychain needs permission. Unlock your login keychain and try again.",
            -25291 => "Keychain is unavailable. Check your login keychain and try again.",
            _ => FAILED,
        }
    }

    fn search(service: &str) -> Result<ItemSearchOptions, &'static str> {
        unsafe extern "C" {
            fn SecKeychainCopySearchList(list: *mut CFArrayRef) -> i32;
        }
        let mut list = std::ptr::null();
        // SAFETY: Security returns a retained array of SecKeychain references on success.
        let status = unsafe { SecKeychainCopySearchList(&mut list) };
        if status != 0 || list.is_null() {
            return Err(failure("open", status));
        }
        let list = unsafe { CFArray::<SecKeychain>::wrap_under_create_rule(list) };
        let keychains: Vec<_> = list.iter().map(|keychain| (*keychain).clone()).collect();
        if keychains.is_empty() {
            return Err(FAILED);
        }
        let mut query = ItemSearchOptions::new();
        query.keychains(&keychains).class(ItemClass::generic_password()).service(service);
        Ok(query)
    }

    pub fn read(item: &Item) -> Result<Option<Vec<u8>>, &'static str> {
        match search(&item.service)?.account(&item.account).load_data(true).search() {
            Ok(mut items) => match items.pop() {
                Some(SearchResult::Data(value)) => Ok(Some(value)),
                _ => Err(FAILED),
            },
            Err(error) if error.code() == NOT_FOUND => Ok(None),
            Err(error) => Err(failure("read", error.code())),
        }
    }

    /// Without reading the value, so macOS never asks.
    pub fn exists(item: &Item) -> Result<bool, &'static str> {
        match search(&item.service)?.account(&item.account).load_attributes(true).search() {
            Ok(items) => Ok(!items.is_empty()),
            Err(error) if error.code() == NOT_FOUND => Ok(false),
            Err(error) => Err(failure("look up", error.code())),
        }
    }

    pub fn write(item: &Item, value: &[u8]) -> Result<(), &'static str> {
        match search(&item.service)?.account(&item.account).load_refs(true).search() {
            Ok(mut items) => match items.pop() {
                Some(SearchResult::Ref(Reference::KeychainItem(mut existing))) => existing.set_password(value),
                _ => return Err(FAILED),
            },
            Err(error) if error.code() == NOT_FOUND => {
                SecKeychain::default().and_then(|keychain| keychain.add_generic_password(&item.service, &item.account, value))
            }
            Err(error) => Err(error),
        }
        .map_err(|error| failure("write", error.code()))
    }

    pub fn delete(item: &Item) -> Result<(), &'static str> {
        match search(&item.service)?.account(&item.account).delete() {
            Err(error) if error.code() != NOT_FOUND => Err(failure("delete", error.code())),
            _ => Ok(()),
        }
    }

    pub fn accounts(service: &str) -> Result<Vec<String>, &'static str> {
        let mut search = search(service)?;
        search.load_attributes(true).limit(Limit::All);
        match search.search() {
            Ok(found) => Ok(found.iter().filter_map(|item| item.simplify_dict()?.remove("acct")).collect()),
            Err(error) if error.code() == NOT_FOUND => Ok(vec![]),
            Err(error) => Err(failure("list", error.code())),
        }
    }
}

#[cfg(windows)]
mod store {
    use std::{
        ffi::OsStr,
        os::windows::ffi::OsStrExt,
        ptr, slice,
        sync::{Mutex, PoisonError},
    };

    use windows_sys::Win32::{
        Foundation::{ERROR_NOT_FOUND, GetLastError},
        Security::Credentials::*,
    };

    use super::{FAILED, Item};

    /// Held for every call. When calls overlap, Credential Manager can miss or lose an item and still say it worked.
    static IN_USE: Mutex<()> = Mutex::new(());

    fn wide(text: &str) -> Vec<u16> {
        OsStr::new(text).encode_wide().chain([0]).collect()
    }

    pub fn read(item: &Item) -> Result<Option<Vec<u8>>, &'static str> {
        let (target, mut found) = (wide(&item.target), ptr::null_mut());
        let _turn = IN_USE.lock().unwrap_or_else(PoisonError::into_inner);
        // The returned blob belongs to the credential until CredFree, so it's copied, and wiped before that.
        unsafe {
            if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 {
                return if GetLastError() == ERROR_NOT_FOUND { Ok(None) } else { Err(FAILED) };
            }
            let (blob, size) = ((*found).CredentialBlob, (*found).CredentialBlobSize as usize);
            let value = (!blob.is_null()).then(|| {
                let value = slice::from_raw_parts(blob, size).to_vec();
                ptr::write_bytes(blob, 0, size);
                value
            });
            CredFree(found.cast());
            value.map(Some).ok_or(FAILED)
        }
    }

    pub fn exists(item: &Item) -> Result<bool, &'static str> {
        Ok(read(item)?.is_some())
    }

    /// Kept for this computer alone, so it never roams with the user's profile.
    pub fn write(item: &Item, value: &[u8]) -> Result<(), &'static str> {
        let target = wide(&item.target);
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_ptr().cast_mut(),
            CredentialBlobSize: value.len() as u32,
            CredentialBlob: value.as_ptr().cast_mut(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        let _turn = IN_USE.lock().unwrap_or_else(PoisonError::into_inner);
        // CredWrite only reads the buffers, both valid for the duration of this call.
        if unsafe { CredWriteW(&credential, 0) } == 0 { Err(FAILED) } else { Ok(()) }
    }

    pub fn delete(item: &Item) -> Result<(), &'static str> {
        let target = wide(&item.target);
        let _turn = IN_USE.lock().unwrap_or_else(PoisonError::into_inner);
        if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) != 0 || GetLastError() == ERROR_NOT_FOUND } {
            Ok(())
        } else {
            Err(FAILED)
        }
    }

    /// What comes after "service/" in the targets that have it. Only the names are read.
    pub fn accounts(service: &str) -> Result<Vec<String>, &'static str> {
        let filter = wide(&format!("{service}/*"));
        let (mut count, mut found) = (0, ptr::null_mut());
        let _turn = IN_USE.lock().unwrap_or_else(PoisonError::into_inner);
        unsafe {
            if CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut found) == 0 {
                return if GetLastError() == ERROR_NOT_FOUND { Ok(vec![]) } else { Err(FAILED) };
            }
            let credentials = slice::from_raw_parts(found, count as usize);
            let targets = credentials.iter().map(|credential| {
                let target = (**credential).TargetName;
                let length = (0..).take_while(|at| *target.add(*at) != 0).count();
                String::from_utf16_lossy(slice::from_raw_parts(target, length))
            });
            let prefix = format!("{service}/");
            let accounts = targets.filter_map(|target| target.strip_prefix(&prefix).map(String::from)).collect();
            CredFree(found.cast());
            Ok(accounts)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real store on this computer, under a service of the test's own that's gone afterwards.
    struct Scratch(BotVault);

    impl Drop for Scratch {
        fn drop(&mut self) {
            for name in self.0.names().unwrap_or_default() {
                _ = self.0.forget(&name);
            }
        }
    }

    #[test]
    fn a_secret_goes_in_and_out_of_the_systems_store_by_name() {
        let vault = Scratch(BotVault::named(&format!("dev.guccibot.test.{}", uuid::Uuid::new_v4().simple())));
        let (vault, name) = (&vault.0, SecretName::parse("GUCCIBOT_TEST_TOKEN").unwrap());
        let names = std::slice::from_ref(&name);
        assert_eq!(vault.names().unwrap(), []);
        assert!(vault.lend(names).unwrap_err().contains("There's no GUCCIBOT_TEST_TOKEN"));

        vault.save(&name, &Secret::new("guccibot-fake-secret-9f2c".into())).unwrap();
        assert_eq!(vault.names().unwrap(), names);
        let lent = vault.lend(names).unwrap();
        assert_eq!((&lent[0].0, lent[0].1.reveal()), (&name, "guccibot-fake-secret-9f2c"));
        vault.save(&name, &Secret::new("guccibot-fake-secret-0a1b".into())).unwrap();
        assert_eq!(vault.lend(names).unwrap()[0].1.reveal(), "guccibot-fake-secret-0a1b");
        assert_eq!(vault.names().unwrap().len(), 1, "replaced, not added");

        vault.forget(&name).unwrap();
        assert_eq!(vault.names().unwrap(), []);
        vault.forget(&name).unwrap();
        assert!(vault.save(&name, &Secret::new(String::new())).is_err());
    }

    #[test]
    fn save_and_link_saves_the_secret_and_links_it_to_the_bot() {
        let vault = Scratch(BotVault::named(&format!("dev.guccibot.test.{}", uuid::Uuid::new_v4().simple())));
        let (vault, name) = (&vault.0, SecretName::parse("GUCCIBOT_LINK_TOKEN").unwrap());
        vault.save_and_link("bot-a", &name, &Secret::new("guccibot-fake-secret-1111".into())).unwrap();
        assert_eq!(vault.names().unwrap(), std::slice::from_ref(&name));
        assert_eq!(vault.linked("bot-a").unwrap(), std::slice::from_ref(&name));
        assert_eq!(vault.linked("bot-b").unwrap(), []);
        assert_eq!(vault.lend(std::slice::from_ref(&name)).unwrap()[0].1.reveal(), "guccibot-fake-secret-1111");
        assert!(vault.save_and_link("bot-a", &name, &Secret::new(String::new())).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn credentials_from_previous_builds_stay_in_the_same_keychain() {
        use security_framework::passwords;
        let service = format!("dev.guccibot.test.{}", uuid::Uuid::new_v4().simple());
        let scratch = Scratch(BotVault::named(&service));
        let item = System { service: service.clone(), account: "TOKEN", problem: FAILED };
        passwords::set_generic_password(&service, "TOKEN", b"fake-old").unwrap();
        passwords::set_generic_password(&service, "OTHER", b"fake-other").unwrap();
        assert_eq!(scratch.0.names().unwrap().len(), 2);
        assert_eq!(item.read().unwrap(), b"fake-old");
        item.write(b"fake-new").unwrap();
        assert_eq!(passwords::get_generic_password(&service, "TOKEN").unwrap(), b"fake-new");
        item.delete().unwrap();
        assert_eq!(passwords::get_generic_password(&service, "TOKEN").unwrap_err().code(), -25300);
        assert_eq!(passwords::get_generic_password(&service, "OTHER").unwrap(), b"fake-other");
    }

    /// A sign-in with Microsoft can take more than Credential Manager has room for in one item.
    #[test]
    fn a_long_secret_goes_in_and_out_whole() {
        let service = format!("dev.guccibot.test.{}", uuid::Uuid::new_v4().simple());
        let item = System { service: service.clone(), account: "test", problem: "problem" };
        let secret = |length: usize, seed: usize| (0..length).map(|it| (it * seed) as u8).collect::<Vec<u8>>();
        let (long, longer) = (secret(MOST * 3 + 7, 3), secret(MOST * 5, 7));
        let mut found = vec![];
        for value in [&long, &longer, &long, &b"short".to_vec()] {
            found.push(item.write(value).and_then(|()| item.read()));
        }
        #[cfg(windows)]
        let left = store::accounts(&service);
        item.write(&longer).unwrap();
        #[cfg(windows)]
        let parts = store::accounts(&service).unwrap();
        item.delete().unwrap();
        assert_eq!(found, [Ok(long.clone()), Ok(longer), Ok(long), Ok(b"short".to_vec())]);
        assert_eq!(item.read(), Ok(vec![]));
        #[cfg(windows)]
        assert_eq!((left, parts.len(), store::accounts(&service)), (Ok(vec![]), 5, Ok(vec![])));
    }

    #[cfg(windows)]
    #[test]
    fn half_a_secret_reads_as_none_and_one_item_from_before_as_it_is() {
        let service = format!("dev.guccibot.test.{}", uuid::Uuid::new_v4().simple());
        let item = System { service: service.clone(), account: "test", problem: "problem" };
        let before: Vec<u8> = (0..MOST).map(|it| it as u8).collect();
        store::write(&item.item(), &before).unwrap();
        let read_before = item.read();

        item.write(&vec![b'a'; MOST * 2]).unwrap();
        let mut parts = store::accounts(&service).unwrap();
        parts.sort();
        let part = |name: &str| Item { service: service.clone(), account: name.into(), target: format!("{service}/{name}") };
        store::write(&part(&parts[1]), b"another").unwrap();
        let mixed = item.read();
        store::delete(&part(&parts[1])).unwrap();
        let missing = item.read();
        // Nothing of a write that failed half way counts.
        store::write(&part("half-0"), b"half").unwrap();
        let written = item.write(b"new").and_then(|()| item.read());
        let left = store::accounts(&service);
        item.delete().unwrap();
        assert_eq!((read_before, mixed, missing), (Ok(before), Ok(vec![]), Ok(vec![])));
        assert_eq!((written, left), (Ok(b"new".to_vec()), Ok(vec![])));
    }

    #[test]
    fn an_item_of_the_apps_own_goes_in_and_out() {
        let service = format!("dev.guccibot.test.{}", uuid::Uuid::new_v4().simple());
        let item = System { service, account: "test", problem: "problem" };
        assert_eq!(item.read(), Ok(vec![]));
        // As much as Windows allows, and more than text.
        let long: Vec<u8> = (0..MOST).map(|it| it as u8).collect();
        let written = item.write(b"first").and_then(|()| item.write(&long)).and_then(|()| item.read());
        item.delete().unwrap();
        assert_eq!((written, item.read()), (Ok(long), Ok(vec![])));
    }
}
