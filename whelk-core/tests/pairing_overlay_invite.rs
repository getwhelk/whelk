use whelk_core::pairing::{
    decode_pairing_code, encode_pairing_code, overlay_invite_decode, overlay_invite_encode,
    overlay_invite_storage_key, OverlayInvite, PairingDecode, RosterEntry,
};

fn invite() -> OverlayInvite {
    OverlayInvite {
        endpoint: "mac-studio.local:51820".to_string(),
        public_key: "xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=".to_string(),
        reach: "lan".to_string(),
    }
}

#[test]
fn an_invite_survives_the_store_it_is_kept_in() {
    let kept = overlay_invite_encode(invite());
    assert_eq!(overlay_invite_decode(kept), Some(invite()));
}

#[test]
fn every_client_keeps_the_invite_under_one_name() {
    assert_eq!(overlay_invite_storage_key(), "whelk.overlay.invite");
}

#[test]
fn nothing_kept_is_no_invite_rather_than_an_empty_one() {
    assert_eq!(overlay_invite_decode(String::new()), None);
    assert_eq!(overlay_invite_decode("   ".to_string()), None);
    assert_eq!(overlay_invite_decode("not json".to_string()), None);
    assert_eq!(
        overlay_invite_decode(r#"{"endpoint":"","public_key":"k","reach":"lan"}"#.to_string()),
        None,
        "an invite with no endpoint cannot be joined, so it is not one"
    );
}

#[test]
fn a_code_made_with_an_invite_carries_it_to_the_other_device() {
    let made = encode_pairing_code(
        vec![RosterEntry {
            name: Some("studio".to_string()),
            urls: vec!["http://mac-studio.local:8787".to_string()],
            token: None,
            kind: Some("whelk_daemon".to_string()),
            workspace: None,
            device_key: None,
        }],
        None,
        None,
        Vec::new(),
        Some(invite()),
    );
    let url = made.url.expect("a code");
    match decode_pairing_code(url) {
        PairingDecode {
            code: Some(code), ..
        } => assert_eq!(
            code.overlay,
            Some(invite()),
            "the device that runs the server is the one that hands the network out"
        ),
        other => panic!("{other:?}"),
    }
}
