#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum SessionMode {
    Chat,
    Work,
}

pub const MODE_CHAT: &str = "chat";
pub const MODE_WORK: &str = "work";

impl SessionMode {
    pub fn of(armed: bool) -> Self {
        if armed {
            SessionMode::Work
        } else {
            SessionMode::Chat
        }
    }

    pub fn is_work(self) -> bool {
        matches!(self, SessionMode::Work)
    }

    pub fn wire(self) -> &'static str {
        match self {
            SessionMode::Chat => MODE_CHAT,
            SessionMode::Work => MODE_WORK,
        }
    }

    pub fn from_wire(wire: &str) -> Option<Self> {
        match wire.trim() {
            MODE_CHAT => Some(SessionMode::Chat),
            MODE_WORK => Some(SessionMode::Work),
            _ => None,
        }
    }
}

#[uniffi::export]
pub fn session_mode_of(armed: bool) -> SessionMode {
    SessionMode::of(armed)
}

#[uniffi::export]
pub fn session_mode_wire(mode: SessionMode) -> String {
    mode.wire().to_string()
}

#[uniffi::export]
pub fn session_mode_from_wire(wire: String) -> Option<SessionMode> {
    SessionMode::from_wire(&wire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_armed_session_is_work_and_a_bare_one_is_chat() {
        assert_eq!(SessionMode::of(true), SessionMode::Work);
        assert_eq!(SessionMode::of(false), SessionMode::Chat);
        assert!(SessionMode::of(true).is_work());
        assert!(!SessionMode::of(false).is_work());
    }

    #[test]
    fn a_mode_round_trips_through_its_wire() {
        for mode in [SessionMode::Chat, SessionMode::Work] {
            assert_eq!(SessionMode::from_wire(mode.wire()), Some(mode));
        }
        assert_eq!(SessionMode::from_wire("armed"), None);
    }
}
