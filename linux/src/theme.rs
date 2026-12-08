pub const LEDGER_LIGHT_CSS: &str = r#"
@define-color whelk_background #FBF7F0;
@define-color whelk_surface #F1EFEA;
@define-color whelk_foreground #1A1B1E;
@define-color whelk_secondary #5F5D59;
@define-color whelk_hairline #E0DDD6;
@define-color whelk_accent #17726B;
@define-color whelk_accent_text #FBF7F0;
@define-color whelk_work #A94F28;
@define-color whelk_seal #1A1B1E;
@define-color whelk_seal_text #FBF7F0;
@define-color whelk_success #17726B;
@define-color whelk_failure #B3261E;
@define-color whelk_diff_added #17726B;
@define-color whelk_diff_removed #B3261E;
@define-color whelk_diff_added_colorblind #1D5FA8;
@define-color whelk_diff_removed_colorblind #A44A00;
@define-color whelk_diff_added_high_contrast #0A5233;
@define-color whelk_diff_removed_high_contrast #8A1A12;
"#;

pub const LEDGER_DARK_CSS: &str = r#"
@define-color whelk_background #1A1B1E;
@define-color whelk_surface #232428;
@define-color whelk_foreground #FBF7F0;
@define-color whelk_secondary #A5A39E;
@define-color whelk_hairline #303136;
@define-color whelk_accent #4FB3A8;
@define-color whelk_accent_text #1A1B1E;
@define-color whelk_work #DE7A47;
@define-color whelk_seal #FBF7F0;
@define-color whelk_seal_text #1A1B1E;
@define-color whelk_success #4FB3A8;
@define-color whelk_failure #F08A7E;
@define-color whelk_diff_added #4FB3A8;
@define-color whelk_diff_removed #F08A7E;
@define-color whelk_diff_added_colorblind #7CB6F2;
@define-color whelk_diff_removed_colorblind #F2A15A;
@define-color whelk_diff_added_high_contrast #9BE8BC;
@define-color whelk_diff_removed_high_contrast #FFB4A9;
"#;

pub const LEDGER_CSS: &str = r#"
window {
  font-family: "Inter", sans-serif;
}

window.background, .whelk-content {
  background-color: @whelk_background;
  color: @whelk_foreground;
}

/* The sidebar is a surface, flat and opaque. Glass is only for transient
   floating chrome, and a list holding the record is not that. */
.whelk-sidebar {
  background-color: @whelk_surface;
  border-right: 1px solid @whelk_hairline;
}

/* **A list gets a rule or it gets libadwaita's.** A `GtkListBox` with no
   background of its own takes `list { background-color: @view_bg_color; }`,
   which is a third fill inside a `.whelk-content` window and is neither of the
   two surfaces the Ledger allows. Transparent, so the list reads the pane it
   sits in rather than introducing one. */
.whelk-list {
  background-color: transparent;
}

.whelk-row {
  background-color: transparent;
  color: @whelk_foreground;
  border-left: 2px solid transparent;
  border-radius: 0;
  /* 8px vertical matches the Apple and Android list row density (WHK-1652). */
  padding: 8px 12px;
}

/* The @-mention popover list. It floats over the composer, so it takes the
   surface fill and a hairline frame, square and flat, rather than reading the
   content pane behind it. */
.whelk-picker {
  background-color: @whelk_surface;
  border: 1px solid @whelk_hairline;
}

/* The second pane in a split holds the record, so it is a content surface, the
   same as the primary pane and the main window. */
.whelk-pane {
  background-color: @whelk_background;
}

/* Selection is structural: the row inverts to the content surface and takes a
   2px accent rule on its leading edge. Never an accent fill, which the accent
   budget forbids for a list row. */
.whelk-row:selected {
  background-color: @whelk_background;
  color: @whelk_foreground;
  border-left: 2px solid @whelk_accent;
}

/* The mark's stroke, so the drawing reads the accent off the theme rather than
   naming a color. `xtask lint-ledger` reads Rust now, and a literal in the draw
   function would be exactly the finding it went looking for. */
.whelk-mark {
  color: @whelk_foreground;
}

.whelk-badge {
  border: 1px solid @whelk_hairline;
  border-radius: 0;
  padding: 6px 10px;
}

/* A council opinion column (WHK-608): a surface card with a hairline frame,
   square and flat, holding one seat's answer. */
