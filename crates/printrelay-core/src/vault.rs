//! OS-protected storage for station bearer tokens.
//!
//! - **Windows (`feature = "dpapi"`):** DPAPI (`CryptProtectData`, current-user scope).
//! - **macOS (`feature = "keychain"`):** Login Keychain generic password.
//! - **Fallback / Linux / CI:** Returns `Ok(None)` so callers persist the token inside a `0600` file.

use thiserror::Error;

/// Default macOS Keychain service name for the station bearer token.
pub const DEFAULT_KEYCHAIN_SERVICE: &str = "io.printrelay.agent.station-token";

#[cfg_attr(not(all(windows, feature = "dpapi")), allow(dead_code))]
const DPAPI_PREFIX: &str = "dpapi:v1:";
const KEYCHAIN_MARKER: &str = "keychain:v1";

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("OS secret store error: {0}")]
    Os(String),
    #[error("unrecognized sealed station token format")]
    UnknownFormat,
}

/// Seals and opens station bearer tokens.
pub trait TokenVault: Send + Sync {
    /// Seals `token`, returning an opaque marker/ciphertext to store in config JSON,
    /// or `None` when no OS vault is active and the caller should store the token in a `0600` file.
    ///
    /// # Errors
    /// Returns [`VaultError`] if the underlying OS vault refuses the operation.
    fn seal(&self, station_id: &str, token: &str) -> Result<Option<String>, VaultError>;

    /// Opens a value previously returned by [`TokenVault::seal`].
    ///
    /// # Errors
    /// Returns [`VaultError`] if the format is unrecognized or the vault refuses to open it.
    fn open(&self, station_id: &str, sealed: &str) -> Result<String, VaultError>;

    /// Deletes any secret stored outside the config file (best effort).
    fn forget(&self, station_id: &str);
}

/// Explicitly disables OS secret stores so tokens stay in a `0600` file (ideal for CI/tests).
#[derive(Debug, Default, Clone, Copy)]
pub struct FileVault;

impl TokenVault for FileVault {
    fn seal(&self, _station_id: &str, _token: &str) -> Result<Option<String>, VaultError> {
        Ok(None)
    }

    fn open(&self, _station_id: &str, _sealed: &str) -> Result<String, VaultError> {
        Err(VaultError::UnknownFormat)
    }

    fn forget(&self, _station_id: &str) {}
}

/// Platform secret store using macOS Keychain (`feature = "keychain"`), Windows DPAPI
/// (`feature = "dpapi"`), or `0600` file fallback otherwise.
#[derive(Debug, Clone)]
pub struct OsVault {
    keychain_service: String,
}

impl Default for OsVault {
    fn default() -> Self {
        Self::new(DEFAULT_KEYCHAIN_SERVICE)
    }
}

impl OsVault {
    #[must_use]
    pub fn new(keychain_service: impl Into<String>) -> Self {
        Self {
            keychain_service: keychain_service.into(),
        }
    }

    #[must_use]
    pub fn keychain_service(&self) -> &str {
        &self.keychain_service
    }
}

#[cfg(all(windows, feature = "dpapi"))]
mod dpapi {
    use super::VaultError;
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use windows::core::PCWSTR;

    fn take_blob(blob: &CRYPT_INTEGER_BLOB) -> Vec<u8> {
        if blob.pbData.is_null() {
            return Vec::new();
        }
        // SAFETY: DPAPI allocated `cbData` bytes at `pbData` with LocalAlloc.
        unsafe {
            let bytes = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
            let _ = LocalFree(Some(HLOCAL(blob.pbData.cast())));
            bytes
        }
    }

    pub fn protect(plain: &[u8]) -> Result<Vec<u8>, VaultError> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(plain.len()).map_err(|e| VaultError::Os(e.to_string()))?,
            pbData: plain.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` borrows `plain` for the duration of the call.
        unsafe {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
        .map_err(|e| VaultError::Os(e.to_string()))?;
        Ok(take_blob(&output))
    }

    pub fn unprotect(sealed: &[u8]) -> Result<Vec<u8>, VaultError> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(sealed.len()).map_err(|e| VaultError::Os(e.to_string()))?,
            pbData: sealed.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` borrows `sealed` for the duration of the call.
        unsafe {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
        .map_err(|e| VaultError::Os(e.to_string()))?;
        Ok(take_blob(&output))
    }
}

