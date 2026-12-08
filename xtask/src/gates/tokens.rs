use std::collections::BTreeSet;

use regex::{Captures, Regex};
use serde_json::{json, Map, Value};

use super::args;
use super::pyformat::{py_json, py_number, py_re_escape, DEFAULT_JSON};
use super::text::{files_under, py_repr, read_text, relative};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "build-tokens";
const SOURCE: &str = "design/tokens.json";
const SWIFT: &str = "Whelk/Support/WhelkTheme.swift";
const SWIFT_LABELS: &str = "Whelk/Support/LedgerLabels.swift";
const KOTLIN: &str = "android/app/src/main/kotlin/app/whelk/ui/theme/Ledger.kt";
const LINUX: &str = "linux/src/theme.rs";
const TUI: &str = "whelk-tui/src/theme.rs";
const SITE: &str = "site/whelk.css";
const ADMIN: &str = "whelk-server/src/admin.css";
const ACCENT_COLORSET: &str = "Whelk/Assets.xcassets/AccentColor.colorset/Contents.json";
const PICKER: &str = "whelk-server/src/oauth/picker.rs";

const LINUX_NAMES: [(&str, &str); 18] = [
    ("background", "whelk_background"),
    ("surface", "whelk_surface"),
    ("foreground", "whelk_foreground"),
    ("secondary", "whelk_secondary"),
    ("hairline", "whelk_hairline"),
    ("accent", "whelk_accent"),
    ("accentText", "whelk_accent_text"),
    ("work", "whelk_work"),
    ("seal", "whelk_seal"),
    ("sealText", "whelk_seal_text"),
    ("success", "whelk_success"),
    ("failure", "whelk_failure"),
    ("diffAdded", "whelk_diff_added"),
    ("diffRemoved", "whelk_diff_removed"),
    ("diffAddedColorblind", "whelk_diff_added_colorblind"),
    ("diffRemovedColorblind", "whelk_diff_removed_colorblind"),
    ("diffAddedHighContrast", "whelk_diff_added_high_contrast"),
    (
        "diffRemovedHighContrast",
        "whelk_diff_removed_high_contrast",
    ),
];
const LINUX_TOKENS: [&str; 4] = ["foreground", "secondary", "success", "failure"];
const TUI_FIELDS: [(&str, &str); 16] = [
    ("foreground", "foreground"),
    ("secondary", "secondary"),
    ("hairline", "hairline"),
    ("accent", "accent"),
    ("work", "work"),
    ("surface", "surface"),
    ("success", "success"),
    ("failure", "failure"),
    ("seal", "seal"),
    ("sealText", "seal_text"),
    ("diffAdded", "diff_added"),
    ("diffRemoved", "diff_removed"),
    ("diffAddedColorblind", "diff_added_colorblind"),
    ("diffRemovedColorblind", "diff_removed_colorblind"),
    ("diffAddedHighContrast", "diff_added_high_contrast"),
    ("diffRemovedHighContrast", "diff_removed_high_contrast"),
];
const SITE_VARS: [(&str, &str); 13] = [
    ("background", "--bg"),
    ("surface", "--surface"),
    ("foreground", "--fg"),
    ("secondary", "--fg-2"),
    ("accent", "--accent"),
    ("seal", "--seal"),
    ("sealText", "--seal-text"),
    ("hairline", "--hairline"),
    ("hairlineEmphasis", "--hairline-emphasis"),
    ("accentText", "--accent-text"),
    ("work", "--work"),
    ("success", "--status-ok"),
    ("failure", "--status-fail"),
];
const SWIFT_LABEL_TOKENS: [(&str, &str); 2] = [("danger", "failure"), ("success", "success")];
const DIFF_TOKENS: [&str; 6] = [
    "diffAdded",
    "diffRemoved",
    "diffAddedColorblind",
    "diffRemovedColorblind",
    "diffAddedHighContrast",
    "diffRemovedHighContrast",
];
const SWIFT_TOKENS: [&str; 17] = [
    "background",
    "surface",
    "foreground",
    "secondary",
    "accent",
    "accentText",
    "work",
    "seal",
    "sealText",
    "hairline",
    "hairlineEmphasis",
    "diffAdded",
    "diffRemoved",
    "diffAddedColorblind",
    "diffRemovedColorblind",
    "diffAddedHighContrast",
    "diffRemovedHighContrast",
];
const THEME_COLOR_FILES: [&str; 1] = ["release-notes/changelog.html"];
const ANDROID_XML: [(&str, &str); 2] = [
    ("android/app/src/main/res/values/colors.xml", "light"),
    ("android/app/src/main/res/values-night/colors.xml", "dark"),
];
const ANDROID_XML_NAMES: [(&str, &str); 5] = [
    ("whelk_background", "background"),
    ("whelk_accent", "accent"),
    ("whelk_surface", "surface"),
    ("whelk_foreground", "foreground"),
    ("whelk_hairline", "hairline"),
];
const PREVIEW_FILES: [&str; 2] = [
    "Whelk/Views/ArtifactPreview.swift",
    "Whelk/Views/LocalhostPreview.swift",
];
const ADMIN_VARS: [&str; 7] = [
    "background",
    "surface",
    "foreground",
    "secondary",
    "accent",
    "hairline",
    "failure",
];

