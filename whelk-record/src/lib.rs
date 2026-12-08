mod adopt;
pub mod archive;
pub mod attachment;
pub mod ffi;
pub mod follow_up;
#[cfg(any(
    target_os = "macos",
    all(unix, not(any(target_os = "ios", target_os = "android")))
))]
pub mod key;
pub mod seal;
pub mod search;
pub mod store;

uniffi::setup_scaffolding!();

#[cfg(target_os = "macos")]
pub fn data_directory() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()))
        .join("Library/Application Support/Whelk")
}

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
pub fn data_directory() -> std::path::PathBuf {
    let base = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()))
                .join(".local/share")
        });
    base.join("whelk")
}

pub fn mint_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as i64)
        .unwrap_or_default();
    format!("{prefix}-{millis}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

pub fn mint_server_id() -> String {
    mint_id("srv")
}

#[cfg(any(
    target_os = "macos",
    all(unix, not(any(target_os = "ios", target_os = "android")))
))]
pub fn record_path() -> std::path::PathBuf {
    data_directory().join("whelk.sqlite")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_minted_server_id_is_prefixed_and_unique() {
        let first = super::mint_server_id();
        let second = super::mint_server_id();
        assert!(first.starts_with("srv-"), "got {first}");
        assert_ne!(first, second);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_path_follows_the_mac_app() {
        unsafe { std::env::set_var("HOME", "/tmp/home") };
        assert_eq!(
            super::record_path(),
            std::path::PathBuf::from("/tmp/home/Library/Application Support/Whelk/whelk.sqlite")
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_path_follows_the_desktop() {
        unsafe {
            std::env::set_var("XDG_DATA_HOME", "/tmp/data-home");
            std::env::set_var("HOME", "/tmp/home");
        }
        assert_eq!(
            super::record_path(),
            std::path::PathBuf::from("/tmp/data-home/whelk/whelk.sqlite")
        );

        unsafe { std::env::set_var("XDG_DATA_HOME", "  ") };
        assert_eq!(
            super::record_path(),
            std::path::PathBuf::from("/tmp/home/.local/share/whelk/whelk.sqlite")
        );

        unsafe { std::env::remove_var("XDG_DATA_HOME") };
        assert_eq!(
            super::record_path(),
            std::path::PathBuf::from("/tmp/home/.local/share/whelk/whelk.sqlite")
        );
    }
}
