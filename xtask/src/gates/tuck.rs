use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde_json::json;

use super::args;
use super::pyformat::{py_g, py_json, DEFAULT_JSON};
use super::text::{plain, py_strip, read_text};
use super::tokens::{read_colors, Colors};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "build-tuck";
pub const SOURCE: &str = "brand/tuck-source.svg";
pub const ROLES: [(&str, &str); 5] = [
    ("outline", "foreground"),
    ("crab", "work"),
    ("body", "surface"),
    ("shade", "hairline"),
    ("paper", "background"),
];
pub const APPEARANCES: [&str; 2] = ["light", "dark"];
const LABEL: &str = "Tuck, a hermit crab in a whelk";
const HOME: &str = "site/index.html";
const APPLE: &str = "Whelk/Assets.xcassets/Tuck.imageset";
const ANDROID: &str = "android/app/src/main/res";
const TERMINAL: &str = "whelk-tui/src/tuck.txt";
const TERMINAL_COLUMNS: usize = 40;
const LETTERS: [(&str, &str); 5] = [
    ("outline", "o"),
    ("crab", "c"),
    ("body", "b"),
    ("shade", "s"),
    ("paper", "p"),
];

static CLASS: LazyLock<Regex> = LazyLock::new(|| plain(r#"class="([^"]+)""#));
static INLINE: LazyLock<Regex> = LazyLock::new(|| plain(r#"(?s)<svg class="tuck".*?</svg>"#));
static OPENING: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"^<svg xmlns="[^"]+" (viewBox="[^"]+") role="img">"#));
static SHAPE: LazyLock<Regex> = LazyLock::new(|| {
    plain(r#"<path class="([a-z]+)"(?: transform="scale\(([0-9.]+)\)")? d="([^"]+)"/>"#)
});
static PATH_TOKEN: LazyLock<Regex> = LazyLock::new(|| plain(r"[MCLZ]|-?[0-9]*\.?[0-9]+"));
static VIEWBOX: LazyLock<Regex> = LazyLock::new(|| plain(r#"viewBox="([-0-9. ]+)""#));

pub fn role_token(role: &str) -> Option<&'static str> {
    ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, token)| *token)
}

fn role_names() -> String {
    ROLES
        .iter()
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn render(source: &str, colors: &Colors, appearance: &str) -> Result<String, String> {
    let found: BTreeSet<&str> = CLASS
        .captures_iter(source)
        .map(|caps| caps.get(1).map_or("", |m| m.as_str()))
        .collect();
    if let Some(unknown) = found.iter().find(|role| role_token(role).is_none()) {
        return Err(format!(
            "brand/tuck-source.svg uses the role {unknown}, which has no token. Use one of {}, or add the role to ROLES in xtask/src/gates/tuck.rs with the token it takes.",
            role_names()
        ));
    }
    let mut failure = None;
    let text = CLASS.replace_all(source, |caps: &Captures| {
        let token = role_token(&caps[1]).expect("every role was checked");
        match colors.get(token, appearance) {
            Ok(value) => format!("fill=\"{value}\""),
            Err(problem) => {
                failure = Some(problem);
                String::new()
            }
        }
    });
    if let Some(problem) = failure {
        return Err(problem);
    }
    Ok(text.replacen(
        "role=\"img\">",
        &format!("role=\"img\" aria-label=\"{LABEL}\">"),
        1,
    ))
}

fn inline(source: &str) -> Result<String, String> {
    let opening = OPENING.captures(source).ok_or_else(|| {
        "brand/tuck-source.svg must open with <svg xmlns=... viewBox=... role=\"img\">.".to_string()
    })?;
    let end = opening.get(0).expect("a whole match").end();
    let body = py_strip(&source[end..]);
    Ok(format!(
        "<svg class=\"tuck\" {} role=\"img\" aria-label=\"{LABEL}\">\n{body}",
        &opening[1]
    ))
}

pub fn homepage(page: &str, source: &str) -> Result<String, String> {
    if INLINE.find_iter(page).count() != 1 {
        return Err(
            "site/index.html must hold exactly one <svg class=\"tuck\">, which this script fills."
                .to_string(),
        );
    }
    let figure = inline(source)?;
    Ok(INLINE.replace(page, regex::NoExpand(&figure)).into_owned())
}

pub fn apple_contents() -> String {
    let contents = json!({
        "images": [
            {"filename": "tuck-light.svg", "idiom": "universal"},
            {
                "appearances": [{"appearance": "luminosity", "value": "dark"}],
                "filename": "tuck-dark.svg",
                "idiom": "universal",
            },
        ],
        "info": {"author": "xcode", "version": 1},
        "properties": {"preserves-vector-representation": true},
    });
    py_json(&contents, &DEFAULT_JSON) + "\n"
}

fn py_float(text: &str) -> Result<f64, String> {
    text.trim().parse::<f64>().map_err(|_| {
        format!("{text} is not a number. Write each number in the Tuck sources as a decimal.")
    })
}

pub fn viewbox(source: &str) -> Result<[f64; 4], String> {
    let found = VIEWBOX.captures(source).ok_or_else(|| {
        "brand/tuck-source.svg must carry a viewBox, which every platform's form is drawn in."
            .to_string()
    })?;
    let values: Vec<f64> = found[1]
        .split_whitespace()
        .map(py_float)
        .collect::<Result<_, _>>()?;
    values.try_into().map_err(|_| {
        "brand/tuck-source.svg has a viewBox without four numbers. Write it as viewBox=\"x y width height\"."
            .to_string()
    })
}

pub fn shapes(source: &str) -> Result<Vec<(String, f64, String)>, String> {
    let mut found = Vec::new();
    for caps in SHAPE.captures_iter(source) {
        let scale = match caps.get(2).map(|m| m.as_str()).filter(|s| !s.is_empty()) {
            Some(scale) => py_float(scale)?,
            None => 1.0,
        };
        found.push((caps[1].to_string(), scale, caps[3].to_string()));
    }
    if found.len() != source.matches("<path").count() {
        return Err("brand/tuck-source.svg holds a path that is not <path class=\"role\" transform=\"scale(n)\" d=\"...\"/>. Write every path in that one form, so each platform's form draws it.".to_string());
    }
    Ok(found)
}

fn unknown_role(role: &str) -> String {
    format!(
        "brand/tuck-source.svg uses the role {role}, which has no token. Use one of {}, or add the role to ROLES in xtask/src/gates/tuck.rs with the token it takes.",
        role_names()
    )
}

pub fn vector_drawable(source: &str, colors: &Colors, appearance: &str) -> Result<String, String> {
    let [x, y, width, height] = viewbox(source)?;
    let mut paths = Vec::new();
    for (role, scale, d) in shapes(source)? {
        let token = role_token(&role).ok_or_else(|| unknown_role(&role))?;
        paths.push(format!(
            "    <group android:translateX=\"{}\" android:translateY=\"{}\" android:scaleX=\"{}\" android:scaleY=\"{}\">\n        <path android:fillColor=\"{}\" android:pathData=\"{d}\" />\n    </group>",
            py_g(-x),
            py_g(-y),
            py_g(scale),
            py_g(scale),
            colors.get(token, appearance)?
        ));
    }
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"\n    android:width=\"{}dp\"\n    android:height=\"{}dp\"\n    android:viewportWidth=\"{}\"\n    android:viewportHeight=\"{}\">\n{}\n</vector>\n",
        py_g(width / 4.0),
        py_g(height / 4.0),
        py_g(width),
        py_g(height),
        paths.join("\n")
    ))
}

type Edge = (f64, f64, f64, f64);

fn edges(d: &str, scale: f64) -> Result<Vec<Edge>, String> {
    let tokens: Vec<&str> = PATH_TOKEN.find_iter(d).map(|m| m.as_str()).collect();
    let broken = || {
        format!("brand/tuck-source.svg has a path that ends in the middle of a command: {d}. Write each M, L and C with all of its points.")
    };
    let mut rings: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut index = 0;
    let mut command = "M";
    let take = |index: &mut usize| -> Result<(f64, f64), String> {
        *index += 2;
        let x = tokens.get(*index - 2).ok_or_else(broken)?;
        let y = tokens.get(*index - 1).ok_or_else(broken)?;
        Ok((py_float(x)? * scale, py_float(y)? * scale))
    };
    while index < tokens.len() {
        if "MCLZ".contains(tokens[index]) {
            command = tokens[index];
            index += 1;
            if command == "Z" {
                rings.push(std::mem::take(&mut points));
                continue;
            }
        }
        if command == "M" {
            if !points.is_empty() {
                rings.push(std::mem::take(&mut points));
            }
            points = vec![take(&mut index)?];
            command = "L";
        } else if command == "L" {
            points.push(take(&mut index)?);
        } else {
            let start = *points.last().ok_or_else(broken)?;
            let one = take(&mut index)?;
            let two = take(&mut index)?;
            let end = take(&mut index)?;
            for step in 1..7 {
                let t = f64::from(step) / 6.0;
                let u = 1.0 - f64::from(step) / 6.0;
                let curve = |a: f64, b: f64, c: f64, e: f64| {
                    u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * e
                };
                points.push((
                    curve(start.0, one.0, two.0, end.0),
                    curve(start.1, one.1, two.1, end.1),
                ));
            }
        }
    }
    rings.push(points);
    let mut lines = Vec::new();
    for ring in rings.iter().filter(|ring| !ring.is_empty()) {
        for (index, &(x0, y0)) in ring.iter().enumerate() {
            let (x1, y1) = ring[(index + 1) % ring.len()];
            if y0 != y1 {
                lines.push((x0, y0, x1, y1));
            }
        }
    }
    Ok(lines)
}

fn crossings(lines: &[Edge], y: f64) -> Vec<(f64, i32)> {
    let mut found: Vec<(f64, i32)> = lines
        .iter()
        .filter(|(_, y0, _, y1)| (*y0 <= y && y < *y1) || (*y1 <= y && y < *y0))
        .map(|(x0, y0, x1, y1)| {
            (
                x0 + (y - y0) * (x1 - x0) / (y1 - y0),
                if y1 > y0 { 1 } else { -1 },
            )
        })
        .collect();
    found.sort_by(|left, right| left.partial_cmp(right).expect("no NaN in a figure"));
    found
}

fn covers(row: &[(f64, i32)], x: f64) -> bool {
    let mut winding = 0;
    for (at, direction) in row {
        if *at > x {
            break;
        }
        winding += direction;
    }
    winding != 0
}

fn letter(role: &str) -> &'static str {
    LETTERS
        .iter()
        .find(|(name, _)| *name == role)
        .map_or(".", |(_, letter)| *letter)
}

fn cell(tally: &[(Option<&str>, usize)]) -> &'static str {
    let samples: usize = tally.iter().map(|(_, count)| count).sum();
    let count_of = |role: &str| {
        tally
            .iter()
            .find(|(name, _)| *name == Some(role))
            .map_or(0, |(_, count)| *count)
    };
    if count_of("outline") * 3 >= samples {
        return letter("outline");
    }
    let filled: Vec<(&str, usize)> = tally
        .iter()
        .filter_map(|(role, count)| role.filter(|r| !r.is_empty()).map(|r| (r, *count)))
        .collect();
    if filled.iter().map(|(_, count)| count).sum::<usize>() * 2 < samples {
        return ".";
    }
    let best = filled
        .iter()
        .max_by(|left, right| (left.1, left.0).cmp(&(right.1, right.0)))
        .expect("a filled cell has a role");
    letter(best.0)
}

pub fn text_art(source: &str, columns: usize, samples: usize) -> Result<String, String> {
    let [left, top, width, height] = viewbox(source)?;
    let mut figure = Vec::new();
    for (role, scale, d) in shapes(source)? {
        figure.push((role, edges(&d, scale)?));
    }
    let size = width / columns as f64;
    let rows = ((columns as f64 * height / width / 2.0).round_ties_even() * 2.0) as usize;
    let mut lines = Vec::new();
    for row in 0..rows {
        let mut tallies: Vec<Vec<(Option<&str>, usize)>> = vec![Vec::new(); columns];
        for sy in 0..samples {
            let y = top + (row as f64 + (sy as f64 + 0.5) / samples as f64) * size;
            let spans: Vec<(&str, Vec<(f64, i32)>)> = figure
                .iter()
                .map(|(role, lines)| (role.as_str(), crossings(lines, y)))
                .collect();
            for (column, tally) in tallies.iter_mut().enumerate() {
                for sx in 0..samples {
                    let x = left + (column as f64 + (sx as f64 + 0.5) / samples as f64) * size;
                    let mut hit = None;
                    for (role, span) in &spans {
                        if !span.is_empty() && covers(span, x) {
                            hit = Some(*role);
                        }
                    }
                    match tally.iter_mut().find(|(name, _)| *name == hit) {
                        Some(entry) => entry.1 += 1,
                        None => tally.push((hit, 1)),
                    }
                }
            }
        }
        lines.push(tallies.iter().map(|tally| cell(tally)).collect::<String>());
    }
    Ok(lines.join("\n") + "\n")
}

fn built(tree: &Tree) -> Result<Vec<(String, String)>, String> {
    let colors = read_colors(tree)?;
    let source = read_text(&tree.path(SOURCE))?;
    let light = render(&source, &colors, "light")?;
    let dark = render(&source, &colors, "dark")?;
    Ok(vec![
        ("brand/tuck-light.svg".to_string(), light.clone()),
        ("brand/tuck-dark.svg".to_string(), dark.clone()),
        (
            HOME.to_string(),
            homepage(&read_text(&tree.path(HOME))?, &source)?,
        ),
        (format!("{APPLE}/Contents.json"), apple_contents()),
        (format!("{APPLE}/tuck-light.svg"), light),
        (format!("{APPLE}/tuck-dark.svg"), dark),
        (
            format!("{ANDROID}/drawable/tuck.xml"),
            vector_drawable(&source, &colors, "light")?,
        ),
        (
            format!("{ANDROID}/drawable-night/tuck.xml"),
            vector_drawable(&source, &colors, "dark")?,
        ),
        (
            TERMINAL.to_string(),
            text_art(&source, TERMINAL_COLUMNS, 3)?,
        ),
    ])
}

pub fn stale(tree: &Tree, files: &[(String, String)]) -> Vec<String> {
    files
        .iter()
        .filter(|(relative, text)| {
            read_text(&tree.path(relative)).ok().as_deref() != Some(text.as_str())
        })
        .map(|(relative, _)| relative.clone())
        .collect()
}

pub fn write_all(tree: &Tree, files: &[(String, String)]) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    for (relative, text) in files {
        let path = tree.path(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                format!(
                    "{} cannot be made: {error}. Check its permissions, then run it again.",
                    parent.display()
                )
            })?;
        }
        std::fs::write(&path, text).map_err(|error| {
            format!(
                "{relative} cannot be written: {error}. Check its permissions, then run it again."
            )
        })?;
        lines.push(format!("  {relative}"));
    }
    Ok(lines)
}

