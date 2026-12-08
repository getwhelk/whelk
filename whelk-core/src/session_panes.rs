#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SessionPanes {
    pub primary: Option<String>,
    pub beside: Option<String>,
    pub previous: Option<String>,
    pub split: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PaneSide {
    Primary,
    Beside,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct PaneFold {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

pub const EVEN_SPLIT: f64 = 0.5;

impl Default for SessionPanes {
    fn default() -> Self {
        SessionPanes {
            primary: None,
            beside: None,
            previous: None,
            split: EVEN_SPLIT,
        }
    }
}

#[uniffi::export]
pub fn session_panes_new() -> SessionPanes {
    SessionPanes::default()
}

#[uniffi::export]
pub fn session_panes_select(panes: SessionPanes, id: Option<String>) -> SessionPanes {
    if panes.primary == id {
        return panes;
    }
    let beside = if panes.beside == id {
        panes.primary.clone()
    } else {
        panes.beside
    };
    SessionPanes {
        previous: panes.primary.or(panes.previous),
        primary: id,
        beside,
        split: panes.split,
    }
}

#[uniffi::export]
pub fn session_panes_open_beside(
    panes: SessionPanes,
    id: String,
    fold_split: Option<f64>,
) -> SessionPanes {
    if panes.primary.is_none() {
        return SessionPanes {
            primary: Some(id),
            ..panes
        };
    }
    if panes.primary.as_deref() == Some(id.as_str()) {
        return panes;
    }
    let split = match (panes.beside.is_some(), fold_split) {
        (false, Some(fold)) => fold,
        (false, None) => EVEN_SPLIT,
        (true, _) => panes.split,
    };
    SessionPanes {
        beside: Some(id),
        split,
        ..panes
    }
}

#[uniffi::export]
pub fn session_panes_open_previous_beside(
    panes: SessionPanes,
    fold_split: Option<f64>,
) -> SessionPanes {
    match panes.previous.clone() {
        Some(previous) => session_panes_open_beside(panes, previous, fold_split),
        None => panes,
    }
}

#[uniffi::export]
pub fn session_panes_close(panes: SessionPanes, side: PaneSide) -> SessionPanes {
    match side {
        PaneSide::Beside => SessionPanes {
            previous: panes.beside.or(panes.previous),
            beside: None,
            ..panes
        },
        PaneSide::Primary => SessionPanes {
            previous: panes.primary.or(panes.previous),
            primary: panes.beside,
            beside: None,
            split: panes.split,
        },
    }
}

#[uniffi::export]
pub fn session_panes_forget(panes: SessionPanes, id: String) -> SessionPanes {
    let closed = if panes.primary.as_deref() == Some(id.as_str()) {
        session_panes_close(panes, PaneSide::Primary)
    } else if panes.beside.as_deref() == Some(id.as_str()) {
        session_panes_close(panes, PaneSide::Beside)
    } else {
        panes
    };
    SessionPanes {
        previous: closed.previous.clone().filter(|kept| *kept != id),
        ..closed
    }
}

#[uniffi::export]
pub fn session_panes_resize(
    panes: SessionPanes,
    split: f64,
    width: f64,
    minimum: f64,
) -> SessionPanes {
    SessionPanes {
        split: clamped_split(split, width, minimum),
        ..panes
    }
}

#[uniffi::export]
pub fn session_panes_shown(panes: SessionPanes, room_for_two: bool) -> Vec<String> {
    let beside = panes.beside.filter(|_| room_for_two);
    panes.primary.into_iter().chain(beside).collect()
}

#[uniffi::export]
pub fn pane_split_at_fold(width: f64, height: f64, fold: PaneFold, minimum: f64) -> Option<f64> {
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let tall = fold.bottom - fold.top >= height * 0.8;
    let narrow = fold.right - fold.left < width / 4.0;
    let roomy = fold.left >= minimum && width - fold.right >= minimum;
    (tall && narrow && roomy).then(|| (fold.left + fold.right) / 2.0 / width)
}

#[uniffi::export]
pub fn session_panes_accent_owner(
    panes: SessionPanes,
    focused: Option<PaneSide>,
    room_for_two: bool,
) -> PaneSide {
    let two = room_for_two && panes.primary.is_some() && panes.beside.is_some();
    match focused {
        Some(PaneSide::Beside) if two => PaneSide::Beside,
        _ => PaneSide::Primary,
    }
}

fn clamped_split(split: f64, width: f64, minimum: f64) -> f64 {
    if !split.is_finite() || width <= 0.0 || width < minimum * 2.0 {
        return EVEN_SPLIT;
    }
    let least = minimum / width;
    split.clamp(least, 1.0 - least)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two(primary: &str, beside: &str) -> SessionPanes {
        SessionPanes {
            primary: Some(primary.into()),
            beside: Some(beside.into()),
            previous: None,
            split: EVEN_SPLIT,
        }
    }

    fn one(primary: &str) -> SessionPanes {
        SessionPanes {
            primary: Some(primary.into()),
            ..SessionPanes::default()
        }
    }

    #[test]
    fn a_new_layout_holds_nothing_at_an_even_split() {
        let panes = session_panes_new();
        assert_eq!(panes.primary, None);
        assert_eq!(panes.beside, None);
        assert_eq!(panes.split, EVEN_SPLIT);
    }

    #[test]
    fn open_beside_puts_the_session_next_to_the_primary() {
        let panes = session_panes_open_beside(one("plan"), "build".into(), None);
        assert_eq!(panes, two("plan", "build"));
    }

    #[test]
    fn open_beside_with_nothing_open_fills_the_primary() {
        let panes = session_panes_open_beside(session_panes_new(), "build".into(), None);
        assert_eq!(panes, one("build"));
    }

    #[test]
    fn open_beside_on_the_primary_changes_nothing() {
        assert_eq!(
            session_panes_open_beside(one("plan"), "plan".into(), None),
            one("plan")
        );
    }

    #[test]
    fn open_beside_replaces_the_second_session_and_keeps_its_width() {
        let mut panes = two("plan", "build");
        panes.split = 0.3;
        let opened = session_panes_open_beside(panes, "notes".into(), Some(0.5));
        assert_eq!(opened.beside.as_deref(), Some("notes"));
        assert_eq!(opened.split, 0.3);
    }

    #[test]
    fn the_first_open_beside_starts_at_the_fold() {
        let mut panes = one("plan");
        panes.split = 0.3;
        let opened = session_panes_open_beside(panes, "build".into(), Some(0.52));
        assert_eq!(opened.split, 0.52);
        let opened = session_panes_open_beside(one("plan"), "build".into(), None);
        assert_eq!(opened.split, EVEN_SPLIT);
    }

    #[test]
    fn selecting_the_second_session_swaps_the_two() {
        let panes = session_panes_select(two("plan", "build"), Some("build".into()));
        assert_eq!(panes.primary.as_deref(), Some("build"));
        assert_eq!(panes.beside.as_deref(), Some("plan"));
        assert_eq!(panes.previous.as_deref(), Some("plan"));
    }

    #[test]
    fn selecting_another_session_keeps_the_second_and_remembers_the_first() {
        let panes = session_panes_select(two("plan", "build"), Some("notes".into()));
        assert_eq!(panes.primary.as_deref(), Some("notes"));
        assert_eq!(panes.beside.as_deref(), Some("build"));
        assert_eq!(panes.previous.as_deref(), Some("plan"));
    }

    #[test]
    fn the_shortcut_opens_the_session_shown_before() {
        let panes = session_panes_select(one("plan"), Some("build".into()));
        let panes = session_panes_open_previous_beside(panes, None);
        assert_eq!(panes.primary.as_deref(), Some("build"));
        assert_eq!(panes.beside.as_deref(), Some("plan"));
        assert_eq!(
            session_panes_open_previous_beside(one("plan"), None),
            one("plan")
        );
    }

    #[test]
    fn closing_the_second_session_leaves_the_first() {
        let panes = session_panes_close(two("plan", "build"), PaneSide::Beside);
        assert_eq!(panes.primary.as_deref(), Some("plan"));
        assert_eq!(panes.beside, None);
        assert_eq!(panes.previous.as_deref(), Some("build"));
    }

    #[test]
    fn closing_the_first_session_moves_the_second_into_its_place() {
        let panes = session_panes_close(two("plan", "build"), PaneSide::Primary);
        assert_eq!(panes.primary.as_deref(), Some("build"));
        assert_eq!(panes.beside, None);
        assert_eq!(panes.previous.as_deref(), Some("plan"));
    }

    #[test]
    fn forgetting_a_deleted_session_closes_its_pane_and_its_memory() {
        let panes = session_panes_forget(two("plan", "build"), "build".into());
        assert_eq!(panes.primary.as_deref(), Some("plan"));
        assert_eq!(panes.beside, None);
        assert_eq!(panes.previous, None);

        let panes = session_panes_forget(two("plan", "build"), "plan".into());
        assert_eq!(panes.primary.as_deref(), Some("build"));
        assert_eq!(panes.previous, None);

        let mut remembered = one("plan");
        remembered.previous = Some("old".into());
        let panes = session_panes_forget(remembered, "old".into());
        assert_eq!(panes, one("plan"));
    }

    #[test]
    fn a_resize_keeps_each_pane_at_its_minimum() {
        let panes = two("plan", "build");
        assert_eq!(
            session_panes_resize(panes.clone(), 0.7, 1000.0, 300.0).split,
            0.7
        );
        assert_eq!(
            session_panes_resize(panes.clone(), 0.05, 1000.0, 300.0).split,
            0.3
        );
        assert_eq!(
            session_panes_resize(panes.clone(), 0.95, 1000.0, 300.0).split,
            0.7
        );
        assert_eq!(
            session_panes_resize(panes.clone(), 0.9, 500.0, 300.0).split,
            EVEN_SPLIT
        );
        assert_eq!(
            session_panes_resize(panes, f64::NAN, 1000.0, 300.0).split,
            EVEN_SPLIT
        );
    }

    #[test]
    fn a_phone_shows_only_the_primary() {
        assert_eq!(
            session_panes_shown(two("plan", "build"), false),
            vec!["plan".to_string()]
        );
        assert_eq!(
            session_panes_shown(two("plan", "build"), true),
            vec!["plan".to_string(), "build".to_string()]
        );
        assert!(session_panes_shown(session_panes_new(), true).is_empty());
    }

    #[test]
    fn a_book_fold_splits_the_display_at_the_hinge() {
        let fold = PaneFold {
            left: 990.0,
            top: 0.0,
            right: 1010.0,
            bottom: 1400.0,
        };
        assert_eq!(pane_split_at_fold(2000.0, 1400.0, fold, 300.0), Some(0.5));
    }

    #[test]
    fn a_tabletop_fold_or_an_edge_fold_is_not_a_split() {
        let tabletop = PaneFold {
            left: 0.0,
            top: 690.0,
            right: 2000.0,
            bottom: 710.0,
        };
        assert_eq!(pane_split_at_fold(2000.0, 1400.0, tabletop, 300.0), None);
        let edge = PaneFold {
            left: 100.0,
            top: 0.0,
            right: 120.0,
            bottom: 1400.0,
        };
        assert_eq!(pane_split_at_fold(2000.0, 1400.0, edge, 300.0), None);
        assert_eq!(pane_split_at_fold(0.0, 1400.0, edge, 300.0), None);
    }

    #[test]
    fn one_screen_fills_one_send_button() {
        let panes = two("plan", "build");
        assert_eq!(
            session_panes_accent_owner(panes.clone(), None, true),
            PaneSide::Primary
        );
        assert_eq!(
            session_panes_accent_owner(panes.clone(), Some(PaneSide::Beside), true),
            PaneSide::Beside
        );
        assert_eq!(
            session_panes_accent_owner(panes.clone(), Some(PaneSide::Primary), true),
            PaneSide::Primary
        );
        assert_eq!(
            session_panes_accent_owner(panes, Some(PaneSide::Beside), false),
            PaneSide::Primary
        );
        assert_eq!(
            session_panes_accent_owner(one("plan"), Some(PaneSide::Beside), true),
            PaneSide::Primary
        );
    }
}
