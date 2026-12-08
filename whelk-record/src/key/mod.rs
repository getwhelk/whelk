#[cfg(target_os = "macos")]
mod keychain;
#[cfg(not(target_os = "macos"))]
mod secret_service;

#[cfg(target_os = "macos")]
pub use keychain::{
    database_key, device_key, forget_legacy_license, forget_overlay_invite,
    forget_overlay_private_key, forget_server_key, forget_sync_key, overlay_invite,
    overlay_private_key, server_key, store_overlay_invite, store_server_key, store_sync_key,
    sync_key,
};
#[cfg(not(target_os = "macos"))]
pub use secret_service::{
    database_key, device_key, forget_legacy_license, forget_overlay_invite,
    forget_overlay_private_key, forget_server_key, forget_sync_key, overlay_invite,
    overlay_private_key, server_key, store_overlay_invite, store_server_key, store_sync_key,
    sync_key,
};

#[derive(Debug)]
pub enum KeyError {
    Unavailable(String),
    Unreadable,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyError::Unavailable(detail) => {
                #[cfg(target_os = "macos")]
                let sentence = "the Keychain could not be reached, so the record cannot be opened. Unlock your login keychain and start Whelk again.";
                #[cfg(not(target_os = "macos"))]
                let sentence = "the login keyring could not be reached, so the record cannot be opened. Unlock your keyring and start Whelk again.";
                write!(f, "{sentence} ({detail})")
            }
            KeyError::Unreadable => write!(
                f,
                "the stored key is not readable. Do not delete the database: the record is intact and the key is what is wrong."
            ),
        }
    }
}

pub fn device_key_bytes() -> Result<Vec<u8>, KeyError> {
    bytes_from_hex(&device_key()?)
}

fn bytes_from_hex(hex: &str) -> Result<Vec<u8>, KeyError> {
    if hex.len() != 64 || !hex.is_char_boundary(64) {
        return Err(KeyError::Unreadable);
    }
    (0..64)
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| KeyError::Unreadable))
        .collect()
}

pub fn mint_server_overlay_key() -> String {
    mint_overlay_key()
}

/// A fresh 32-byte sync key as hex, minted by the first device in a sync
/// circle. Other devices receive it through the device link, not by minting.
pub fn mint_sync_key() -> String {
    mint()
}

/// The stored sync key as 32 bytes, or `None` when this device has not joined a
/// sync circle.
pub fn sync_key_bytes() -> Result<Option<Vec<u8>>, KeyError> {
    match sync_key()? {
        Some(hex) if !hex.is_empty() => bytes_from_hex(&hex).map(Some),
        _ => Ok(None),
    }
}

pub(crate) fn mint_overlay_key() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 32];
    let mut source = std::fs::File::open("/dev/urandom").expect("the kernel's random source");
    source
        .read_exact(&mut bytes)
        .expect("the kernel's random source");
    whelk_core::overlay_encode_key(bytes.to_vec()).expect("thirty-two bytes")
}

fn mint() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 32];
    let mut source = std::fs::File::open("/dev/urandom").expect("the kernel's random source");
    source
        .read_exact(&mut bytes)
        .expect("the kernel's random source");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minted_key_is_thirty_two_bytes_of_hex() {
        let key = mint();
        assert_eq!(key.len(), 64);
        assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn a_minted_device_key_reads_as_thirty_two_bytes() {
        let bytes = bytes_from_hex(&mint()).expect("a minted key is readable");
        assert_eq!(bytes.len(), 32, "ed25519 takes a thirty-two byte seed");
    }

    #[test]
    fn a_device_key_this_build_cannot_read_is_refused_rather_than_truncated() {
        for wrong in [
            "",
            "abc",
            &"zz".repeat(32),
            &"ab".repeat(31),
            &"ab".repeat(33),
        ] {
            assert!(
                bytes_from_hex(wrong).is_err(),
                "{wrong:?} must be refused rather than read as a key"
            );
        }
    }

    #[test]
    fn two_minted_keys_differ() {
        assert_ne!(mint(), mint());
    }
}

#[cfg(test)]
mod overlay_key_tests {
    #[test]
    fn a_minted_key_is_the_shape_the_server_accepts() {
        let key = super::mint_overlay_key();
        assert!(
            whelk_core::overlay_public_key_is_wellformed(key.clone()),
            "a key the enrollment route would refuse is not a key: {key}"
        );
    }

    #[test]
    fn a_minted_key_derives_a_public_key() {
        let private = super::mint_overlay_key();
        let public = whelk_core::overlay_public_key_for(private.clone())
            .expect("a minted key must derive one");
        assert_ne!(
            public, private,
            "the published half is not the private half"
        );
        assert!(whelk_core::overlay_public_key_is_wellformed(public));
    }

    #[test]
    fn two_devices_do_not_mint_the_same_key() {
        assert_ne!(super::mint_overlay_key(), super::mint_overlay_key());
    }
}