.whelk-council-column {
  background-color: @whelk_surface;
  border: 1px solid @whelk_hairline;
  padding: 12px;
  min-width: 260px;
}

/* A cloud seat left the perimeter, so its column carries a 2px Shell rule on
   the leading edge. Never a fill. */
.whelk-council-cloud {
  border-left: 2px solid @whelk_work;
}

/* The chairman synthesis: a surface card with a 2px accent rule on the leading
   edge, marking the final answer. */
.whelk-council-synthesis {
  background-color: @whelk_surface;
  border: 1px solid @whelk_hairline;
  border-left: 2px solid @whelk_accent;
  padding: 12px;
}

.whelk-badge-label {
  font-size: 13px;
  font-weight: 500;
  color: @whelk_foreground;
}

/* The conversation row's kind tile: a square hairline frame on the content
   surface, holding a symbolic glyph in the secondary color. Square and flat,
   like every other frame in this identity. The Apple and Android rows draw the
   same tile from the same tokens. */
.whelk-kind-tile {
  background-color: @whelk_background;
  border: 1px solid @whelk_hairline;
  min-width: 28px;
  min-height: 28px;
}

.whelk-kind-tile image {
  color: @whelk_secondary;
}

.whelk-kind-tile.whelk-work image {
  color: @whelk_work;
}

.whelk-row-status {
  font-size: 12px;
}

.whelk-title {
  font-family: "Fraunces 72pt", serif;
  font-size: 20px;
  color: @whelk_foreground;
}

/* The conversation list masthead. The serif display face, larger than a
   heading, to carry the size the Apple and Android lists give it. */
.whelk-masthead {
  font-family: "Fraunces 72pt", serif;
  font-size: 24px;
  color: @whelk_foreground;
}

.whelk-meta {
  font-size: 12px;
  color: @whelk_secondary;
}

/* Mono is a whitelist, never a vibe: code, hosts, ports, paths, SHAs, token
   counts, model identifiers, and uppercase labels. Never assistant prose, and
   never above 12px. */
/* The platform's monospace, which is what the other two clients use:
   `WhelkFont.data` is `.system(design: .monospaced)` on Apple and Android's
   Ledger uses `FontFamily.Monospace`. Neither ships a mono face, and IBM Plex
   Mono is the site's data face rather than a client's. This named Plex and
   shipped nothing, so it resolved to the generic anyway (RD-636). */
.whelk-mono {
  font-family: monospace;
  font-size: 12px;
}

/* The seal badge (the CLOUD header mark, a board card's state, a verified
   partner) is a pill: Apple draws it in a Capsule and Android in a SealPill, so
   Linux takes a full radius to match. A pill is the one place besides a bubble
   where this identity allows round corners. */
.whelk-seal {
  background-color: @whelk_seal;
  color: @whelk_seal_text;
  border-radius: 999px;
  padding: 0 6px;
  font-size: 10px;
}

.whelk-added {
  color: @whelk_diff_added;
}

.whelk-removed {
  color: @whelk_diff_removed;
}

/* A workspace or chat boundary divider. A hairline above and below, which is
   how this identity separates things: no fill, no tint, no second surface. */
.whelk-boundary {
  border-top: 1px solid @whelk_hairline;
  border-bottom: 1px solid @whelk_hairline;
  padding: 4px 0;
}

.whelk-accent-glyph {
  color: @whelk_accent;
}

/* Markdown headings (RD-169). Set in the working face and separated by weight
   and size: the serif names the product and is never working UI. Square, no
   fill, no rule, which is what keeps a heading a heading rather than a banner. */
/* **Relative, because the body size is the desktop's.** `.whelk-prose` sets no
   `font-size`, so prose is whatever the person configured: Cantarell 11 is
   about 14.7px on a stock GNOME, and anyone who has set 12pt gets 16px. Against
   fixed pixels that made an h2 the same size as the paragraph around it and an
   h3 smaller than it. Android's ladder is 26/22/19 against a 17sp body, and it
   holds at any accessibility scale for the same reason these do now. */
.whelk-heading-1 {
  font-size: 1.5em;
  font-weight: 600;
}

.whelk-heading-2 {
  font-size: 1.3em;
  font-weight: 600;
}

.whelk-heading-3 {
  font-size: 1.15em;
  font-weight: 600;
}

