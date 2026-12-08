use super::{mint, KeyError};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

const SERVICE: &str = "app.whelk.server-api-key";
const DATABASE_ACCOUNT: &str = "whelk.database.key";
const DEVICE_ACCOUNT: &str = "whelk.device.key";
const OVERLAY_ACCOUNT: &str = "whelk.overlay.key";
const OVERLAY_INVITE_ACCOUNT: &str = "whelk.overlay.invite";
const SYNC_ACCOUNT: &str = "whelk.sync.key";
const LEGACY_LICENSE_ACCOUNT: &str = "teams";

use security_framework_sys::base::errSecItemNotFound as ITEM_NOT_FOUND;

fn read(account: &str) -> Result<Option<String>, KeyError> {
    #[cfg(test)]
    if let Some(result) = tests::scratch::read(account) {
        return result;
    }
    match get_generic_password(SERVICE, account) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| KeyError::Unreadable),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
        Err(error) => Err(KeyError::Unavailable(error.to_string())),
    }
}

// The item lands in the login keychain through SecKeychainAddGenericPassword,
// which takes no accessibility class: on macOS that attribute belongs to the
// data-protection keychain the iOS-style SecItem API writes, and a generic
// password in the login keychain is protected by the keychain's own lock and
// the item's ACL (this program, by code signature). There is no class to pin
// here, so none is asserted (RD-852).
fn write(account: &str, secret: &str) -> Result<(), KeyError> {
    #[cfg(test)]
    if let Some(result) = tests::scratch::write(account, secret) {
        return result;
    }
    set_generic_password(SERVICE, account, secret.as_bytes())
        .map_err(|error| KeyError::Unavailable(error.to_string()))
}

fn forget(account: &str) -> Result<(), KeyError> {
    #[cfg(test)]
    if let Some(result) = tests::scratch::forget(account) {
        return result;
    }
    match delete_generic_password(SERVICE, account) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
        Err(error) => Err(KeyError::Unavailable(error.to_string())),
    }
}

pub fn database_key() -> Result<String, KeyError> {
    if let Some(existing) = read(DATABASE_ACCOUNT)? {
        if !existing.is_empty() {
            return Ok(existing);
        }
    }
    let minted = mint();
    write(DATABASE_ACCOUNT, &minted)?;
    Ok(minted)
}

pub fn device_key() -> Result<String, KeyError> {
    if let Some(existing) = read(DEVICE_ACCOUNT)? {
        if !existing.is_empty() {
            return Ok(existing);
        }
    }
    let minted = mint();
    write(DEVICE_ACCOUNT, &minted)?;
    Ok(minted)
}

pub fn overlay_private_key() -> Result<String, KeyError> {
    if let Some(existing) = read(OVERLAY_ACCOUNT)? {
        if !existing.is_empty() {
            return Ok(existing);
        }
    }
    let minted = super::mint_overlay_key();
    write(OVERLAY_ACCOUNT, &minted)?;
    Ok(minted)
}

pub fn forget_overlay_private_key() -> Result<(), KeyError> {
    forget(OVERLAY_ACCOUNT)
}

pub fn overlay_invite() -> Result<Option<String>, KeyError> {
    read(OVERLAY_INVITE_ACCOUNT)
}

pub fn store_overlay_invite(raw: &str) -> Result<(), KeyError> {
    write(OVERLAY_INVITE_ACCOUNT, raw)
}

pub fn forget_overlay_invite() -> Result<(), KeyError> {
    forget(OVERLAY_INVITE_ACCOUNT)
}

pub fn sync_key() -> Result<Option<String>, KeyError> {
    read(SYNC_ACCOUNT)
}

pub fn store_sync_key(raw: &str) -> Result<(), KeyError> {
    write(SYNC_ACCOUNT, raw)
}

pub fn forget_sync_key() -> Result<(), KeyError> {
    forget(SYNC_ACCOUNT)
}

pub fn store_server_key(server_id: &str, secret: &str) -> Result<(), KeyError> {
    write(server_id, secret)
}

pub fn forget_server_key(server_id: &str) -> Result<(), KeyError> {
    forget(server_id)
}

pub fn server_key(server_id: &str) -> Result<Option<String>, KeyError> {
    read(server_id)
}

pub fn forget_legacy_license() -> Result<(), KeyError> {
    forget(LEGACY_LICENSE_ACCOUNT)
}

#[cfg(test)]
mod tests {
    pub(super) mod scratch {
        use super::super::{KeyError, ITEM_NOT_FOUND, SERVICE};
        use security_framework::os::macos::keychain::{CreateOptions, SecKeychain};
        use std::cell::RefCell;

        thread_local! {
            static KEYCHAIN: RefCell<Option<(SecKeychain, std::path::PathBuf)>> =
                const { RefCell::new(None) };
        }

        pub struct Installed;

