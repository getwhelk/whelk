use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::ledger_prose::{self, ProseHit};
use super::text::{fancy, files_under, hit, plain, read_text, relative, Fancy};
use super::tracked_sources::tracked;
use super::Outcome;
use crate::tree::Tree;

const TOKEN_FILES: [&str; 6] = [
    "account/src/tokens.rs",
    "Whelk/Support/WhelkTheme.swift",
    "Whelk/Support/LedgerLabels.swift",
    "android/app/src/main/kotlin/app/whelk/ui/theme/Ledger.kt",
    "linux/src/theme.rs",
    "whelk-tui/src/theme.rs",
];

const ALLOWED: [&str; 7] = [
    "whelk-server/src/oauth/picker.rs",
    "Whelk/Views/PartnerGrantView.swift",
    "android/app/src/main/kotlin/app/whelk/ui/ApprovePartnerScreen.kt",
    "linux/src/approve_partner_view.rs",
    "Whelk/Views/ShareRosterView.swift",
    "Whelk/Views/CodeScannerView.swift",
    "Whelk/Views/CameraCaptureView.swift",
];

const CSS_TOKEN_SOURCE: &str = "site/whelk.css";
const CSS_FILES: [&str; 1] = ["whelk-server/src/admin.css"];
const PRESENTATION_SCOPE: &str = "Whelk/";
const ACCOUNT_LOCAL_TOKEN: &str = "--problem";
const ACCOUNT_TOKEN_FILE: &str = "account/src/tokens.rs";

static SWIFT_COLOR: LazyLock<Fancy> = LazyLock::new(|| {
    fancy(concat!(
        r"(?<![A-Za-z.])Color\.(black|white|gray|grey|red|green|blue|orange|yellow|pink|purple|teal|indigo|mint|brown|cyan)\b",
        r"|(?<![A-Za-z.])(?:CG|UI|NS)?Color\(\s*(red|hue|white)\s*:",
        r"|#colorLiteral",
        r"|\b(UI|NS)Color\.(black|white|gray|red|green|blue|orange|yellow|system[A-Z][A-Za-z]*)\b",
        r"|foregroundStyle\(\s*\.(black|white|gray|red|green|blue|orange|yellow|pink|purple)\s*\)",
        r"|\.fill\(\s*\.(black|white|gray|red|green|blue|orange|yellow)\s*\)",
        r"|\.tint\(\s*\.(black|white|gray|red|green|blue|orange|yellow)\s*\)",
        r"|\.background\(\s*\.(black|white|gray|grey|red|green|blue|orange|yellow|pink|purple|teal|indigo|mint|brown|cyan)\b",
        r"|(?<![A-Za-z.])Color\(\s*\.[A-Za-z]*[Ss]ystem[A-Za-z]*\b",
        r"|(?<![A-Za-z.])Color\(\s*(nsColor|uiColor)\s*:",
        r"|\.backgroundColor\s*=\s*\.(black|white|gray|grey|red|green|blue|orange|yellow)\b",
    ))
});

static KOTLIN_COLOR: LazyLock<Fancy> = LazyLock::new(|| {
    fancy(concat!(
        r"(?<![A-Za-z.])Color\.(Black|White|Gray|Grey|Red|Green|Blue|Yellow|Cyan|Magenta)\b",
        r"|(?<![A-Za-z.])Color\(\s*0x[0-9A-Fa-f]{6,8}\b",
        r"|MaterialTheme\.colorScheme\.",
    ))
});

static RUST_COLOR: LazyLock<Fancy> = LazyLock::new(|| {
    fancy(concat!(
        r"(?<![A-Za-z])Color::(Black|White|Red|Green|Yellow|Blue|Magenta|Cyan|Gray|Grey",
        r"|DarkGray|DarkGrey|LightRed|LightGreen|LightYellow|LightBlue|LightMagenta",
        r"|LightCyan|Indexed)\b",
        r"|(?<![A-Za-z])Color::Rgb\s*\(",
        r"|(?<![A-Za-z])RGBA::new\s*\(",
        r"|(?<![A-Za-z])RGBA::parse\s*\(",
        r"|#[0-9A-Fa-f]{3,8}\b",
        r"|\b(rgba?|hsla?)\s*\(",
        r"|(?<![A-Za-z])set_source_rgba?\s*\(\s*[0-9]",
    ))
});