pub fn run(tree: &Tree, raw: &[String]) -> Outcome {
    if let Err(problem) = args::plain_run(GATE, raw) {
        return Outcome::usage(problem);
    }
    let parsed = match args::parse(GATE, raw, &[], &["--check"]) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    let files = match built(tree) {
        Ok(files) => files,
        Err(problem) => return Outcome::refuse(vec![problem]),
    };
    if parsed.flag("--check") {
        let stale = stale(tree, &files);
        let lines: Vec<String> = stale
            .iter()
            .map(|relative| format!("::error::{relative} is not what xtask {GATE} writes from brand/tuck-source.svg and design/tokens.json. Run xtask {GATE} and commit."))
            .collect();
        return if lines.is_empty() {
            Outcome::pass(lines)
        } else {
            Outcome::fail(lines)
        };
    }
    match write_all(tree, &files) {
        Ok(lines) => Outcome::pass(lines),
        Err(problem) => Outcome::refuse(vec![problem]),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::gates::tokens::colors_in;

    pub fn sample_colors(tokens: &[&str], dark: Option<&str>) -> Colors {
        let pairs: Vec<String> = tokens
            .iter()
            .enumerate()
            .map(|(index, token)| {
                let dark = dark.map_or_else(|| format!("#{:06x}", index + 16), str::to_string);
                format!("\"{token}\": {{\"light\": \"#{index:06x}\", \"dark\": \"{dark}\"}}")
            })
            .collect();
        colors_in(&format!("{{\"colors\": {{{}}}}}", pairs.join(", "))).expect("colors")
    }

    fn colors() -> Colors {
        let tokens: Vec<&str> = ROLES.iter().map(|(_, token)| *token).collect();
        sample_colors(&tokens, None)
    }

    #[test]
    fn each_role_takes_its_token() {
        let colors = colors();
        let source = "<svg role=\"img\">\n<path class=\"crab\" d=\"M0 0\"/>\n<path class=\"outline\" d=\"M1 1\"/>\n</svg>\n";
        let light = render(source, &colors, "light").expect("renders");
        let dark = render(source, &colors, "dark").expect("renders");
        assert!(
            light.contains(colors.get("work", "light").unwrap())
                && dark.contains(colors.get("foreground", "dark").unwrap()),
            "each role takes its token's value for the appearance"
        );
        assert!(
            !light.contains("class="),
            "no role name is left in the output"
        );
        assert!(
            light.contains("aria-label"),
            "the output names the figure for a screen reader"
        );
        assert!(
            render("<path class=\"sand\" d=\"M0 0\"/>", &colors, "light").is_err(),
            "an unknown role is refused"
        );
    }

    #[test]
    fn the_home_page_figure_is_replaced_from_the_source() {
        let page = "<p>x</p>\n<svg class=\"tuck\" viewBox=\"0 0 1 1\" role=\"img\"><path d=\"old\"/></svg>\n<p>y</p>\n";
        let tuck = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 9 9\" role=\"img\">\n<path class=\"crab\" d=\"M0 0\"/>\n</svg>\n";
        let home = homepage(page, tuck).expect("one figure");
        assert!(
            home.contains("class=\"crab\"")
                && !home.contains("d=\"old\"")
                && home.contains("<p>y</p>"),
            "the home page's inline figure is replaced from the source and keeps its role classes"
        );
        assert!(
            home.contains("viewBox=\"0 0 9 9\"") && home.contains(LABEL),
            "and it carries the source's viewBox and the label"
        );
        assert_eq!(
            homepage(&home, tuck).expect("one figure"),
            home,
            "and writing it twice changes nothing"
        );
        assert!(
            homepage("<p>no figure</p>", tuck).is_err(),
            "a home page with no figure is refused"
        );
    }

    #[test]
    fn the_platform_forms_draw_the_source() {
        let colors = colors();
        let square = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"10 20 4 4\" role=\"img\">\n<path class=\"outline\" transform=\"scale(2)\" d=\"M5 10L7 10L7 12L5 12Z\"/>\n<path class=\"crab\" transform=\"scale(2)\" d=\"M6 11L7 11L7 12L6 12Z\"/>\n</svg>\n";
        assert_eq!(
            text_art(square, 4, 4).expect("draws"),
            "oooo\noooo\noocc\noocc\n",
            "the text art paints each role where the source draws it, a later path over an earlier one"
        );
        let drawable = vector_drawable(square, &colors, "dark").expect("draws");
        assert!(
            drawable.contains(colors.get("work", "dark").unwrap())
                && drawable.contains("android:translateX=\"-10\""),
            "the vector drawable takes the token for the appearance and moves the viewBox to its origin"
        );
        assert!(
            drawable.contains("android:scaleX=\"2\"")
                && drawable.contains("android:viewportWidth=\"4\""),
            "and it keeps the source's scale and its viewport"
        );
        assert!(
            shapes("<svg viewBox=\"0 0 1 1\"><path class=\"crab\" d=\"M0 0\"/><path d=\"M1 1\"/></svg>").is_err(),
            "a path the platform forms cannot read is refused"
        );
        assert!(
            apple_contents().contains("\"luminosity\"")
                && apple_contents().contains("preserves-vector-representation"),
            "the Apple image set picks the dark drawing by appearance and stays a vector"
        );
    }
}