        impl Drop for Installed {
            fn drop(&mut self) {
                KEYCHAIN.with(|slot| {
                    if let Some((_, path)) = slot.borrow_mut().take() {
                        let _ = std::process::Command::new("/usr/bin/security")
                            .arg("delete-keychain")
                            .arg(&path)
                            .output();
                        let _ = std::fs::remove_file(&path);
                    }
                });
            }
        }

        pub fn install() -> Installed {
            let path = std::env::temp_dir().join(format!(
                "whelk-record-test-{}-{:?}.keychain-db",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_file(&path);
            let mut keychain = CreateOptions::new()
                .password("whelk-record-test")
                .prompt_user(false)
                .create(&path)
                .expect("a scratch keychain");
            keychain
                .unlock(Some("whelk-record-test"))
                .expect("the scratch keychain unlocks");
            KEYCHAIN.with(|slot| *slot.borrow_mut() = Some((keychain, path)));
            Installed
        }

        fn with<T>(act: impl FnOnce(&SecKeychain) -> T) -> Option<T> {
            KEYCHAIN.with(|slot| slot.borrow().as_ref().map(|(keychain, _)| act(keychain)))
        }

        pub fn read(account: &str) -> Option<Result<Option<String>, KeyError>> {
            with(
                |keychain| match keychain.find_generic_password(SERVICE, account) {
                    Ok((password, _)) => String::from_utf8(password.to_vec())
                        .map(Some)
                        .map_err(|_| KeyError::Unreadable),
                    Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
                    Err(error) => Err(KeyError::Unavailable(error.to_string())),
                },
            )
        }

        pub fn write(account: &str, secret: &str) -> Option<Result<(), KeyError>> {
            with(|keychain| {
                keychain
                    .set_generic_password(SERVICE, account, secret.as_bytes())
                    .map_err(|error| KeyError::Unavailable(error.to_string()))
            })
        }

        pub fn forget(account: &str) -> Option<Result<(), KeyError>> {
            with(
                |keychain| match keychain.find_generic_password(SERVICE, account) {
                    Ok((_, item)) => {
                        item.delete();
                        Ok(())
                    }
                    Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
                    Err(error) => Err(KeyError::Unavailable(error.to_string())),
                },
            )
        }
    }

    fn swift(path: &str, needle: &str) -> Option<String> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let text = std::fs::read_to_string(root.join(path)).ok()?;
        let line = text.lines().find(|line| line.contains(needle))?;
        let start = line.find('"')? + 1;
        let rest = &line[start..];
        Some(rest[..rest.find('"')?].to_string())
    }

    #[test]
    fn the_item_shape_is_the_one_the_apple_client_writes() {
        let service = swift(
            "WhelkKit/Sources/WhelkKit/Storage/ServerStore.swift",
            "service: String = ",
        )
        .expect("the Swift default service is readable");
        let account = swift(
            "WhelkKit/Sources/WhelkKit/Storage/DatabaseKey.swift",
            "static let account",
        )
        .expect("the Swift database-key account is readable");

        assert_eq!(super::SERVICE, service);
        assert_eq!(super::DATABASE_ACCOUNT, account);
    }

    #[test]
    fn a_missing_item_reads_as_absence_rather_than_failure() {
        let _scratch = scratch::install();
        match super::read("app.whelk.an-account-nothing-ever-wrote") {
            Ok(None) => {}
            other => panic!(
                "a missing item must read as absence, so database_key() can mint. got {other:?}"
            ),
        }
    }

    #[test]
    fn the_legacy_license_purge_removes_the_orphaned_item() {
        let _scratch = scratch::install();
        super::write(super::LEGACY_LICENSE_ACCOUNT, "legacy-seat-token")
            .expect("the scratch keychain takes a write");
        assert_eq!(
            super::read(super::LEGACY_LICENSE_ACCOUNT)
                .unwrap()
                .as_deref(),
            Some("legacy-seat-token")
        );
        super::forget_legacy_license().expect("the legacy purge must not fail");
        match super::read(super::LEGACY_LICENSE_ACCOUNT) {
            Ok(None) => {}
            other => panic!(
                "the legacy license at service {}, account {} must be gone after the purge. got {other:?}",
                super::SERVICE,
                super::LEGACY_LICENSE_ACCOUNT
            ),
        }
    }

    #[test]
    fn a_test_write_stays_in_the_scratch_keychain() {
        let account = format!("whelk.test.{}", std::process::id());
        {
            let _scratch = scratch::install();
            super::write(&account, "scratch-only").expect("the scratch keychain takes a write");
            assert_eq!(
                super::read(&account).unwrap().as_deref(),
                Some("scratch-only")
            );
        }
        match security_framework::passwords::get_generic_password(super::SERVICE, &account) {
            Err(error) => assert_eq!(error.code(), super::ITEM_NOT_FOUND),
            Ok(_) => panic!("a test wrote {account} to the login keychain"),
        }
    }

    #[test]
    fn the_not_found_status_is_the_frameworks_own() {
        assert_eq!(
            super::ITEM_NOT_FOUND,
            security_framework_sys::base::errSecItemNotFound
        );
    }
}
