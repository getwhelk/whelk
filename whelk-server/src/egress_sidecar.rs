use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use whelk_connectors::container::{
    self, ContainerRuntime, BUNDLED_SIDECAR_IMAGE, DEFAULT_SIDECAR_IMAGE,
};
use whelk_connectors::ConnectorError;

pub const BUNDLED_DIR: &str = "whelk-egress";
pub const BUNDLED_TAR: &str = "whelk-egress-proxy.tar";

pub fn bundled_tar(exe: Option<PathBuf>) -> Option<PathBuf> {
    let dir = exe.as_deref().and_then(Path::parent)?;
    let tar = dir.join(BUNDLED_DIR).join(BUNDLED_TAR);
    tar.is_file().then_some(tar)
}

#[derive(Debug, PartialEq, Eq)]
enum Resolution {
    Configured(String),
    Bundled(PathBuf),
    Default,
}

fn resolve(configured: Option<String>, bundled: Option<PathBuf>) -> Resolution {
    if let Some(image) = configured.filter(|value| !value.is_empty()) {
        return Resolution::Configured(image);
    }
    match bundled {
        Some(tar) => Resolution::Bundled(tar),
        None => Resolution::Default,
    }
}

pub async fn image(runtime: ContainerRuntime) -> Result<String, ConnectorError> {
    let configured = std::env::var("WHELK_EGRESS_SIDECAR_IMAGE").ok();
    match resolve(configured, bundled_tar(std::env::current_exe().ok())) {
        Resolution::Configured(image) => Ok(image),
        Resolution::Bundled(tar) => {
            load_once(runtime, &tar).await?;
            Ok(BUNDLED_SIDECAR_IMAGE.to_string())
        }
        Resolution::Default => Ok(DEFAULT_SIDECAR_IMAGE.to_string()),
    }
}

async fn load_once(runtime: ContainerRuntime, tar: &Path) -> Result<(), ConnectorError> {
    static LOADED: AtomicBool = AtomicBool::new(false);
    if LOADED.load(Ordering::Relaxed) {
        return Ok(());
    }
    container::load_image(runtime, tar).await?;
    LOADED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_tar_sits_beside_the_server_in_its_own_directory() {
        let root = std::env::temp_dir().join(format!("whelk-sidecar-{}", std::process::id()));
        let dir = root.join("bin");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("whelk-server");
        std::fs::write(&exe, b"x").unwrap();

        assert_eq!(
            bundled_tar(Some(exe.clone())),
            None,
            "absent until the tar ships"
        );

        let tar_dir = dir.join(BUNDLED_DIR);
        std::fs::create_dir_all(&tar_dir).unwrap();
        let tar = tar_dir.join(BUNDLED_TAR);
        std::fs::write(&tar, b"oci").unwrap();
        assert_eq!(bundled_tar(Some(exe)), Some(tar));

        assert_eq!(bundled_tar(None), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_configured_override_wins_then_the_bundled_tar_then_the_default() {
        let tar = PathBuf::from("/srv/whelk-egress/whelk-egress-proxy.tar");
        assert_eq!(
            resolve(Some("my/image:tag".to_string()), Some(tar.clone())),
            Resolution::Configured("my/image:tag".to_string()),
            "a non-empty override wins over the bundled tar"
        );
        assert_eq!(
            resolve(Some(String::new()), Some(tar.clone())),
            Resolution::Bundled(tar.clone()),
            "an empty override falls through to the bundled tar"
        );
        assert_eq!(resolve(None, Some(tar.clone())), Resolution::Bundled(tar));
        assert_eq!(resolve(None, None), Resolution::Default);
    }
}