static COMMENT: LazyLock<Regex> = LazyLock::new(|| plain(r"^\s*(//|/\*|\*|#)"));
static SWIFT_PRESENTATION: LazyLock<Fancy> =
    LazyLock::new(|| fancy(r"(?<![A-Za-z])\.(sheet|popover|fullScreenCover|inspector)\s*\("));
static ACCOUNT_HEX: LazyLock<Regex> = LazyLock::new(|| plain(r"#[0-9a-fA-F]{3,8}\b"));
static TOKEN_DECLARATION: LazyLock<Regex> = LazyLock::new(|| plain(r"^\s*--[a-z0-9-]+\s*:"));

const TINTED_ADVICE: [&str; 3] = [
    "  Body text is never tinted (AGENTS.md, Design identity: Ledger).",
    "  Prose is `foreground` in both appearances. `secondary` is metadata",
    "  only: a model id, a host, a token count, a timestamp, a short label.",
];

const COLOR_ADVICE: [&str; 3] = [
    "  Tokens are the only source of color (AGENTS.md, Design identity: Ledger).",
    "  Use WhelkColor / WhelkTheme.colors. If this is occlusion over content",
    "  the app does not control, add the file to ALLOWED with the reason.",
];

const PRESENTATION_ADVICE: [&str; 4] = [
    "  A sheet does not inherit the toggle style of the window, so a toggle in it",
    "  draws in system green (WHK-1514). Use .ledgerSheet from LedgerLabels.swift.",
    "  For a popover, a full-screen cover or an inspector, add a ledger wrapper",
    "  there that applies .toggleStyle(.ledger) to the content.",
];

pub fn run(tree: &Tree, _: &[String]) -> Outcome {
    match report(tree) {
        Ok(outcome) => outcome,
        Err(problem) => Outcome::fail(vec![format!("::error::lint-ledger: {problem}")]),
    }
}

fn findings_in(relative: &str, text: &str, pattern: &Fancy) -> Vec<String> {
    if TOKEN_FILES.contains(&relative) || ALLOWED.contains(&relative) {
        return Vec::new();
    }
    text.split('\n')
        .enumerate()
        .filter(|(_, line)| !COMMENT.is_match(line) && hit(pattern, line))
        .map(|(index, line)| format!("{relative}:{}: {}", index + 1, line.trim()))
        .collect()
}

fn presentation_findings_in(relative: &str, text: &str) -> Vec<String> {
    if !relative.starts_with(PRESENTATION_SCOPE) || TOKEN_FILES.contains(&relative) {
        return Vec::new();
    }
    findings_in(relative, text, &SWIFT_PRESENTATION)
}

fn account_line_fires(line: &str) -> bool {
    !COMMENT.is_match(line) && ACCOUNT_HEX.is_match(line) && !line.contains(ACCOUNT_LOCAL_TOKEN)
}

fn account_findings(root: &Path) -> Result<Vec<String>, String> {
    let mut findings = Vec::new();
    for path in files_under(&root.join("account/src"), &|name| name.ends_with(".rs")) {
        let relative = relative(root, &path);
        if relative == ACCOUNT_TOKEN_FILE {
            continue;
        }
        for (index, line) in read_text(&path)?.split('\n').enumerate() {
            if account_line_fires(line) {
                findings.push(format!("{relative}:{}: {}", index + 1, line.trim()));
            }
        }
    }
    Ok(findings)
}

fn css_line_fires(line: &str, known: &[String]) -> bool {
    let declares_token = TOKEN_DECLARATION.is_match(line);
    ACCOUNT_HEX
        .find_iter(line)
        .any(|found| !(declares_token && known.contains(&found.as_str().to_lowercase())))
}

fn css_findings(root: &Path) -> Result<Vec<String>, String> {
    let source = root.join(CSS_TOKEN_SOURCE);
    if !source.is_file() {
        return Ok(Vec::new());
    }
    let tokens = read_text(&source)?;
    let known: Vec<String> = ACCOUNT_HEX
        .find_iter(&tokens)
        .map(|found| found.as_str().to_lowercase())
        .collect();
    let mut findings = Vec::new();
    for relative in CSS_FILES {
        let path = root.join(relative);
        if !path.is_file() {
            continue;
        }
        for (index, line) in read_text(&path)?.split('\n').enumerate() {
            if css_line_fires(line, &known) {
                findings.push(format!("{relative}:{}: {}", index + 1, line.trim()));
            }
        }
    }
    Ok(findings)
}

