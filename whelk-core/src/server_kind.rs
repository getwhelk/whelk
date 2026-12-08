pub const KIND_WHELK_HUB: &str = "whelk_daemon";
pub const KIND_OPENAI_COMPAT: &str = "openai_compat";
pub const KIND_ANTHROPIC: &str = "anthropic";
pub const KIND_ON_DEVICE: &str = "on_device";
pub const KIND_OPENCODE: &str = "opencode";
pub const KIND_PI: &str = "pi";
pub const KIND_ACP_DSH: &str = "acp_dsh";

pub fn is_chat_backend(kind: &str) -> bool {
    matches!(
        kind,
        KIND_OPENAI_COMPAT | KIND_ANTHROPIC | KIND_ON_DEVICE | KIND_WHELK_HUB
    )
}

#[uniffi::export]
pub fn server_kind_is_chat_backend(kind: String) -> bool {
    is_chat_backend(&kind)
}

pub fn session_path(kind: &str) -> &'static str {
    match kind {
        KIND_ACP_DSH => "session/dsh",
        _ => "session",
    }
}

#[uniffi::export]
pub fn server_kinds() -> Vec<String> {
    [
        KIND_OPENAI_COMPAT,
        KIND_ANTHROPIC,
        KIND_ON_DEVICE,
        KIND_OPENCODE,
        KIND_WHELK_HUB,
        KIND_PI,
        KIND_ACP_DSH,
    ]
    .map(str::to_string)
    .to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chat_backends_are_the_allow_list_and_nothing_else() {
        for kind in [
            KIND_OPENAI_COMPAT,
            KIND_ANTHROPIC,
            KIND_ON_DEVICE,
            KIND_WHELK_HUB,
        ] {
            assert!(is_chat_backend(kind), "{kind} is a chat backend");
        }
        for kind in [KIND_OPENCODE, KIND_PI, KIND_ACP_DSH, "unknown"] {
            assert!(!is_chat_backend(kind), "{kind} is not a chat backend");
        }
    }

    #[test]
    fn the_vocabulary_is_the_seven_kinds() {
        assert_eq!(
            server_kinds(),
            vec![
                KIND_OPENAI_COMPAT,
                KIND_ANTHROPIC,
                KIND_ON_DEVICE,
                KIND_OPENCODE,
                KIND_WHELK_HUB,
                KIND_PI,
                KIND_ACP_DSH,
            ]
        );
    }

    #[test]
    fn the_dsh_harness_is_its_own_per_harness_kind() {
        assert_eq!(KIND_ACP_DSH, "acp_dsh");
        assert!(server_kinds().iter().any(|k| k == KIND_ACP_DSH));
        assert!(!is_chat_backend(KIND_ACP_DSH));
    }

    #[test]
    fn the_dsh_harness_mints_on_its_own_session_route() {
        assert_eq!(session_path(KIND_ACP_DSH), "session/dsh");
    }

    #[test]
    fn every_other_kind_mints_on_the_ordinary_session_route() {
        for kind in [
            KIND_OPENAI_COMPAT,
            KIND_ANTHROPIC,
            KIND_ON_DEVICE,
            KIND_OPENCODE,
            KIND_WHELK_HUB,
            KIND_PI,
            "unknown",
        ] {
            assert_eq!(
                session_path(kind),
                "session",
                "{kind} mints an ordinary session"
            );
        }
    }
}