/* A block quote. Separation by a hairline on the leading edge, which is how
   this identity separates anything: no second surface and no tint. */
.whelk-quote {
  border-left: 2px solid @whelk_hairline;
  padding-left: 10px;
}

.whelk-label {
  font-family: monospace;
  font-size: 11px;
  letter-spacing: 0.14em;
  color: @whelk_secondary;
}

/* A group heading over a set of form fields, in the uppercase label voice the
   other clients give a section label. The views that use it are the invite,
   pairing, tools, add-server, approve-partner and seat forms. */
.whelk-group-label {
  font-family: monospace;
  font-size: 11px;
  letter-spacing: 0.14em;
  color: @whelk_secondary;
}

/* Work prose renders proportional, exactly like Chat. The fixed-width console
   voice was deleted on the Apple client and must not come back here.

   **The family is set, not only the color.** GTK CSS inherits font properties,
   so a `.whelk-prose` label inside a `.whelk-code` card took the card's
   monospace: the permission card's title is a sentence a person reads, and the
   whitelist rules out mono for any sentence. Setting only the color left the
   class meaning "untinted" rather than "proportional". */
.whelk-prose {
  font-family: "Inter", sans-serif;
  color: @whelk_foreground;
  line-height: 1.5;
}

/* The first-use notice over an empty transcript: the figure, a title and one
   line in the brand voice. The title stays proportional and untinted, a size
   above the body, never the serif working UI rules out. */
.whelk-empty-title {
  font-size: 1.15em;
}

/* The jump-to-latest control over the transcript. A pill the identity permits,
   surface fill with a hairline, and an accent glyph inside the 2px budget, not
   an accent fill. It shows only while the transcript rests above its end. */
.whelk-scroll-bottom {
  background-image: none;
  background-color: @whelk_surface;
  border: 1px solid @whelk_hairline;
  border-radius: 9999px;
  color: @whelk_accent;
  min-width: 20px;
  min-height: 20px;
  padding: 6px;
  margin: 12px;
}

.whelk-code {
  background-color: @whelk_surface;
  border: 1px solid @whelk_hairline;
  border-radius: 0;
  padding: 8px;
  font-family: monospace;
  font-size: 12px;
}

/* A framed field for prose a person writes: the surface fill and the hairline
   that `whelk-code` carries, without its monospace. GTK CSS inherits font
   properties, so a sentence inside a `whelk-code` frame took the frame's face,
   and the whitelist rules mono out for any full sentence. */
.whelk-field {
  background-color: @whelk_surface;
  border: 1px solid @whelk_hairline;
  border-radius: 0;
  padding: 8px;
  font-family: "Inter", sans-serif;
  color: @whelk_foreground;
}

.whelk-tool-image {
  background-color: @whelk_surface;
  border: 1px solid @whelk_hairline;
  border-radius: 0;
  padding: 4px;
}

.whelk-composer {
  background-color: @whelk_surface;
  border-top: 1px solid @whelk_hairline;
}

.whelk-composer-view {
  background-color: transparent;
}

/* The on-device dictation and meeting-capture buttons are quiet icon buttons on
   the composer, with no fill of their own. While a capture runs, the glyph
   takes the Work color to mark the active state, the same signal Shell gives an
   armed session. */
.whelk-mic,
.whelk-meeting {
  background-image: none;
  background-color: transparent;
}

.whelk-recording {
  color: @whelk_work;
}

.whelk-send-quiet {
  background-color: transparent;
  color: @whelk_foreground;
  border: 1px solid @whelk_hairline;
}

.whelk-pane-header {
  background-color: @whelk_surface;
  border-bottom: 1px solid @whelk_hairline;
  padding: 4px 12px 4px 20px;
}

paned.whelk-sessions > separator {
  background-color: @whelk_hairline;
  min-width: 1px;
}

/* The one accent-filled control on this screen, which is the whole budget. */
/* The preferred answer on a card, marked structurally rather than filled.
   The accent fills exactly one control per screen and that one is the composer's send
   button, so a second fill on a permission card is over budget. */
.whelk-preferred {
  border: 2px solid @whelk_accent;
  border-radius: 0;
}

.whelk-danger {
  border: 1px solid @whelk_failure;
  border-radius: 0;
  color: @whelk_failure;
}

