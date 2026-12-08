use whelk_core::overlay::{
    overlay_default_listen_port, overlay_public_key_for, overlay_server_address,
    overlay_server_config,
};

const PRIVATE: &str = "yAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=";

#[test]
fn the_server_holds_the_first_address_its_clients_are_told_about() {
    let config = overlay_server_config(PRIVATE.to_string(), 51820);
    assert!(
        config.contains(&format!("Address = {}/10", overlay_server_address())),
        "{config}"
    );
}

#[test]
fn the_server_listens_where_its_endpoint_says() {
    let config = overlay_server_config(PRIVATE.to_string(), 51820);
    assert!(config.contains("ListenPort = 51820"), "{config}");
    assert_eq!(overlay_default_listen_port(), 51820);
}

#[test]
fn a_named_port_is_the_one_written() {
    assert!(overlay_server_config(PRIVATE.to_string(), 61820).contains("ListenPort = 61820"));
}

#[test]
fn the_server_forwards_between_peers_so_the_reach_templates_are_true() {
    let config = overlay_server_config(PRIVATE.to_string(), 51820);
    assert!(
        config.contains("PostUp ="),
        "solo and team both say devices reach each other through the server, and a kernel that \
         does not forward makes both sentences false out of the box: {config}"
    );
    assert!(
        config.contains("ip_forward=1") || config.contains("ip.forwarding=1"),
        "{config}"
    );
}

#[test]
fn the_config_carries_the_private_key_and_no_peer() {
    let config = overlay_server_config(PRIVATE.to_string(), 51820);
    assert!(
        config.contains(&format!("PrivateKey = {PRIVATE}")),
        "{config}"
    );
    assert!(
        !config.contains("[Peer]"),
        "the roster adds every peer with `wg set`, so the file names none: {config}"
    );
}

#[test]
fn the_key_written_derives_the_public_half_a_client_is_given() {
    assert!(
        overlay_public_key_for(PRIVATE.to_string()).is_ok(),
        "an operator pastes the derived half into WHELK_OVERLAY_PUBLIC_KEY"
    );
}
