use crate::window::App;
use std::rc::Rc;
use whelk_server_client::overlay::{OverlayState, WgQuick};

pub(crate) fn state() -> OverlayState {
    whelk_server_client::overlay::resting_state(&config_path())
}

#[derive(Clone)]
pub(crate) struct Inputs {
    pub base_url: String,
    pub token: Option<String>,
}

pub(crate) fn inputs(app: &Rc<App>) -> Option<Inputs> {
    let row = app
        .store
        .borrow()
        .servers()
        .ok()?
        .into_iter()
        .find(|server| server.kind == crate::setup::KIND_WHELK_HUB)?;
    let token = match row.has_api_key {
        true => crate::key::server_key(&row.id).ok().flatten(),
        false => None,
    };
    Some(Inputs {
        base_url: row.base_url,
        token,
    })
}

pub(crate) fn join_with(inputs: &Inputs) -> OverlayState {
    let private_key = match whelk_record::key::overlay_private_key() {
        Ok(key) => key,
        Err(error) => {
            return OverlayState::Refused {
                sentence: error.to_string(),
            }
        }
    };
    let Some(device) = device_id() else {
        return no_identity();
    };
    let joined = whelk_server_client::overlay::join(
        &inputs.base_url,
        inputs.token.as_deref(),
        &device,
        &private_key,
        &WgQuick::at(config_path()),
    );
    keep_invite(&joined);
    joined
}

fn keep_invite(state: &OverlayState) {
    if let Some(invite) = whelk_server_client::overlay::invite_for(state) {
        let _ = whelk_record::key::store_overlay_invite(
            &whelk_core::pairing::overlay_invite_encode(invite),
        );
    }
}

pub(crate) fn leave_with(inputs: &Inputs) -> OverlayState {
    let Some(device) = device_id() else {
        return no_identity();
    };
    let left = whelk_server_client::overlay::leave(
        &inputs.base_url,
        inputs.token.as_deref(),
        &device,
        &WgQuick::at(config_path()),
    );
    if matches!(left, OverlayState::Off) {
        let _ = whelk_record::key::forget_overlay_private_key();
        let _ = whelk_record::key::forget_overlay_invite();
    }
    left
}

pub(crate) fn open_port_with(inputs: &Inputs) -> String {
    match whelk_server_client::open_overlay_port(&inputs.base_url, inputs.token.as_deref()) {
        Ok(sentence) => sentence,
        Err(_) => {
            "The server could not be asked to open the port. Is it still reachable?".to_string()
        }
    }
}

fn no_identity() -> OverlayState {
    OverlayState::Refused {
        sentence: "this device has no name of its own for the private network yet, so it did not \
                   ask for an address. Unlock the keyring and try again."
            .to_string(),
    }
}

fn device_id() -> Option<String> {
    whelk_record::key::device_key_bytes()
        .ok()
        .and_then(whelk_core::seal::device_public_key)
}

pub(crate) fn config_path() -> std::path::PathBuf {
    std::env::var("WHELK_OVERLAY_CONFIG")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| dirs_config().join("whelk").join("whelk-overlay.conf"))
}

fn dirs_config() -> std::path::PathBuf {
    std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()))
                .join(".config")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_config_file_is_named_for_whelk_rather_than_the_interface_default() {
        let path = config_path();
        assert!(
            path.ends_with("whelk-overlay.conf"),
            "the file names the tunnel it configures: {path:?}"
        );
    }
}