pub struct Colors(Map<String, Value>);

impl Colors {
    pub fn get(&self, token: &str, side: &str) -> Result<&str, String> {
        self.0
            .get(token)
            .and_then(|pair| pair.get(side))
            .and_then(Value::as_str)
            .ok_or_else(|| {
                format!("{SOURCE} has no {token}.{side} color. Add it as #RRGGBB, then run the generator again.")
            })
    }

    fn names(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }
}

pub fn colors_in(text: &str) -> Result<Colors, String> {
    let data: Value = serde_json::from_str(text).map_err(|error| {
        format!("{SOURCE} is not valid JSON: {error}. Fix the file, then run the generator again.")
    })?;
    match data.get("colors") {
        Some(Value::Object(colors)) => Ok(Colors(colors.clone())),
        _ => Err(format!(
            "{SOURCE} has no colors object. Restore it from git, then run the generator again."
        )),
    }
}

pub fn read_colors(tree: &Tree) -> Result<Colors, String> {
    colors_in(&read_text(&tree.path(SOURCE))?)
}

fn load(tree: &Tree) -> Result<Colors, String> {
    let text = read_text(&tree.path(SOURCE))?;
    let data: Value = serde_json::from_str(&text).map_err(|error| {
        format!("{SOURCE} is not valid JSON: {error}. Fix the file, then run the generator again.")
    })?;
    let colors = colors_in(&text)?;
    let shape = Regex::new(r"^#[0-9A-F]{6}$").expect("a valid pattern");
    for name in colors.names() {
        for side in ["light", "dark"] {
            let value = colors.0[name].get(side);
            match value.and_then(Value::as_str) {
                Some(hex) if shape.is_match(hex) => {}
                Some(hex) => {
                    return Err(format!(
                        "{name}.{side} is {}; write colors as #RRGGBB in upper case",
                        py_repr(hex)
                    ))
                }
                None => {
                    return Err(format!(
                        "{name}.{side} is not a string; write colors as #RRGGBB in upper case"
                    ))
                }
            }
        }
    }
    let rules = data
        .get("contrast")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    check_contrast(&colors, &rules)?;
    check_coverage(&colors)?;
    Ok(colors)
}

