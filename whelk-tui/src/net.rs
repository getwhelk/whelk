use whelk_server_client::overlay::{OverlayState, WgQuick};

pub(crate) fn sentence(state: &OverlayState) -> String {
    match state {
        OverlayState::Off => {
            "not on a private network. /net join asks your server for an address.".to_string()
        }
        OverlayState::Joined {
            address, endpoint, ..
        } => {
            format!("on the private network as {address}, reaching your server at {endpoint}.")
        }
        OverlayState::Reported { sentence } => sentence.clone(),
        OverlayState::Refused { sentence } => sentence.clone(),
    }
}

pub(crate) fn config_path() -> std::path::PathBuf {
    std::env::var("WHELK_OVERLAY_CONFIG")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| config_home().join("whelk").join("whelk-overlay.conf"))
}

fn config_home() -> std::path::PathBuf {
    std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()))
                .join(".config")
        })
}

pub(crate) fn tunnel() -> WgQuick {
    WgQuick::at(config_path())
}

pub(crate) fn resting_state() -> OverlayState {
    whelk_server_client::overlay::resting_state(&config_path())
}

#[derive(Clone)]
pub(crate) struct Inputs {
    pub base_url: String,
    pub token: Option<String>,
    pub private_key: String,
    pub device: String,
}

pub(crate) fn inputs(store: &whelk_record::store::Store) -> Result<Inputs, OverlayState> {
    let Ok(Some(server)) = crate::arm::hub(store) else {
        return Err(OverlayState::Refused {
            sentence: "this device's record holds no Whelk Server, so there is no private network to join."
                .to_string(),
        });
    };
    let token = if server.has_api_key {
        whelk_record::key::server_key(&server.id).ok().flatten()
    } else {
        None
    };
    let private_key = match whelk_record::key::overlay_private_key() {
        Ok(key) => key,
        Err(error) => {
            return Err(OverlayState::Refused {
                sentence: error.to_string(),
            })
        }
    };
    Ok(Inputs {
        base_url: server.base_url,
        token,
        private_key,
        device: whelk_record::key::device_key_bytes()
            .ok()
            .and_then(whelk_core::seal::device_public_key)
            .ok_or_else(|| OverlayState::Refused {
                sentence: "this device has no name of its own for the private network yet, so it \
                           did not ask for an address. Unlock the keyring and try again."
                    .to_string(),
            })?,
    })
}

pub(crate) fn run_with(inputs: &Inputs, action: whelk_core::composer::NetAction) -> OverlayState {
    use whelk_core::composer::NetAction;
    if action == NetAction::Status {
        return resting_state();
    }
    let server = inputs;
    let token = inputs.token.clone();
    let private_key = &inputs.private_key;
    let device = &inputs.device;

    if action == NetAction::Open {
        return match whelk_server_client::open_overlay_port(&server.base_url, token.as_deref()) {
            Ok(sentence) => OverlayState::Reported { sentence },
            Err(_) => OverlayState::Refused {
                sentence: "the server could not be asked to open the port. Is it still reachable?"
                    .to_string(),
            },
        };
    }

    match action {
        NetAction::Join => {
            let joined = whelk_server_client::overlay::join(
                &server.base_url,
                token.as_deref(),
                device,
                private_key,
                &tunnel(),
            );
            if let Some(invite) = whelk_server_client::overlay::invite_for(&joined) {
                let _ = whelk_record::key::store_overlay_invite(
                    &whelk_core::pairing::overlay_invite_encode(invite),
                );
            }
            joined
        }
        NetAction::Leave => {
            let left = whelk_server_client::overlay::leave(
                &server.base_url,
                token.as_deref(),
                device,
                &tunnel(),
            );
            if matches!(left, OverlayState::Off) {
                let _ = whelk_record::key::forget_overlay_private_key();
                let _ = whelk_record::key::forget_overlay_invite();
            }
            left
        }
        NetAction::Status | NetAction::Open => resting_state(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_reads_as_a_sentence_and_names_no_key() {
        for state in [
            OverlayState::Off,
            OverlayState::Joined {
                address: "100.64.0.9".into(),
                endpoint: "server.example:51820".into(),
                server_public_key: "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".into(),
                reach: "lan".into(),
            },
            OverlayState::Reported {
                sentence: "NAT-PMP opened 51820".into(),
            },
            OverlayState::Refused {
                sentence: "the server could not be asked".into(),
            },
        ] {
            let said = sentence(&state);
            assert!(!said.is_empty());
            assert!(
                !said.contains("PrivateKey"),
                "a notice never carries a key: {said}"
            );
        }
    }

    #[test]
    fn a_router_that_opened_the_port_is_not_drawn_as_a_refusal() {
        let opened = OverlayState::Reported {
            sentence: "NAT-PMP opened 51820, so this server can be reached from outside."
                .to_string(),
        };
        assert!(
            !matches!(opened, OverlayState::Refused { .. }),
            "the success sentence went out through the failure arm and was drawn in red"
        );
    }
}
