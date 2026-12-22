use std::sync::{Arc, Mutex};

use uuid::Uuid;

use super::hush;
use crate::vault::Vault;

/// Where one service's sign-in is kept. A sign-in that was replaced or removed can still get a new token, which must not
/// end up over the one in use.
#[derive(Clone)]
pub struct Drawer(Arc<Inner>);

struct Inner {
    vault: Arc<dyn Vault>,
    /// The sign-in that's in there. Held while writing.
    owner: Mutex<Option<Uuid>>,
}

hush!(Drawer);

impl Drawer {
    pub fn new(vault: Arc<dyn Vault>) -> Self {
        Self(Arc::new(Inner { vault, owner: Mutex::default() }))
    }

    /// Empty when there's nothing. It's `owner`'s from now on, unless another has put something there.
    pub async fn open(&self, owner: Uuid) -> Result<Vec<u8>, &'static str> {
        self.held(move |vault, now| {
            let secret = vault.read()?;
            now.get_or_insert(owner);
            Ok(secret)
        })
        .await
    }

    pub async fn put(&self, owner: Uuid, secret: Vec<u8>) -> Result<(), &'static str> {
        self.held(move |vault, now| {
            vault.write(&secret)?;
            *now = Some(owner);
            Ok(())
        })
        .await
    }

    /// Puts it there only if what's there is this one's.
    pub async fn renew(&self, owner: Uuid, secret: Vec<u8>) -> Result<(), &'static str> {
        self.held(move |vault, now| if *now == Some(owner) { vault.write(&secret) } else { Ok(()) }).await
    }

    pub async fn clear(&self) -> Result<(), &'static str> {
        self.held(|vault, now| {
            *now = None;
            vault.delete()
        })
        .await
    }

    /// Away from the bots' thread, as the system may ask the user something first.
    async fn held<T: Send + 'static>(
        &self, work: impl FnOnce(&dyn Vault, &mut Option<Uuid>) -> Result<T, &'static str> + Send + 'static,
    ) -> Result<T, &'static str> {
        let this = self.clone();
        let done = tokio::task::spawn_blocking(move || work(&*this.0.vault, &mut this.0.owner.lock().unwrap()));
        done.await.unwrap_or(Err("I couldn't use this computer's password store."))
    }
}