fn luminance(hex: &str) -> f64 {
    let channel = |value: u32| -> f64 {
        let c = f64::from(value) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let part = |start: usize| u32::from_str_radix(&hex[start..start + 2], 16).unwrap_or(0);
    0.2126 * channel(part(1)) + 0.7152 * channel(part(3)) + 0.0722 * channel(part(5))
}

fn ratio(a: &str, b: &str) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn check_contrast(colors: &Colors, rules: &[Value]) -> Result<(), String> {
    if rules.is_empty() {
        return Err(
            "design/tokens.json has no contrast rules; every pair needs a floor".to_string(),
        );
    }
    for rule in rules {
        let text = rule.get("text").and_then(Value::as_str).ok_or_else(|| {
            format!("a contrast rule in {SOURCE} has no text token. Name the token it holds.")
        })?;
        let grounds = rule.get("on").and_then(Value::as_array).ok_or_else(|| {
            format!("the contrast rule for {text} in {SOURCE} has no on list. Name the grounds it sits on.")
        })?;
        for ground in grounds {
            let ground = ground.as_str().unwrap_or_default();
            for side in ["light", "dark"] {
                let measured = ratio(colors.get(text, side)?, colors.get(ground, side)?);
                if let Some(Value::Number(minimum)) = rule.get("minimum") {
                    if measured < minimum.as_f64().unwrap_or(0.0) {
                        return Err(format!(
                            "{text} on {ground} ({side}) is {measured:.2}:1, under the {}:1 floor. Change the pair in design/tokens.json.",
                            py_number(minimum)
                        ));
                    }
                }
                if let Some(Value::Number(maximum)) = rule.get("maximum") {
                    if measured > maximum.as_f64().unwrap_or(f64::MAX) {
                        return Err(format!(
                            "{text} on {ground} ({side}) is {measured:.2}:1, over the {}:1 ceiling. Change the pair in design/tokens.json.",
                            py_number(maximum)
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn check_coverage(colors: &Colors) -> Result<(), String> {
    let swift: BTreeSet<&str> = SWIFT_TOKENS
        .iter()
        .copied()
        .chain(SWIFT_LABEL_TOKENS.iter().map(|(_, token)| *token))
        .collect();
    let linux: BTreeSet<&str> = LINUX_NAMES.iter().map(|(token, _)| *token).collect();
    let tui: BTreeSet<&str> = TUI_FIELDS.iter().map(|(token, _)| *token).collect();
    let site: BTreeSet<&str> = SITE_VARS.iter().map(|(token, _)| *token).collect();
    let coverage: [(&str, BTreeSet<&str>, Vec<&str>); 4] = [
        ("Swift", swift, vec![]),
        ("Linux", linux, vec!["hairlineEmphasis"]),
        (
            "terminal",
            tui,
            vec!["background", "accentText", "hairlineEmphasis"],
        ),
        ("site", site, DIFF_TOKENS.to_vec()),
    ];
    for (platform, mapped, excluded) in coverage {
        let missing: BTreeSet<&str> = colors
            .names()
            .map(String::as_str)
            .filter(|name| !mapped.contains(name) && !excluded.contains(name))
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "{platform} has no place for {}. Map it in xtask/src/gates/tokens.rs, or add it to that platform's exclusions.",
                missing.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    Ok(())
}

fn hex_body(value: &str) -> &str {
    &value[1..]
}

fn replace_once(
    text: &str,
    pattern: &str,
    replacement: &dyn Fn(&Captures) -> String,
    place: &str,
) -> Result<String, String> {
    let regex = Regex::new(&format!("(?m){pattern}")).map_err(|error| {
        format!(
            "{place}: the pattern {} does not compile: {error}. Fix it in xtask.",
            py_repr(pattern)
        )
    })?;
    let count = regex.find_iter(text).count();
    if count != 1 {
        return Err(format!(
            "{place}: expected one match for {}, found {count}",
            py_repr(pattern)
        ));
    }
    Ok(regex
        .replace(text, |caps: &Captures| replacement(caps))
        .into_owned())
}

fn fixed(value: String) -> impl Fn(&Captures) -> String {
    move |_| value.clone()
}

fn index_of(text: &str, needle: &str, start: usize, place: &str) -> Result<usize, String> {
    text[start..]
        .find(needle)
        .map(|at| at + start)
        .ok_or_else(|| {
            format!(
                "{place} has no {}. Restore the block from git, then run the generator again.",
                py_repr(needle)
            )
        })
}

fn swift(text: &str, colors: &Colors) -> Result<String, String> {
    let mut text = text.to_string();
    for name in SWIFT_TOKENS {
        let light = colors.get(name, "light")?;
        let dark = colors.get(name, "dark")?;
        text = replace_once(
            &text,
            &format!(r"^  static let {name} = Color\([^\n]*(?:\n    [^\n]*\))?$"),
            &fixed(format!(
                "  static let {name} = Color(light: 0x{}, dark: 0x{})",
                hex_body(light),
                hex_body(dark)
            )),
            SWIFT,
        )?;
    }
    Ok(text)
}

fn swift_labels(text: &str, colors: &Colors) -> Result<String, String> {
    let mut text = text.to_string();
    for (name, token) in SWIFT_LABEL_TOKENS {
        let light = colors.get(token, "light")?;
        let dark = colors.get(token, "dark")?;
        text = replace_once(
            &text,
            &format!(
                r"^  static var {name}: Color \{{ Color\(light: 0x[0-9A-F]{{6}}, dark: 0x[0-9A-F]{{6}}\) \}}$"
            ),
            &fixed(format!(
                "  static var {name}: Color {{ Color(light: 0x{}, dark: 0x{}) }}",
                hex_body(light),
                hex_body(dark)
            )),
            SWIFT_LABELS,
        )?;
    }
    Ok(text)
}

fn kotlin(text: &str, colors: &Colors) -> Result<String, String> {
    let mut text = text.to_string();
    for (block, side) in [("LightColors", "light"), ("DarkColors", "dark")] {
        let start = index_of(&text, &format!("private val {block} ="), 0, KOTLIN)?;
        let end = index_of(&text, "\n    )\n", start, KOTLIN)?;
        let mut section = text[start..end].to_string();
        for name in colors.names() {
            section = replace_once(
                &section,
                &format!(r"^        {name} = Color\([^\n]*\),$"),
                &fixed(format!(
                    "        {name} = Color(0xFF{}),",
                    hex_body(colors.get(name, side)?)
                )),
                &format!("{KOTLIN} {block}"),
            )?;
        }
        text = format!("{}{section}{}", &text[..start], &text[end..]);
    }
    Ok(text)
}

fn linux(text: &str, colors: &Colors) -> Result<String, String> {
    let mut text = text.to_string();
    for (constant, side) in [("LEDGER_LIGHT_CSS", "light"), ("LEDGER_DARK_CSS", "dark")] {
        let start = index_of(
            &text,
            &format!("pub const {constant}: &str = r#\""),
            0,
            LINUX,
        )?;
        let end = index_of(&text, "\"#;", start, LINUX)?;
        let mut section = text[start..end].to_string();
        for (token, css_name) in LINUX_NAMES {
            section = replace_once(
                &section,
                &format!(r"^@define-color {css_name} #[0-9A-Fa-f]{{6}};$"),
                &fixed(format!(
                    "@define-color {css_name} {};",
                    colors.get(token, side)?
                )),
                &format!("{LINUX} {constant}"),
            )?;
        }
        text = format!("{}{section}{}", &text[..start], &text[end..]);
    }
    for token in LINUX_TOKENS {
        let light = colors.get(token, "light")?.to_string();
        let dark = colors.get(token, "dark")?.to_string();
        text = replace_once(
            &text,
            &format!(
                r##"(pub const fn {token}\(dark: bool\) -> &'static str \{{\n        if dark \{{\n            )"#[0-9A-Fa-f]{{6}}"(\n        \}} else \{{\n            )"#[0-9A-Fa-f]{{6}}""##
            ),
            &|caps: &Captures| format!("{}\"{dark}\"{}\"{light}\"", &caps[1], &caps[2]),
            &format!("{LINUX} Token::{token}"),
        )?;
    }
    Ok(text)
}

fn rgb(value: &str) -> String {
    [1, 3, 5]
        .iter()
        .map(|at| format!("0x{}", &value[*at..*at + 2]))
        .collect::<Vec<_>>()
        .join(", ")
}

fn tui(text: &str, colors: &Colors) -> Result<String, String> {
    let mut text = text.to_string();
    for (constant, side) in [("LIGHT", "light"), ("DARK", "dark")] {
        let start = index_of(
            &text,
            &format!("pub const {constant}: Ledger = Ledger {{"),
            0,
            TUI,
        )?;
        let end = index_of(&text, "\n};", start, TUI)?;
        let mut section = text[start..end].to_string();
        for (token, field) in TUI_FIELDS {
            section = replace_once(
                &section,
                &format!(r"^    {field}: Color::Rgb\([^\n]*\),$"),
                &fixed(format!(
                    "    {field}: Color::Rgb({}),",
                    rgb(colors.get(token, side)?)
                )),
                &format!("{TUI} {constant}"),
            )?;
        }
        text = format!("{}{section}{}", &text[..start], &text[end..]);
    }
    Ok(text)
}

fn css_block(
    block: &str,
    vars: &[(&str, &str)],
    colors: &Colors,
    side: &str,
    indent: &str,
    place: &str,
) -> Result<String, String> {
    let mut block = block.to_string();
    for (token, var) in vars {
        block = replace_once(
            &block,
            &format!(r"^{indent}{}: [^;]+;$", py_re_escape(var)),
            &fixed(format!(
                "{indent}{var}: {};",
                colors.get(token, side)?.to_lowercase()
            )),
            place,
        )?;
    }
    Ok(block)
}

fn site(text: &str, colors: &Colors) -> Result<String, String> {
    let light_start = index_of(text, ":root {", 0, SITE)?;
    let light_end = index_of(text, "\n}", light_start, SITE)?;
    let light = css_block(
        &text[light_start..light_end],
        &SITE_VARS,
        colors,
        "light",
        "  ",
        &format!("{SITE} :root"),
    )?;
    let text = format!("{}{light}{}", &text[..light_start], &text[light_end..]);
    let media = index_of(
        &text,
        "@media (prefers-color-scheme: dark) {\n  :root {",
        0,
        SITE,
    )?;
    let block_start = index_of(&text, "{", index_of(&text, ":root", media, SITE)?, SITE)? + 1;
    let block_end = index_of(&text, "\n  }", block_start, SITE)?;
    let dark = css_block(
        &text[block_start..block_end],
        &SITE_VARS,
        colors,
        "dark",
        "    ",
        &format!("{SITE} dark"),
    )?;
    Ok(format!(
        "{}{dark}{}",
        &text[..block_start],
        &text[block_end..]
    ))
}

fn admin(text: &str, colors: &Colors) -> Result<String, String> {
    let light_start = index_of(text, ":root {", 0, ADMIN)?;
    let light_end = index_of(text, "\n}", light_start, ADMIN)?;
    let media = index_of(
        text,
        "@media (prefers-color-scheme: dark) {",
        light_end,
        ADMIN,
    )?;
    let dark_start = index_of(text, ":root {", media, ADMIN)?;
    let dark_end = index_of(text, "\n  }", dark_start, ADMIN)?;
    let vars: Vec<(&str, &str)> = ADMIN_VARS
        .iter()
        .map(|token| {
            let var = SITE_VARS
                .iter()
                .find(|(name, _)| name == token)
                .map(|(_, var)| *var)
                .expect("each admin token is a site token");
            (*token, var)
        })
        .collect();
    let mut light = text[light_start..light_end].to_string();
    let mut dark = text[dark_start..dark_end].to_string();
    for pair in &vars {
        light = css_block(
            &light,
            &[*pair],
            colors,
            "light",
            "  ",
            &format!("{ADMIN} :root"),
        )?;
        dark = css_block(
            &dark,
            &[*pair],
            colors,
            "dark",
            "    ",
            &format!("{ADMIN} dark"),
        )?;
    }
    Ok(format!(
        "{}{light}{}{dark}{}",
        &text[..light_start],
        &text[light_end..dark_start],
        &text[dark_end..]
    ))
}

fn colorset_entry(value: &str, dark: bool) -> Value {
    let part = |at: usize| format!("0x{}", &value[at..at + 2]);
    let color = json!({
        "color-space": "srgb",
        "components": {"alpha": "1.000", "red": part(1), "green": part(3), "blue": part(5)},
    });
    let mut entry = Map::new();
    if dark {
        entry.insert(
            "appearances".to_string(),
            json!([{"appearance": "luminosity", "value": "dark"}]),
        );
    }
    entry.insert("color".to_string(), color);
    entry.insert("idiom".to_string(), json!("universal"));
    Value::Object(entry)
}

fn accent_colorset(_text: &str, colors: &Colors) -> Result<String, String> {
    let contents = json!({
        "colors": [
            colorset_entry(colors.get("accent", "light")?, false),
            colorset_entry(colors.get("accent", "dark")?, true),
        ],
        "info": {"author": "xcode", "version": 1},
    });
    Ok(py_json(&contents, &DEFAULT_JSON) + "\n")
}

fn theme_color(text: &str, colors: &Colors, place: &str) -> Result<String, String> {
    let mut text = text.to_string();
    for side in ["light", "dark"] {
        let background = colors.get("background", side)?.to_string();
        text = replace_once(
            &text,
            &format!(
                r#"(<meta name="theme-color" content=")#[0-9A-Fa-f]{{6}}(" media="\(prefers-color-scheme: {side}\)">)"#
            ),
            &|caps: &Captures| format!("{}{background}{}", &caps[1], &caps[2]),
            place,
        )?;
    }
    Ok(text)
}

fn android_xml(text: &str, colors: &Colors, place: &str, side: &str) -> Result<String, String> {
    let mut text = text.to_string();
    for (name, token) in ANDROID_XML_NAMES {
        text = replace_once(
            &text,
            &format!(r#"^    <color name="{name}">#[0-9A-Fa-f]{{6}}</color>$"#),
            &fixed(format!(
                r#"    <color name="{name}">{}</color>"#,
                colors.get(token, side)?
            )),
            place,
        )?;
    }
    Ok(text)
}

fn preview(text: &str, colors: &Colors, place: &str) -> Result<String, String> {
    let light = colors.get("failure", "light")?.to_string();
    let dark = colors.get("failure", "dark")?.to_string();
    let text = replace_once(
        text,
        r"(padding: 24px; color: )#[0-9A-Fa-f]{6}(; \})",
        &|caps: &Captures| format!("{}{light}{}", &caps[1], &caps[2]),
        place,
    )?;
    replace_once(
        &text,
        r"(\{ body \{ color: )#[0-9A-Fa-f]{6}(; \} \})",
        &|caps: &Captures| format!("{}{dark}{}", &caps[1], &caps[2]),
        place,
    )
}

fn picker(text: &str, colors: &Colors, place: &str) -> Result<String, String> {
    let secondary = colors.get("secondary", "light")?.to_string();
    replace_once(
        text,
        r#"(<p style="color:)#[0-9A-Fa-f]{6}(;font-size:\.9em">)"#,
        &|caps: &Captures| format!("{}{secondary}{}", &caps[1], &caps[2]),
        place,
    )
}

enum Render {
    Swift,
    SwiftLabels,
    Kotlin,
    Linux,
    Tui,
    Site,
    Admin,
    AccentColorset,
    Picker,
    Preview,
    AndroidXml(&'static str),
    ThemeColor,
}

fn render(kind: &Render, relative: &str, text: &str, colors: &Colors) -> Result<String, String> {
    match kind {
        Render::Swift => swift(text, colors),
        Render::SwiftLabels => swift_labels(text, colors),
        Render::Kotlin => kotlin(text, colors),
        Render::Linux => linux(text, colors),
        Render::Tui => tui(text, colors),
        Render::Site => site(text, colors),
        Render::Admin => admin(text, colors),
        Render::AccentColorset => accent_colorset(text, colors),
        Render::Picker => picker(text, colors, relative),
        Render::Preview => preview(text, colors, relative),
        Render::AndroidXml(side) => android_xml(text, colors, relative, side),
        Render::ThemeColor => theme_color(text, colors, relative),
    }
}

fn theme_color_targets(tree: &Tree) -> Result<Vec<String>, String> {
    let mut pages = Vec::new();
    for path in files_under(&tree.path("site"), &|name| name.ends_with(".html")) {
        if read_text(&path)?.contains("name=\"theme-color\"") {
            pages.push(relative(&tree.root, &path));
        }
    }
    pages.sort();
    pages.extend(THEME_COLOR_FILES.iter().map(|path| path.to_string()));
    Ok(pages)
}

fn targets(tree: &Tree) -> Result<Vec<(String, Render)>, String> {
    let mut targets: Vec<(String, Render)> = vec![
        (SWIFT.to_string(), Render::Swift),
        (SWIFT_LABELS.to_string(), Render::SwiftLabels),
        (KOTLIN.to_string(), Render::Kotlin),
        (LINUX.to_string(), Render::Linux),
        (TUI.to_string(), Render::Tui),
        (SITE.to_string(), Render::Site),
        (ADMIN.to_string(), Render::Admin),
        (ACCENT_COLORSET.to_string(), Render::AccentColorset),
        (PICKER.to_string(), Render::Picker),
    ];
    targets.extend(
        PREVIEW_FILES
            .iter()
            .map(|path| (path.to_string(), Render::Preview)),
    );
    targets.extend(
        ANDROID_XML
            .iter()
            .map(|(path, side)| (path.to_string(), Render::AndroidXml(side))),
    );
    targets.extend(
        theme_color_targets(tree)?
            .into_iter()
            .map(|path| (path, Render::ThemeColor)),
    );
    Ok(targets)
}

fn rendered(tree: &Tree) -> Result<Vec<(String, String, String)>, String> {
    let colors = load(tree)?;
    let mut out = Vec::new();
    for (relative, kind) in targets(tree)? {
        let current = read_text(&tree.path(&relative))?;
        let wanted = render(&kind, &relative, &current, &colors)?;
        out.push((relative, current, wanted));
    }
    Ok(out)
}

pub fn run(tree: &Tree, raw: &[String]) -> Outcome {
    let parsed = match args::parse(GATE, raw, &[], &["--check"]) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    let check = parsed.flag("--check");
    let files = match rendered(tree) {
        Ok(files) => files,
        Err(why) => return Outcome::refuse(vec![format!("{GATE}: {why}")]),
    };
    let stale: Vec<&str> = files
        .iter()
        .filter(|(_, current, wanted)| current != wanted)
        .map(|(relative, _, _)| relative.as_str())
        .collect();
    if check {
        if stale.is_empty() {
            return Outcome::pass(Vec::new());
        }
        return Outcome::refuse(vec![format!(
            "{GATE}: these files do not match design/tokens.json: {}. Run: xtask {GATE}",
            stale.join(", ")
        )]);
    }
    for (relative, current, wanted) in &files {
        if current != wanted {
            if let Err(error) = std::fs::write(tree.path(relative), wanted) {
                return Outcome::refuse(vec![format!(
                    "{GATE}: {relative} cannot be written: {error}. Check its permissions, then run it again."
                )]);
            }
        }
    }
    Outcome::pass(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real() -> Tree {
        Tree::at(crate::tree::repo_root())
    }

    #[test]
    fn the_committed_files_match_the_tokens() {
        let files = rendered(&real()).expect("the real tree renders");
        let stale: Vec<&String> = files
            .iter()
            .filter(|(_, current, wanted)| current != wanted)
            .map(|(relative, _, _)| relative)
            .collect();
        assert!(stale.is_empty(), "{stale:?}");
    }

    #[test]
    fn contrast_follows_wcag() {
        assert!((ratio("#000000", "#FFFFFF") - 21.0).abs() < 1e-9);
        let colors = colors_in(r##"{"colors": {"a": {"light": "#777777", "dark": "#000000"}, "b": {"light": "#FFFFFF", "dark": "#FFFFFF"}}}"##).expect("colors");
        let floor: Vec<Value> =
            serde_json::from_str(r#"[{"text": "a", "on": ["b"], "minimum": 4.5}]"#).expect("rules");
        let refusal = check_contrast(&colors, &floor).expect_err("grey on white is under 4.5");
        assert!(
            refusal.contains("a on b (light) is 4.48:1, under the 4.5:1 floor"),
            "{refusal}"
        );
        assert!(check_contrast(&colors, &[]).is_err());
    }

    #[test]
    fn a_replacement_needs_exactly_one_match() {
        let twice = replace_once("x\nx\n", "^x$", &fixed("y".to_string()), "f");
        assert_eq!(
            twice.expect_err("two matches"),
            "f: expected one match for '^x$', found 2"
        );
        assert_eq!(
            replace_once("x\nz\n", "^x$", &fixed("y".to_string()), "f").expect("one"),
            "y\nz\n"
        );
    }
}