.whelk-send {
  background-image: none;
  background-color: @whelk_accent;
  color: @whelk_accent_text;
  border: none;
  border-radius: 999px;
  padding: 6px 16px;
}

.whelk-send:disabled {
  background-image: none;
  background-color: @whelk_hairline;
  color: @whelk_secondary;
}

/* Status colors are brand, never the system's, inside a branded surface. */
.whelk-failure { color: @whelk_failure; }

/* The turn-error and cancelled banners. The identity gives short-lived chrome a
   glass surface on the app clients; GTK has no glass, so the Linux form is a
   flat surface with a hairline and a 2px leading rule, failure for an error and
   a quieter secondary for a stop. */
.whelk-error-banner {
  background-color: @whelk_surface;
  border: 1px solid @whelk_hairline;
  border-left: 2px solid @whelk_failure;
  padding: 8px;
}

.whelk-cancelled-banner {
  background-color: @whelk_surface;
  border: 1px solid @whelk_hairline;
  border-left: 2px solid @whelk_secondary;
  padding: 8px;
}

/* The streaming caret: a thin foreground bar that blinks at the end of the open
   answer while a turn streams, the live-typing signal the app clients show. */
.whelk-caret {
  background-color: @whelk_foreground;
  min-width: 2px;
  min-height: 16px;
}
.whelk-secondary { color: @whelk_secondary; }
.whelk-success { color: @whelk_success; }
.whelk-work { color: @whelk_work; }

.whelk-turn-summary {
  background-image: none;
  background-color: @whelk_surface;
  border: 1px solid @whelk_hairline;
  border-left: 2px solid @whelk_work;
  border-radius: 0;
  box-shadow: none;
  padding: 8px;
}

switch:checked {
  background-color: @whelk_seal;
}

switch:checked > slider {
  background-color: @whelk_seal_text;
}

checkbutton check:checked {
  background-color: @whelk_seal;
  color: @whelk_seal_text;
}
"#;

pub struct Token;

impl Token {
    pub const fn foreground(dark: bool) -> &'static str {
        if dark {
            "#FBF7F0"
        } else {
            "#1A1B1E"
        }
    }

    pub const fn secondary(dark: bool) -> &'static str {
        if dark {
            "#A5A39E"
        } else {
            "#5F5D59"
        }
    }

    pub const fn success(dark: bool) -> &'static str {
        if dark {
            "#4FB3A8"
        } else {
            "#17726B"
        }
    }

    pub const fn failure(dark: bool) -> &'static str {
        if dark {
            "#F08A7E"
        } else {
            "#B3261E"
        }
    }
}

pub fn install() {
    let Some(display) = gtk4::gdk::Display::default() else {
        return;
    };

    let rules = gtk4::CssProvider::new();
    rules.load_from_data(LEDGER_CSS);
    gtk4::style_context_add_provider_for_display(
        &display,
        &rules,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let palette = gtk4::CssProvider::new();
    gtk4::style_context_add_provider_for_display(
        &display,
        &palette,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION - 1,
    );

    DIFF_RULES.with(|diff| {
        gtk4::style_context_add_provider_for_display(
            &display,
            diff,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        )
    });

    let manager = libadwaita::StyleManager::default();
    apply_palette(&palette, manager.is_dark());
    manager.connect_dark_notify({
        let palette = palette.clone();
        move |manager| apply_palette(&palette, manager.is_dark())
    });
}

fn apply_palette(provider: &gtk4::CssProvider, dark: bool) {
    provider.load_from_data(if dark {
        LEDGER_DARK_CSS
    } else {
        LEDGER_LIGHT_CSS
    });
}

pub type Appearance = whelk_core::appearance::AppearanceChoice;

pub const ALL_APPEARANCES: [Appearance; 3] =
    [Appearance::Dark, Appearance::Paper, Appearance::System];

pub trait AppearanceExt {
    fn wire(self) -> String;
    fn from_wire(stored: Option<&str>) -> Appearance;
    fn label(self) -> &'static str;
    fn all() -> [Appearance; 3];
}

impl AppearanceExt for Appearance {
    fn wire(self) -> String {
        whelk_core::appearance::appearance_wire(self)
    }

    fn from_wire(value: Option<&str>) -> Self {
        whelk_core::appearance::appearance_from_wire(value.map(str::to_string))
    }

    fn label(self) -> &'static str {
        match self {
            Appearance::Dark => "Dark",
            Appearance::Paper => "Paper",
            Appearance::System => "Follow the desktop",
        }
    }

    fn all() -> [Appearance; 3] {
        ALL_APPEARANCES
    }
}

