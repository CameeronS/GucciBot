pub trait Vault: Send + Sync {
    fn read(&self) -> Result<Vec<u8>, &'static str>;
    fn write(&self, key: &[u8]) -> Result<(), &'static str>;
    fn delete(&self) -> Result<(), &'static str>;
}

pub struct System {
    pub service: String,
    #[cfg_attr(windows, allow(dead_code))]
    pub account: &'static str,
    pub problem: &'static str,
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use security_framework::passwords;

    impl Vault for System {
        fn read(&self) -> Result<Vec<u8>, &'static str> {
            match passwords::get_generic_password(&self.service, self.account) {
                Ok(key) => Ok(key),
                Err(error) if error.code() == -25300 => Ok(vec![]),
                Err(_) => Err(self.problem),
            }
        }

        fn write(&self, key: &[u8]) -> Result<(), &'static str> {
            passwords::set_generic_password(&self.service, self.account, key).map_err(|_| self.problem)
        }

        fn delete(&self) -> Result<(), &'static str> {
            match passwords::delete_generic_password(&self.service, self.account) {
                Ok(()) => Ok(()),
                Err(error) if error.code() == -25300 => Ok(()), // errSecItemNotFound
                Err(_) => Err(self.problem),
            }
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use windows_sys::Win32::{
        Foundation::{ERROR_NOT_FOUND, GetLastError},
        Security::Credentials::*,
    };

    impl Vault for System {
        fn read(&self) -> Result<Vec<u8>, &'static str> {
            let target: Vec<_> = self.service.encode_utf16().chain([0]).collect();
            let mut item = std::ptr::null_mut();
            // The returned blob belongs to the credential until CredFree.
            unsafe {
                if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut item) == 0 {
                    return if GetLastError() == ERROR_NOT_FOUND { Ok(vec![]) } else { Err(self.problem) };
                }
                let blob = (*item).CredentialBlob;
                let key = if blob.is_null() {
                    Err(self.problem)
                } else {
                    Ok(std::slice::from_raw_parts(blob, (*item).CredentialBlobSize as usize).to_vec())
                };
                CredFree(item.cast());
                key
            }
        }

        fn write(&self, key: &[u8]) -> Result<(), &'static str> {
            let target: Vec<_> = self.service.encode_utf16().chain([0]).collect();
            let item = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: target.as_ptr().cast_mut(),
                CredentialBlobSize: key.len() as u32,
                CredentialBlob: key.as_ptr().cast_mut(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                ..Default::default()
            };
            // CredWrite only reads the buffers, both valid for the duration of this call.
            if unsafe { CredWriteW(&item, 0) } == 0 { Err(self.problem) } else { Ok(()) }
        }

        fn delete(&self) -> Result<(), &'static str> {
            let target: Vec<_> = self.service.encode_utf16().chain([0]).collect();
            if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) != 0 || GetLastError() == ERROR_NOT_FOUND } {
                Ok(())
            } else {
                Err(self.problem)
            }
        }
    }
}
