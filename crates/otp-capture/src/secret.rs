//! Secure OS credential storage for the dedicated Smart Capture API key.

#[cfg(target_os = "windows")]
const TARGET_NAME: &str = "KeyMail/otp-capture/ai-api-key";

#[cfg(target_os = "windows")]
mod imp {
    use super::TARGET_NAME;
    use std::ptr;
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn save_api_key(key: &str) -> Result<(), String> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return clear_api_key();
        }
        let mut target = wide(TARGET_NAME);
        let bytes = trimmed.as_bytes();
        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            Comment: ptr::null_mut(),
            LastWritten: Default::default(),
            CredentialBlobSize: u32::try_from(bytes.len())
                .map_err(|_| "API key is too long".to_owned())?,
            CredentialBlob: bytes.as_ptr().cast_mut(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: ptr::null_mut(),
            TargetAlias: ptr::null_mut(),
            UserName: ptr::null_mut(),
        };
        let ok = unsafe { CredWriteW(&cred, 0) };
        if ok == 0 {
            Err(format!(
                "Could not store API key in Windows Credential Manager (code {})",
                std::io::Error::last_os_error()
            ))
        } else {
            Ok(())
        }
    }

    pub fn load_api_key() -> Option<String> {
        let target = wide(TARGET_NAME);
        let mut ptr_cred: *mut CREDENTIALW = ptr::null_mut();
        let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr_cred) };
        if ok == 0 || ptr_cred.is_null() {
            return None;
        }
        let key = unsafe {
            let cred = &*ptr_cred;
            if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
                None
            } else {
                let slice = std::slice::from_raw_parts(
                    cred.CredentialBlob,
                    cred.CredentialBlobSize as usize,
                );
                String::from_utf8(slice.to_vec())
                    .ok()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
            }
        };
        unsafe { CredFree(ptr_cred.cast()) };
        key
    }

    pub fn clear_api_key() -> Result<(), String> {
        let target = wide(TARGET_NAME);
        let ok = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            // Ignore ERROR_NOT_FOUND (1168) when clearing an already-empty key.
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(1168) {
                return Ok(());
            }
            return Err(format!("Could not remove API key: {err}"));
        }
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use std::sync::Mutex;

    static FALLBACK_KEY: Mutex<Option<String>> = Mutex::new(None);

    pub fn save_api_key(key: &str) -> Result<(), String> {
        let trimmed = key.trim();
        let mut slot = FALLBACK_KEY.lock().unwrap_or_else(|e| e.into_inner());
        *slot = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        Ok(())
    }

    pub fn load_api_key() -> Option<String> {
        FALLBACK_KEY
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn clear_api_key() -> Result<(), String> {
        *FALLBACK_KEY.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }
}

pub fn save_api_key(key: &str) -> Result<(), String> {
    imp::save_api_key(key)
}

pub fn load_api_key() -> Option<String> {
    imp::load_api_key()
}

pub fn has_api_key() -> bool {
    load_api_key().is_some()
}

pub fn clear_api_key() -> Result<(), String> {
    imp::clear_api_key()
}