pub type DiffPalette = whelk_core::diff_palette::DiffPalette;

thread_local! {
    static DIFF_RULES: gtk4::CssProvider = gtk4::CssProvider::new();
}

fn diff_css(palette: DiffPalette) -> String {
    let suffix = match palette {
        DiffPalette::Default => "",
        DiffPalette::Colorblind => "_colorblind",
        DiffPalette::HighContrast => "_high_contrast",
    };
    format!(
        ".whelk-added {{ color: @whelk_diff_added{suffix}; }}\n\
         .whelk-removed {{ color: @whelk_diff_removed{suffix}; }}\n"
    )
}

pub fn apply_diff_palette(stored: Option<String>) {
    let palette = whelk_core::diff_palette::diff_palette_from_wire(stored);
    DIFF_RULES.with(|diff| diff.load_from_data(&diff_css(palette)));
}

pub fn apply_appearance(choice: Appearance) {
    let manager = libadwaita::StyleManager::default();
    manager.set_color_scheme(match choice {
        Appearance::Dark => libadwaita::ColorScheme::ForceDark,
        Appearance::Paper => libadwaita::ColorScheme::ForceLight,
        Appearance::System => libadwaita::ColorScheme::Default,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_token_matches_the_stylesheet() {
        let declared = |css: &str, token: &str| -> String {
            let needle = format!("@define-color whelk_{token} ");
            let at = css
                .find(&needle)
                .unwrap_or_else(|| panic!("no whelk_{token} in this palette"))
                + needle.len();
            let rest = &css[at..];
            let end = rest.find(';').expect("a terminated declaration");
            rest[..end].trim().to_string()
        };

        for (name, light, dark) in [
            (
                "foreground",
                Token::foreground(false),
                Token::foreground(true),
            ),
            ("secondary", Token::secondary(false), Token::secondary(true)),
            ("success", Token::success(false), Token::success(true)),
            ("failure", Token::failure(false), Token::failure(true)),
        ] {
            assert_eq!(
                declared(LEDGER_LIGHT_CSS, name),
                light,
                "light {name}: the stylesheet and Token disagree"
            );
            assert_eq!(
                declared(LEDGER_DARK_CSS, name),
                dark,
                "dark {name}: the stylesheet and Token disagree"
            );
        }
    }

    #[test]
    fn every_diff_palette_names_a_declared_color() {
        for palette in whelk_core::diff_palette::ALL_DIFF_PALETTES {
            let css = diff_css(palette);
            for name in css.split('@').skip(1) {
                let name = name.split(';').next().expect("a terminated color");
                let declared = format!("@define-color {name} ");
                assert!(LEDGER_LIGHT_CSS.contains(&declared), "light has no {name}");
                assert!(LEDGER_DARK_CSS.contains(&declared), "dark has no {name}");
            }
        }
    }

    #[test]
    fn an_on_off_control_takes_the_seal() {
        for (selector, declaration) in [
            ("switch:checked {", "background-color: @whelk_seal;"),
            (
                "switch:checked > slider {",
                "background-color: @whelk_seal_text;",
            ),
            (
                "checkbutton check:checked {",
                "background-color: @whelk_seal;",
            ),
        ] {
            let at = LEDGER_CSS
                .find(selector)
                .unwrap_or_else(|| panic!("no {selector} rule, so the system accent fills it"));
            let end = at + LEDGER_CSS[at..].find('}').expect("a closed rule");
            assert!(
                LEDGER_CSS[at..end].contains(declaration),
                "{selector} must hold {declaration}"
            );
        }
    }

    #[test]
    fn an_unknown_appearance_follows_the_desktop() {
        assert_eq!(Appearance::from_wire(None), Appearance::System);
        assert_eq!(Appearance::from_wire(Some("")), Appearance::System);
        assert_eq!(
            Appearance::from_wire(Some("chartreuse")),
            Appearance::System
        );
    }

    #[test]
    fn every_appearance_round_trips() {
        for choice in Appearance::all() {
            assert_eq!(Appearance::from_wire(Some(&choice.wire())), choice);
        }
    }
}
