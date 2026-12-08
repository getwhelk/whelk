use super::{mint, KeyError};
use secret_service::blocking::SecretService;
use secret_service::EncryptionType;

const ATTRIBUTE_KEY: &str = "whelk";
const ATTRIBUTE_VALUE: &str = "event-log";
const SERVER_KEY_VALUE: &str = "server-key";
const ATTRIBUTE_SERVER: &str = "server";
const DEVICE_VALUE: &str = "device-key";
const OVERLAY_VALUE: &str = "overlay-key";
const OVERLAY_INVITE_VALUE: &str = "overlay-invite";
const SYNC_VALUE: &str = "sync-key";
const LEGACY_LICENSE_VALUE: &str = "license";

pub fn database_key() -> Result<String, KeyError> {
    let service = SecretService::connect(EncryptionType::Dh)
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    let collection = service
        .get_default_collection()
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    collection
        .unlock()
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;

    let attributes = std::collections::HashMap::from([(ATTRIBUTE_KEY, ATTRIBUTE_VALUE)]);
    let found = collection
        .search_items(attributes.clone())
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    if let Some(item) = found.first() {
        let secret = item
            .get_secret()
            .map_err(|e| KeyError::Unavailable(e.to_string()))?;
        return String::from_utf8(secret).map_err(|_| KeyError::Unreadable);
    }

    let minted = mint();
    collection
        .create_item(
            "Whelk event log",
            attributes,
            minted.as_bytes(),
            false,
            "text/plain",
        )
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    Ok(minted)
}

pub fn device_key() -> Result<String, KeyError> {
    let service = SecretService::connect(EncryptionType::Dh)
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    let collection = service
        .get_default_collection()
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    collection
        .unlock()
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;

    let attributes = std::collections::HashMap::from([(ATTRIBUTE_KEY, DEVICE_VALUE)]);
    let found = collection
        .search_items(attributes.clone())
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    if let Some(item) = found.first() {
        let secret = item
            .get_secret()
            .map_err(|e| KeyError::Unavailable(e.to_string()))?;
        return String::from_utf8(secret).map_err(|_| KeyError::Unreadable);
    }

    let minted = mint();
    collection
        .create_item(
            "Whelk device key",
            attributes,
            minted.as_bytes(),
            false,
            "text/plain",
        )
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    Ok(minted)
}

pub fn overlay_private_key() -> Result<String, KeyError> {
    let service = SecretService::connect(EncryptionType::Dh)
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    let collection = service
        .get_default_collection()
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    collection
        .unlock()
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;

    let attributes = std::collections::HashMap::from([(ATTRIBUTE_KEY, OVERLAY_VALUE)]);
    let found = collection
        .search_items(attributes.clone())
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    if let Some(item) = found.first() {
        let secret = item
            .get_secret()
            .map_err(|e| KeyError::Unavailable(e.to_string()))?;
        return String::from_utf8(secret).map_err(|_| KeyError::Unreadable);
    }

    let minted = super::mint_overlay_key();
    collection
        .create_item(
            "Whelk private network key",
            attributes,
            minted.as_bytes(),
            false,
            "text/plain",
        )
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    Ok(minted)
}

pub fn forget_overlay_private_key() -> Result<(), KeyError> {
    let service = SecretService::connect(EncryptionType::Dh)
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    let collection = service
        .get_default_collection()
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    let attributes = std::collections::HashMap::from([(ATTRIBUTE_KEY, OVERLAY_VALUE)]);
    for item in collection
        .search_items(attributes)
        .map_err(|e| KeyError::Unavailable(e.to_string()))?
    {
        item.delete()
            .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    }
    Ok(())
}

pub fn store_server_key(server_id: &str, secret: &str) -> Result<(), KeyError> {
    let collection = unlocked_collection()?;
    let attributes = std::collections::HashMap::from([
        (ATTRIBUTE_KEY, SERVER_KEY_VALUE),
        (ATTRIBUTE_SERVER, server_id),
    ]);
    collection
        .create_item(
            &format!("Whelk server key ({server_id})"),
            attributes,
            secret.as_bytes(),
            true,
            "text/plain",
        )
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    Ok(())
}