impl TokenVault for OsVault {
    #[cfg(all(windows, feature = "dpapi"))]
    fn seal(&self, _station_id: &str, token: &str) -> Result<Option<String>, VaultError> {
        use base64::Engine as _;
        let sealed = dpapi::protect(token.as_bytes())?;
        Ok(Some(format!(
            "{DPAPI_PREFIX}{}",
            base64::engine::general_purpose::STANDARD.encode(sealed)
        )))
    }

    #[cfg(all(target_os = "macos", feature = "keychain"))]
    fn seal(&self, station_id: &str, token: &str) -> Result<Option<String>, VaultError> {
        security_framework::passwords::set_generic_password(
            &self.keychain_service,
            station_id,
            token.as_bytes(),
        )
        .map_err(|e| VaultError::Os(e.to_string()))?;
        Ok(Some(KEYCHAIN_MARKER.to_string()))
    }

    #[cfg(not(any(
        all(windows, feature = "dpapi"),
        all(target_os = "macos", feature = "keychain")
    )))]
    fn seal(&self, _station_id: &str, _token: &str) -> Result<Option<String>, VaultError> {
        Ok(None)
    }

    fn open(&self, station_id: &str, sealed: &str) -> Result<String, VaultError> {
        if let Some(encoded) = sealed.strip_prefix(DPAPI_PREFIX) {
            return open_dpapi(encoded);
        }
        if sealed == KEYCHAIN_MARKER {
            return open_keychain(&self.keychain_service, station_id);
        }
        Err(VaultError::UnknownFormat)
    }

    fn forget(&self, station_id: &str) {
        forget_keychain(&self.keychain_service, station_id);
    }
}

#[cfg(all(windows, feature = "dpapi"))]
fn open_dpapi(encoded: &str) -> Result<String, VaultError> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| VaultError::UnknownFormat)?;
    let plain = dpapi::unprotect(&bytes)?;
    String::from_utf8(plain).map_err(|_| VaultError::UnknownFormat)
}

#[cfg(not(all(windows, feature = "dpapi")))]
fn open_dpapi(_encoded: &str) -> Result<String, VaultError> {
    Err(VaultError::Os(
        "DPAPI-sealed tokens can only be opened on Windows with feature `dpapi`".to_string(),
    ))
}

#[cfg(all(target_os = "macos", feature = "keychain"))]
fn open_keychain(service: &str, station_id: &str) -> Result<String, VaultError> {
    let bytes = security_framework::passwords::get_generic_password(service, station_id)
        .map_err(|e| VaultError::Os(e.to_string()))?;
    String::from_utf8(bytes).map_err(|_| VaultError::UnknownFormat)
}

#[cfg(not(all(target_os = "macos", feature = "keychain")))]
fn open_keychain(_service: &str, _station_id: &str) -> Result<String, VaultError> {
    Err(VaultError::Os(
        "Keychain-sealed tokens can only be opened on macOS with feature `keychain`".to_string(),
    ))
}

#[cfg(all(target_os = "macos", feature = "keychain"))]
fn forget_keychain(service: &str, station_id: &str) {
    let _ = security_framework::passwords::delete_generic_password(service, station_id);
}

#[cfg(not(all(target_os = "macos", feature = "keychain")))]
const fn forget_keychain(_service: &str, _station_id: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_vault_always_returns_none() {
        let vault = FileVault;
        assert!(
            vault
                .seal("station-1", "prst_token")
                .expect("seal")
                .is_none()
        );
        assert!(matches!(
            vault.open("station-1", "unknown"),
            Err(VaultError::UnknownFormat)
        ));
    }

    #[test]
    fn os_vault_rejects_unknown_format() {
        let vault = OsVault::default();
        assert!(matches!(
            vault.open("station-1", "rot13:abc"),
            Err(VaultError::UnknownFormat)
        ));
    }

    #[cfg(not(any(
        all(windows, feature = "dpapi"),
        all(target_os = "macos", feature = "keychain")
    )))]
    #[test]
    fn os_vault_falls_back_to_file_without_platform_feature() {
        let vault = OsVault::default();
        assert!(vault.seal("station-1", "prst_x").expect("seal").is_none());
    }
}
