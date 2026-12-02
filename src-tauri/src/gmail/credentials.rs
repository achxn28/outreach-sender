use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
pub(super) struct Credentials {
    pub(super) client_id: String,
    pub(super) email: String,
    pub(super) refresh_token: String,
}

#[cfg(target_os = "macos")]
mod platform {
    use super::Credentials;
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    const ITEM: &str = "gmail-oauth";
    const ITEM_NOT_FOUND: i32 = -25300;

    pub(super) fn read(service: &str) -> Result<Option<Credentials>, String> {
        match get_generic_password(service, ITEM) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| "Saved Gmail credentials could not be read.".into()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(_) => Err("macOS Keychain could not be accessed.".into()),
        }
    }

    pub(super) fn save(service: &str, credentials: &Credentials) -> Result<(), String> {
        let bytes = serde_json::to_vec(credentials)
            .map_err(|_| "Gmail credentials could not be encoded.".to_string())?;
        set_generic_password(service, ITEM, &bytes)
            .map_err(|_| "Gmail credentials could not be saved to macOS Keychain.".into())
    }

    pub(super) fn forget(service: &str) -> Result<(), String> {
        match delete_generic_password(service, ITEM) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
            Err(_) => Err("Gmail credentials could not be removed from macOS Keychain.".into()),
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::Credentials;
    const ERROR: &str = "Gmail sign-in requires macOS Keychain.";

    pub(super) fn read(_: &str) -> Result<Option<Credentials>, String> {
        Err(ERROR.into())
    }
    pub(super) fn save(_: &str, _: &Credentials) -> Result<(), String> {
        Err(ERROR.into())
    }
    pub(super) fn forget(_: &str) -> Result<(), String> {
        Err(ERROR.into())
    }
}

pub(super) fn read(service: &str) -> Result<Option<Credentials>, String> {
    platform::read(service)
}
pub(super) fn save(service: &str, credentials: &Credentials) -> Result<(), String> {
    platform::save(service, credentials)
}
pub(super) fn forget(service: &str) -> Result<(), String> {
    platform::forget(service)
}