fn color_findings(tree: &Tree) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    for (suffix, pattern) in [
        (".swift", &*SWIFT_COLOR),
        (".kt", &*KOTLIN_COLOR),
        (".rs", &*RUST_COLOR),
    ] {
        for relative in tracked(tree, suffix)? {
            problems.extend(findings_in(
                &relative,
                &read_text(&tree.path(&relative))?,
                pattern,
            ));
        }
    }
    problems.extend(account_findings(&tree.root)?);
    problems.extend(css_findings(&tree.root)?);
    Ok(problems)
}

fn presentation_findings(tree: &Tree) -> Result<Vec<String>, String> {
    let mut hits = Vec::new();
    for relative in tracked(tree, ".swift")? {
        hits.extend(presentation_findings_in(
            &relative,
            &read_text(&tree.path(&relative))?,
        ));
    }
    Ok(hits)
}

fn tinted_prose(tree: &Tree) -> Result<Vec<ProseHit>, String> {
    let catalog = ledger_prose::android_catalog(&tree.root)?;
    let mut hits = Vec::new();
    for relative in tracked(tree, ".swift")? {
        hits.extend(ledger_prose::swift_findings(
            &relative,
            &read_text(&tree.path(&relative))?,
        ));
    }
    for relative in tracked(tree, ".kt")? {
        hits.extend(ledger_prose::kotlin_findings(
            &relative,
            &read_text(&tree.path(&relative))?,
            &catalog,
        ));
    }
    Ok(hits)
}

fn section(lines: &mut Vec<String>, findings: &[String], advice: &[&str], summary: String) {
    lines.extend(findings.iter().map(|finding| format!("::error::{finding}")));
    if findings.is_empty() {
        return;
    }
    lines.push(String::new());
    lines.extend(advice.iter().map(|line| line.to_string()));
    lines.push(summary);
}

