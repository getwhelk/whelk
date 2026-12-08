#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DiffPalette {
    Default,
    Colorblind,
    HighContrast,
}

pub const DIFF_PALETTE_KEY: &str = "diffPalette";

pub const ALL_DIFF_PALETTES: [DiffPalette; 3] = [
    DiffPalette::Default,
    DiffPalette::Colorblind,
    DiffPalette::HighContrast,
];

#[uniffi::export]
pub fn diff_palette_wire(palette: DiffPalette) -> String {
    match palette {
        DiffPalette::Default => "default",
        DiffPalette::Colorblind => "colorblind",
        DiffPalette::HighContrast => "high_contrast",
    }
    .to_string()
}

#[uniffi::export]
pub fn diff_palette_from_wire(stored: Option<String>) -> DiffPalette {
    match stored.as_deref().map(str::trim) {
        Some("colorblind") => DiffPalette::Colorblind,
        Some("high_contrast") => DiffPalette::HighContrast,
        _ => DiffPalette::Default,
    }
}

pub fn diff_palette_label(palette: DiffPalette) -> &'static str {
    match palette {
        DiffPalette::Default => "Default",
        DiffPalette::Colorblind => "Colorblind: blue and orange",
        DiffPalette::HighContrast => "High contrast",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_palette_round_trips() {
        for palette in ALL_DIFF_PALETTES {
            assert_eq!(
                diff_palette_from_wire(Some(diff_palette_wire(palette))),
                palette
            );
        }
        assert_eq!(
            diff_palette_wire(DiffPalette::HighContrast),
            "high_contrast"
        );
    }

    #[test]
    fn an_unknown_value_is_the_default_palette() {
        for stored in [None, Some(""), Some("sepia"), Some("COLORBLIND")] {
            assert_eq!(
                diff_palette_from_wire(stored.map(str::to_string)),
                DiffPalette::Default
            );
        }
    }
}