pub fn forget_server_key(server_id: &str) -> Result<(), KeyError> {
    let collection = unlocked_collection()?;
    let attributes = std::collections::HashMap::from([
        (ATTRIBUTE_KEY, SERVER_KEY_VALUE),
        (ATTRIBUTE_SERVER, server_id),
    ]);
    for item in collection
        .search_items(attributes)
        .map_err(|error| KeyError::Unavailable(error.to_string()))?
    {
        item.delete()
            .map_err(|error| KeyError::Unavailable(error.to_string()))?;
    }
    Ok(())
}

pub fn server_key(server_id: &str) -> Result<Option<String>, KeyError> {
    let collection = unlocked_collection()?;
    let attributes = std::collections::HashMap::from([
        (ATTRIBUTE_KEY, SERVER_KEY_VALUE),
        (ATTRIBUTE_SERVER, server_id),
    ]);
    let found = collection
        .search_items(attributes)
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    let Some(item) = found.first() else {
        return Ok(None);
    };
    let secret = item
        .get_secret()
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    String::from_utf8(secret)
        .map(Some)
        .map_err(|_| KeyError::Unreadable)
}

pub fn overlay_invite() -> Result<Option<String>, KeyError> {
    let collection = unlocked_collection()?;
    let attributes = std::collections::HashMap::from([(ATTRIBUTE_KEY, OVERLAY_INVITE_VALUE)]);
    let found = collection
        .search_items(attributes)
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    let Some(item) = found.first() else {
        return Ok(None);
    };
    let secret = item
        .get_secret()
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    String::from_utf8(secret)
        .map(Some)
        .map_err(|_| KeyError::Unreadable)
}

pub fn store_overlay_invite(raw: &str) -> Result<(), KeyError> {
    let collection = unlocked_collection()?;
    let attributes = std::collections::HashMap::from([(ATTRIBUTE_KEY, OVERLAY_INVITE_VALUE)]);
    collection
        .create_item(
            "Whelk private network invite",
            attributes,
            raw.as_bytes(),
            true,
            "text/plain",
        )
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    Ok(())
}

pub fn forget_overlay_invite() -> Result<(), KeyError> {
    let collection = unlocked_collection()?;
    let attributes = std::collections::HashMap::from([(ATTRIBUTE_KEY, OVERLAY_INVITE_VALUE)]);
    for item in collection
        .search_items(attributes)
        .map_err(|e| KeyError::Unavailable(e.to_string()))?
    {
        item.delete()
            .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    }
    Ok(())
}

pub fn sync_key() -> Result<Option<String>, KeyError> {
    let collection = unlocked_collection()?;
    let attributes = std::collections::HashMap::from([(ATTRIBUTE_KEY, SYNC_VALUE)]);
    let found = collection
        .search_items(attributes)
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    let Some(item) = found.first() else {
        return Ok(None);
    };
    let secret = item
        .get_secret()
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    String::from_utf8(secret)
        .map(Some)
        .map_err(|_| KeyError::Unreadable)
}

pub fn store_sync_key(raw: &str) -> Result<(), KeyError> {
    let collection = unlocked_collection()?;
    let attributes = std::collections::HashMap::from([(ATTRIBUTE_KEY, SYNC_VALUE)]);
    collection
        .create_item(
            "Whelk sync key",
            attributes,
            raw.as_bytes(),
            true,
            "text/plain",
        )
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    Ok(())
}

pub fn forget_sync_key() -> Result<(), KeyError> {
    let collection = unlocked_collection()?;
    let attributes = std::collections::HashMap::from([(ATTRIBUTE_KEY, SYNC_VALUE)]);
    for item in collection
        .search_items(attributes)
        .map_err(|e| KeyError::Unavailable(e.to_string()))?
    {
        item.delete()
            .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    }
    Ok(())
}

pub fn forget_legacy_license() -> Result<(), KeyError> {
    let collection = unlocked_collection()?;
    let attributes = std::collections::HashMap::from([(ATTRIBUTE_KEY, LEGACY_LICENSE_VALUE)]);
    for item in collection
        .search_items(attributes)
        .map_err(|e| KeyError::Unavailable(e.to_string()))?
    {
        item.delete()
            .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    }
    Ok(())
}

fn unlocked_collection() -> Result<secret_service::blocking::Collection<'static>, KeyError> {
    let service = Box::leak(Box::new(
        SecretService::connect(EncryptionType::Dh)
            .map_err(|e| KeyError::Unavailable(e.to_string()))?,
    ));
    let collection = service
        .get_default_collection()
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    collection
        .unlock()
        .map_err(|e| KeyError::Unavailable(e.to_string()))?;
    Ok(collection)
}