fn report(tree: &Tree) -> Result<Outcome, String> {
    let problems = color_findings(tree)?;
    let tinted: Vec<String> = tinted_prose(tree)?
        .into_iter()
        .map(|(relative, number, sentence)| {
            format!("{relative}:{number}: prose drawn in secondary: {sentence}")
        })
        .collect();
    let unstyled = presentation_findings(tree)?;
    let mut lines = Vec::new();
    section(
        &mut lines,
        &tinted,
        &TINTED_ADVICE,
        format!("==> {} sentence(s) drawn in secondary.", tinted.len()),
    );
    section(
        &mut lines,
        &problems,
        &COLOR_ADVICE,
        format!(
            "==> {} color(s) named outside the token layer.",
            problems.len()
        ),
    );
    section(
        &mut lines,
        &unstyled,
        &PRESENTATION_ADVICE,
        format!(
            "==> {} presentation(s) without the ledger toggle style.",
            unstyled.len()
        ),
    );
    if lines.is_empty() {
        return Ok(Outcome::pass(vec![
            "Ledger lint clean (no color outside the tokens, no prose in secondary, every sheet styled).".to_string(),
        ]));
    }
    Ok(Outcome::fail(lines))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrong_cases(
        kind: &str,
        path: &str,
        pattern: &Fancy,
        cases: &[(&str, &str, bool)],
    ) -> Vec<String> {
        cases
            .iter()
            .filter(|(_, line, fire)| findings_in(path, line, pattern).is_empty() == *fire)
            .map(|(label, _, fire)| format!("{kind}, {label}: expected fire={fire}"))
            .collect()
    }

    #[test]
    fn swift_color_cases() {
        let cases = [
            (
                "a named SwiftUI color",
                "        .foregroundStyle(Color.red)",
                true,
            ),
            (
                "a color shorthand",
                "        .foregroundStyle(.orange)",
                true,
            ),
            (
                "an RGB constructor",
                "        Rectangle().fill(Color(red: 1, green: 0, blue: 0))",
                true,
            ),
            (
                "a system semantic color",
                "        let tint = UIColor.systemGreen",
                true,
            ),
            (
                "a token",
                "        .foregroundStyle(WhelkColor.accent)",
                false,
            ),
            (
                "a token that ends in a color word",
                "        .foregroundStyle(WhelkColor.secondary)",
                false,
            ),
            (
                "a comment naming the rule",
                "        // never Color.red, always a token",
                false,
            ),
            (
                "an opacity on a token",
                "        WhelkColor.foreground.opacity(0.75)",
                false,
            ),
            (
                "a background shorthand literal",
                "        .background(.white)",
                true,
            ),
            (
                "a background shorthand scrim",
                "        .background(.black.opacity(0.5), in: RoundedRectangle(cornerRadius: 4))",
                true,
            ),
            (
                "a clear background is not a color",
                "        .background(.clear)",
                false,
            ),
            (
                "a token background",
                "        .background(WhelkColor.surface)",
                false,
            ),
            (
                "a system grouped color",
                "        Color(.systemGroupedBackground)",
                true,
            ),
            (
                "an nsColor bridge",
                "        Color(nsColor: .windowBackgroundColor)",
                true,
            ),
            (
                "a UIKit background assignment",
                "        view.backgroundColor = .black",
                true,
            ),
            (
                "a cleared UIKit background",
                "        webView.scrollView.backgroundColor = .clear",
                false,
            ),
        ];
        let wrong = wrong_cases("swift", "Whelk/Views/Anything.swift", &SWIFT_COLOR, &cases);
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn kotlin_color_cases() {
        let cases = [
            ("a named Compose color", "        color = Color.Red,", true),
            (
                "a raw hex color",
                "        val tint = Color(0xFF7A5C26)",
                true,
            ),
            (
                "Material's scheme",
                "        color = MaterialTheme.colorScheme.primary,",
                true,
            ),
            (
                "a token",
                "        color = WhelkTheme.colors.accent,",
                false,
            ),
            (
                "a token that ends in a color word",
                "        color = WhelkTheme.colors.foreground,",
                false,
            ),
        ];
        let path = "android/app/src/main/kotlin/app/whelk/ui/Anything.kt";
        let wrong = wrong_cases("kotlin", path, &KOTLIN_COLOR, &cases);
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn rust_color_cases() {
        let cases = [
            (
                "a ratatui ANSI constant",
                "        let c = Color::Red;",
                true,
            ),
            (
                "a ratatui literal",
                "        let c = Color::Rgb(0x11, 0x22, 0x33);",
                true,
            ),
            (
                "a GTK parse",
                "        let c = RGBA::parse(\"#FF0000\");",
                true,
            ),
            (
                "a GTK constructor",
                "        let c = RGBA::new(1.0, 0.0, 0.0, 1.0);",
                true,
            ),
            (
                "a path-qualified GTK constructor",
                "        let c = gtk4::gdk::RGBA::new(0.66, 0.58, 0.20, 1.0);",
                true,
            ),
            (
                "a path-qualified GTK parse",
                "        let c = gtk4::gdk::RGBA::parse(\"#A88432\");",
                true,
            ),
            (
                "a path-qualified ratatui literal",
                "        let c = ratatui::style::Color::Rgb(0x11, 0x22, 0x33);",
                true,
            ),
            (
                "a path-qualified ratatui constant",
                "        let c = ratatui::style::Color::Red;",
                true,
            ),
            ("a short hex", "        let css = \"color: #abc;\";", true),
            (
                "a hex with alpha",
                "        let css = \"color: #A88432FF;\";",
                true,
            ),
            (
                "a functional color",
                "        let css = \"color: rgba(1, 2, 3, 0.5);\";",
                true,
            ),
            (
                "a foreign type ending in Color",
                "        let c = MyColor::Red;",
                false,
            ),
            ("another one", "        let c = AccentColor::Blue;", false),
            (
                "a bare hex in a stylesheet string",
                "        let hex = \"#A88432\";",
                true,
            ),
            (
                "the absence of a color",
                "        let c = Color::Reset;",
                false,
            ),
            ("a token", "        let c = ledger.foreground;", false),
            ("a plain number", "        let n = 0x11;", false),
            (
                "a cairo setter with a literal",
                "        cr.set_source_rgb(1.0, 1.0, 1.0);",
                true,
            ),
            (
                "a cairo setter reading a token",
                "        cairo.set_source_rgba(f64::from(accent.red()), 0.0, 0.0, 1.0);",
                false,
            ),
        ];
        let wrong = wrong_cases("rust", "linux/src/anything.rs", &RUST_COLOR, &cases);
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn the_rust_token_files_may_name_colors() {
        for token_file in ["linux/src/theme.rs", "whelk-tui/src/theme.rs"] {
            assert!(
                findings_in(token_file, "        let a = \"#A88432\";", &RUST_COLOR).is_empty(),
                "{token_file} must be allowed to name colors"
            );
        }
    }

    #[test]
    fn the_swift_token_file_may_name_a_color() {
        assert!(
            findings_in(
                "Whelk/Support/WhelkTheme.swift",
                "let accent = Color(red: 1)",
                &SWIFT_COLOR
            )
            .is_empty(),
            "the token file must be allowed to name colors"
        );
    }

    #[test]
    fn presentation_cases() {
        let cases = [
            (
                "a raw sheet",
                "Whelk/Views/A.swift",
                "    .sheet(isPresented: $show) {",
                true,
            ),
            (
                "a raw sheet with an item",
                "Whelk/Views/A.swift",
                "    .sheet(item: $item) { item in",
                true,
            ),
            (
                "a raw popover",
                "Whelk/Views/A.swift",
                "    .popover(isPresented: $show) {",
                true,
            ),
            (
                "a raw full-screen cover",
                "Whelk/Views/A.swift",
                "    .fullScreenCover(item: $x) {",
                true,
            ),
            (
                "a raw inspector",
                "Whelk/Views/A.swift",
                "    .inspector(isPresented: $show) {",
                true,
            ),
            (
                "the ledger sheet",
                "Whelk/Views/A.swift",
                "    .ledgerSheet(isPresented: $show) {",
                false,
            ),
            (
                "the wrapper itself",
                "Whelk/Support/LedgerLabels.swift",
                "    sheet(isPresented: x) {",
                false,
            ),
            (
                "a sheet outside the app",
                "WhelkKit/Sources/WhelkKit/A.swift",
                "    .sheet(isPresented: $s) {",
                false,
            ),
            (
                "a comment",
                "Whelk/Views/A.swift",
                "    // never .sheet(isPresented:)",
                false,
            ),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter(|(_, path, line, fire)| {
                presentation_findings_in(path, line).is_empty() == *fire
            })
            .map(|(label, _, _, fire)| format!("presentation, {label}: expected fire={fire}"))
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn account_line_cases() {
        let cases = [
            ("a hand-written color", "    color: #ff0000;", true),
            (
                "a hex in a style string",
                "  const s = `background:#0b0e0d`;",
                true,
            ),
            (
                "the --problem token",
                "  :root { --problem: #c97a66; }",
                false,
            ),
            (
                "the paper --problem token",
                "  [data-theme=\"paper\"] { --problem: #8c3a2e; }",
                false,
            ),
            (
                "a hex in a comment",
                " * the dark gold `#b9924f` on `#f2efe6`",
                false,
            ),
            ("a var() reference", "    color: var(--accent);", false),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter(|(_, line, fire)| account_line_fires(line) != *fire)
            .map(|(label, _, fire)| format!("account, {label}: expected fire={fire}"))
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn account_plumbing_reads_a_real_file_at_the_right_line_and_skips_the_token_file() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let account = dir.path().join("account/src");
        std::fs::create_dir_all(&account).expect("the account directory");
        std::fs::write(
            account.join("_ledger_selftest.rs"),
            "const a = 1;\n.x { color: #ff0000; }\n",
        )
        .expect("the file");
        std::fs::write(
            account.join("tokens.rs"),
            "pub const PAPER: &str = \"#fbf7f0\";\n",
        )
        .expect("the token file");
        let found = account_findings(dir.path()).expect("the files read");
        let named: Vec<&String> = found
            .iter()
            .filter(|it| it.contains("_ledger_selftest.rs"))
            .collect();
        assert!(
            named.len() == 1 && named[0].contains(":2:"),
            "account plumbing: expected one finding on line 2, got {named:?}"
        );
        assert!(
            !found.iter().any(|it| it.contains(ACCOUNT_TOKEN_FILE)),
            "account plumbing: the generated token file was read"
        );
    }

    #[test]
    fn css_allows_only_a_known_hex_in_a_token_declaration() {
        let known = vec!["#17726b".to_string()];
        assert!(!css_line_fires("  --accent: #17726B;", &known));
        assert!(css_line_fires("  --accent: #123456;", &known));
        assert!(css_line_fires("  color: #17726b;", &known));
    }
}
