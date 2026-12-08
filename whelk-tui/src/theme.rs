use ratatui::style::Color;
use whelk_core::diff_palette::DiffPalette;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ledger {
    pub foreground: Color,
    pub secondary: Color,
    pub hairline: Color,
    pub accent: Color,
    pub work: Color,
    pub surface: Color,
    pub success: Color,
    pub failure: Color,
    pub seal: Color,
    pub seal_text: Color,
    pub diff_added: Color,
    pub diff_removed: Color,
    pub diff_added_colorblind: Color,
    pub diff_removed_colorblind: Color,
    pub diff_added_high_contrast: Color,
    pub diff_removed_high_contrast: Color,
    pub diff: DiffPalette,
}

pub const LIGHT: Ledger = Ledger {
    foreground: Color::Rgb(0x1A, 0x1B, 0x1E),
    secondary: Color::Rgb(0x5F, 0x5D, 0x59),
    hairline: Color::Rgb(0xE0, 0xDD, 0xD6),
    accent: Color::Rgb(0x17, 0x72, 0x6B),
    work: Color::Rgb(0xA9, 0x4F, 0x28),
    surface: Color::Rgb(0xF1, 0xEF, 0xEA),
    success: Color::Rgb(0x17, 0x72, 0x6B),
    failure: Color::Rgb(0xB3, 0x26, 0x1E),
    seal: Color::Rgb(0x1A, 0x1B, 0x1E),
    seal_text: Color::Rgb(0xFB, 0xF7, 0xF0),
    diff_added: Color::Rgb(0x17, 0x72, 0x6B),
    diff_removed: Color::Rgb(0xB3, 0x26, 0x1E),
    diff_added_colorblind: Color::Rgb(0x1D, 0x5F, 0xA8),
    diff_removed_colorblind: Color::Rgb(0xA4, 0x4A, 0x00),
    diff_added_high_contrast: Color::Rgb(0x0A, 0x52, 0x33),
    diff_removed_high_contrast: Color::Rgb(0x8A, 0x1A, 0x12),
    diff: DiffPalette::Default,
};

pub const DARK: Ledger = Ledger {
    foreground: Color::Rgb(0xFB, 0xF7, 0xF0),
    secondary: Color::Rgb(0xA5, 0xA3, 0x9E),
    hairline: Color::Rgb(0x30, 0x31, 0x36),
    accent: Color::Rgb(0x4F, 0xB3, 0xA8),
    work: Color::Rgb(0xDE, 0x7A, 0x47),
    surface: Color::Rgb(0x23, 0x24, 0x28),
    success: Color::Rgb(0x4F, 0xB3, 0xA8),
    failure: Color::Rgb(0xF0, 0x8A, 0x7E),
    seal: Color::Rgb(0xFB, 0xF7, 0xF0),
    seal_text: Color::Rgb(0x1A, 0x1B, 0x1E),
    diff_added: Color::Rgb(0x4F, 0xB3, 0xA8),
    diff_removed: Color::Rgb(0xF0, 0x8A, 0x7E),
    diff_added_colorblind: Color::Rgb(0x7C, 0xB6, 0xF2),
    diff_removed_colorblind: Color::Rgb(0xF2, 0xA1, 0x5A),
    diff_added_high_contrast: Color::Rgb(0x9B, 0xE8, 0xBC),
    diff_removed_high_contrast: Color::Rgb(0xFF, 0xB4, 0xA9),
    diff: DiffPalette::Default,
};

impl Ledger {
    pub fn diff_colors(&self) -> (Color, Color) {
        match self.diff {
            DiffPalette::Default => (self.diff_added, self.diff_removed),
            DiffPalette::Colorblind => (self.diff_added_colorblind, self.diff_removed_colorblind),
            DiffPalette::HighContrast => (
                self.diff_added_high_contrast,
                self.diff_removed_high_contrast,
            ),
        }
    }
}

pub const QR_DARK: Color = Color::Black;
pub const QR_LIGHT: Color = Color::White;

pub fn appearance(named: Option<&str>, color_fg_bg: Option<&str>) -> Ledger {
    match named.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("light") => return LIGHT,
        Some("dark") => return DARK,
        _ => {}
    }
    if let Some(background) = color_fg_bg.and_then(|it| it.rsplit(';').next()) {
        if let Ok(index) = background.trim().parse::<u8>() {
            return if index <= 6 || index == 8 {
                DARK
            } else {
                LIGHT
            };
        }
    }
    DARK
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn linux_stylesheet() -> String {
        let path: PathBuf = [env!("CARGO_MANIFEST_DIR"), "..", "linux", "src", "theme.rs"]
            .iter()
            .collect();
        std::fs::read_to_string(path).expect("the Linux client's stylesheet")
    }

    fn hex(color: Color) -> String {
        match color {
            Color::Rgb(r, g, b) => format!("#{r:02X}{g:02X}{b:02X}"),
            other => panic!("Ledger is truecolor and {other:?} is not"),
        }
    }

    #[test]
    fn the_palette_matches_the_linux_client() {
        let stylesheet = linux_stylesheet();
        let block = |name: &str| -> String {
            let at = stylesheet
                .find(name)
                .unwrap_or_else(|| panic!("{name} is gone from the Linux stylesheet"));
            let rest = &stylesheet[at..];
            let end = rest.find("\"#;").expect("the block is closed");
            rest[..end].to_string()
        };
        let declared = |block: &str, token: &str| -> String {
            let needle = format!("@define-color whelk_{token} ");
            let at = block
                .find(&needle)
                .unwrap_or_else(|| panic!("no {token} in this block"))
                + needle.len();
            block[at..at + 7].to_string()
        };

        let light = block("LEDGER_LIGHT_CSS");
        let dark = block("LEDGER_DARK_CSS");
        for (token, ours, theirs) in [
            ("foreground", LIGHT.foreground, DARK.foreground),
            ("secondary", LIGHT.secondary, DARK.secondary),
            ("hairline", LIGHT.hairline, DARK.hairline),
            ("accent", LIGHT.accent, DARK.accent),
            ("work", LIGHT.work, DARK.work),
            ("surface", LIGHT.surface, DARK.surface),
            ("success", LIGHT.success, DARK.success),
            ("failure", LIGHT.failure, DARK.failure),
            ("seal", LIGHT.seal, DARK.seal),
            ("seal_text", LIGHT.seal_text, DARK.seal_text),
        ] {
            assert_eq!(declared(&light, token), hex(ours), "light {token}");
            assert_eq!(declared(&dark, token), hex(theirs), "dark {token}");
        }
    }

    #[test]
    fn the_named_appearance_wins() {
        assert_eq!(appearance(Some("light"), Some("15;0")), LIGHT);
        assert_eq!(appearance(Some("DARK"), Some("0;15")), DARK);
        assert_eq!(appearance(Some(" light "), None), LIGHT);
    }

    #[test]
    fn the_terminal_is_read_when_it_says() {
        assert_eq!(appearance(None, Some("15;0")), DARK);
        assert_eq!(appearance(None, Some("0;15")), LIGHT);
        assert_eq!(appearance(None, Some("15;default;0")), DARK);
    }

    #[test]
    fn an_unreadable_answer_is_not_guessed_at() {
        assert_eq!(appearance(None, None), DARK);
        assert_eq!(appearance(None, Some("")), DARK);
        assert_eq!(appearance(None, Some("rgb:ffff/ffff/ffff")), DARK);
        assert_eq!(appearance(Some("mauve"), None), DARK);
    }
}
