use super::{STORE, Vault};

pub struct System;

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use security_framework::passwords;

    const SERVICE: &str = "dev.t3bot.app.elevenlabs";
    const ACCOUNT: &str = "api-key";

    impl Vault for System {
        fn read(&self) -> Result<Vec<u8>, &'static str> {
            passwords::get_generic_password(SERVICE, ACCOUNT).map_err(|_| STORE)
        }

        fn write(&self, key: &[u8]) -> Result<(), &'static str> {
            passwords::set_generic_password(SERVICE, ACCOUNT, key).map_err(|_| STORE)
        }

        fn delete(&self) -> Result<(), &'static str> {
            match passwords::delete_generic_password(SERVICE, ACCOUNT) {
                Ok(()) => Ok(()),
                Err(error) if error.code() == -25300 => Ok(()), // errSecItemNotFound
                Err(_) => Err(STORE),
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use windows_sys::{
        Win32::{
            Foundation::{ERROR_NOT_FOUND, GetLastError},
            Security::Credentials::*,
        },
        core::{PCWSTR, w},
    };

    const TARGET: PCWSTR = w!("dev.t3bot.app.elevenlabs");

    impl Vault for System {
        fn read(&self) -> Result<Vec<u8>, &'static str> {
            let mut item = std::ptr::null_mut();
            // The returned blob belongs to the credential until CredFree.
            unsafe {
                if CredReadW(TARGET, CRED_TYPE_GENERIC, 0, &mut item) == 0 {
                    return Err(STORE);
                }
                let blob = (*item).CredentialBlob;
                let key = if blob.is_null() {
                    Err(STORE)
                } else {
                    Ok(std::slice::from_raw_parts(blob, (*item).CredentialBlobSize as usize).to_vec())
                };
                CredFree(item.cast());
                key
            }
        }

        fn write(&self, key: &[u8]) -> Result<(), &'static str> {
            let item = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: TARGET.cast_mut(),
                CredentialBlobSize: key.len() as u32,
                CredentialBlob: key.as_ptr().cast_mut(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                ..Default::default()
            };
            // CredWrite only reads the buffers, both valid for the duration of this call.
            if unsafe { CredWriteW(&item, 0) } == 0 { Err(STORE) } else { Ok(()) }
        }

        fn delete(&self) -> Result<(), &'static str> {
            if unsafe { CredDeleteW(TARGET, CRED_TYPE_GENERIC, 0) != 0 || GetLastError() == ERROR_NOT_FOUND } {
                Ok(())
            } else {
                Err(STORE)
            }
        }
    }
}
