//! The computer's own store for secrets: Keychain on a Mac, Credential Manager on Windows.

pub trait Vault: Send + Sync {
    fn read(&self) -> Result<Vec<u8>, &'static str>;
    fn write(&self, secret: &[u8]) -> Result<(), &'static str>;
    fn delete(&self) -> Result<(), &'static str>;
}

/// One secret. Windows finds it by `service` alone, and holds at most 2560 bytes.
pub struct System {
    pub service: &'static str,
    pub account: &'static str,
    /// What to say when the store doesn't cooperate.
    pub problem: &'static str,
}

#[cfg(target_os = "macos")]
mod mac {
    use security_framework::passwords;

    use super::{System, Vault};

    impl Vault for System {
        fn read(&self) -> Result<Vec<u8>, &'static str> {
            passwords::get_generic_password(self.service, self.account).map_err(|_| self.problem)
        }

        fn write(&self, secret: &[u8]) -> Result<(), &'static str> {
            passwords::set_generic_password(self.service, self.account, secret).map_err(|_| self.problem)
        }

        fn delete(&self) -> Result<(), &'static str> {
            match passwords::delete_generic_password(self.service, self.account) {
                Ok(()) => Ok(()),
                Err(error) if error.code() == -25300 => Ok(()), // errSecItemNotFound
                Err(_) => Err(self.problem),
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use windows_sys::Win32::{
        Foundation::{ERROR_NOT_FOUND, GetLastError},
        Security::Credentials::*,
    };

    use super::{System, Vault};

    /// Text the way Windows takes it, which ends at the first zero.
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    impl Vault for System {
        fn read(&self) -> Result<Vec<u8>, &'static str> {
            let target = wide(self.service);
            let mut item = std::ptr::null_mut();
            // The returned blob belongs to the credential until CredFree.
            unsafe {
                if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut item) == 0 {
                    return Err(self.problem);
                }
                let blob = (*item).CredentialBlob;
                let secret = if blob.is_null() {
                    Err(self.problem)
                } else {
                    Ok(std::slice::from_raw_parts(blob, (*item).CredentialBlobSize as usize).to_vec())
                };
                CredFree(item.cast());
                secret
            }
        }

        fn write(&self, secret: &[u8]) -> Result<(), &'static str> {
            let (mut target, mut account) = (wide(self.service), wide(self.account));
            let item = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: target.as_mut_ptr(),
                UserName: account.as_mut_ptr(),
                CredentialBlobSize: secret.len() as u32,
                CredentialBlob: secret.as_ptr().cast_mut(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                ..Default::default()
            };
            // CredWrite only reads the buffers, all valid for the duration of this call.
            if unsafe { CredWriteW(&item, 0) } == 0 { Err(self.problem) } else { Ok(()) }
        }

        fn delete(&self) -> Result<(), &'static str> {
            let target = wide(self.service);
            if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) != 0 || GetLastError() == ERROR_NOT_FOUND } {
                Ok(())
            } else {
                Err(self.problem)
            }
        }
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;

    struct Tidy(System);

    impl Drop for Tidy {
        fn drop(&mut self) {
            _ = self.0.delete();
        }
    }

    #[test]
    fn this_computer_keeps_replaces_and_forgets_a_secret() {
        let service = format!("dev.t3bot.app.test.{}", uuid::Uuid::new_v4()).leak();
        let tidy = Tidy(System { service, account: "test", problem: "problem" });
        let vault = &tidy.0;
        assert_eq!(vault.read(), Err("problem"));
        vault.write(b"first").unwrap();
        assert_eq!(vault.read().unwrap(), b"first");
        // As long as Windows allows, and more than text.
        let long: Vec<u8> = (0..2560).map(|it| it as u8).collect();
        vault.write(&long).unwrap();
        assert_eq!(vault.read().unwrap(), long);
        vault.delete().unwrap();
        assert_eq!(vault.read(), Err("problem"));
        vault.delete().unwrap();
    }
}
