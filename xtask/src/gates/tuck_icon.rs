use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::json;

use super::args;
use super::pyformat::{py_g, py_json, DEFAULT_JSON};
use super::text::{plain, read_text, relative};
use super::tokens::{read_colors, Colors};
use super::tuck::{self, role_token, APPEARANCES};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "build-tuck-icon";
const SOURCE: &str = "brand/tuck-source.svg";
const CANVAS: f64 = 1024.0;
const SAFE_RADIUS: f64 = 430.0;
const FIT_RADIUS: f64 = 420.0;
const ANDROID_SAFE_RADIUS_DP: f64 = 33.0;
const OUTLINE_ROLE: &str = "outline";
const LAYER: &str = "tuck";
const APPLE_ICON: &str = "Whelk/Tuck.icon";
const APPLE_PREVIEW: &str = "Whelk/Assets.xcassets/TuckIcon.imageset";
const ANDROID_RES: &str = "android/app/src/main/res/drawable";

static NUMBER: LazyLock<Regex> = LazyLock::new(|| plain(r"-?[0-9]*\.?[0-9]+"));
static TOKEN: LazyLock<Regex> = LazyLock::new(|| plain(r"([MLCZ])|(-?[0-9]*\.?[0-9]+)"));

type Part = (String, String);

fn android_canvas() -> f64 {
    SAFE_RADIUS * 108.0 / ANDROID_SAFE_RADIUS_DP
}

fn numbers(d: &str) -> Vec<f64> {
    NUMBER
        .find_iter(d)
        .map(|m| m.as_str().parse::<f64>().unwrap_or(f64::NAN))
        .collect()
}

fn round2(value: f64) -> f64 {
    format!("{value:.2}").parse().unwrap_or(value)
}

fn fmt(value: f64) -> String {
    py_g(round2(value))
}

fn points(shapes: &[(String, f64, String)]) -> Vec<(f64, f64)> {
    let mut found = Vec::new();
    for (_, scale, d) in shapes {
        let values = numbers(d);
        for pair in values.chunks_exact(2) {
            found.push((pair[0] * scale, pair[1] * scale));
        }
    }
    found
}

fn transform_d(d: &str, scale: f64, center: (f64, f64), fit: f64) -> String {
    let middle = CANVAS / 2.0;
    let mut parts: Vec<String> = Vec::new();
    let mut pending: Option<f64> = None;
    for caps in TOKEN.captures_iter(d) {
        if let Some(command) = caps.get(1) {
            parts.push(command.as_str().to_string());
        } else if let Some(number) = caps.get(2) {
            let value = number.as_str().parse::<f64>().unwrap_or(0.0) * scale;
            match pending.take() {
                None => pending = Some(value),
                Some(x) => {
                    parts.push(fmt(middle + fit * (x - center.0)));
                    parts.push(fmt(middle + fit * (value - center.1)));
                }
            }
        }
    }
    parts.join(" ")
}

fn fit(shapes: &[(String, f64, String)]) -> Result<Vec<Part>, String> {
    let pts = points(shapes);
    if pts.is_empty() {
        return Err(format!(
            "{SOURCE} has no path points, so the icon generator cannot place the figure. Draw the figure with absolute M, L, C and Z commands."
        ));
    }
    let low_x = pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let high_x = pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let low_y = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let high_y = pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    let center = ((low_x + high_x) / 2.0, (low_y + high_y) / 2.0);
    let width = high_x - low_x;
    let height = high_y - low_y;
    let half_diagonal = 0.5 * (width * width + height * height).sqrt();
    if half_diagonal == 0.0 {
        return Err(format!(
            "{SOURCE} draws no area, so the icon generator cannot scale it."
        ));
    }
    let scale = FIT_RADIUS / half_diagonal;
    Ok(shapes
        .iter()
        .map(|(role, path_scale, d)| (role.clone(), transform_d(d, *path_scale, center, scale)))
        .collect())
}

fn outside_safe_area(parts: &[Part]) -> Vec<(f64, f64)> {
    let middle = CANVAS / 2.0;
    let mut outside = Vec::new();
    for (_, d) in parts {
        let values = numbers(d);
        for pair in values.chunks_exact(2) {
            if (pair[0] - middle).hypot(pair[1] - middle) > SAFE_RADIUS {
                outside.push((pair[0], pair[1]));
            }
        }
    }
    outside
}

fn color<'a>(colors: &'a Colors, role: &str, appearance: &str) -> Result<&'a str, String> {
    let token = role_token(role).ok_or_else(|| {
        format!("{SOURCE} uses the role {role}, which has no token. Add it to ROLES in xtask/src/gates/tuck.rs.")
    })?;
    colors.get(token, appearance)
}

fn apple_layer(parts: &[Part], colors: &Colors, appearance: &str) -> Result<String, String> {
    let size = py_g(CANVAS);
    let mut lines = vec![format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {size} {size}\" width=\"{size}\" height=\"{size}\">"
    )];
    for (role, d) in parts {
        lines.push(format!(
            "<path fill=\"{}\" d=\"{d}\"/>",
            color(colors, role, appearance)?
        ));
    }
    Ok(lines.join("\n") + "\n</svg>\n")
}

fn image_name(layer: &str, appearance: &str) -> String {
    if appearance == "light" {
        format!("{layer}.svg")
    } else {
        format!("{layer}-{appearance}.svg")
    }
}

fn extended_srgb(hex: &str) -> String {
    let channels: Vec<String> = [1, 3, 5]
        .iter()
        .map(|at| {
            let value = u32::from_str_radix(&hex[*at..*at + 2], 16).unwrap_or(0);
            format!("{:.5}", f64::from(value) / 255.0)
        })
        .collect();
    format!("extended-srgb:{},1.00000", channels.join(","))
}

fn apple_document(colors: &Colors) -> Result<String, String> {
    let group = json!({
        "layers": [
            {
                "image-name-specializations": [
                    {"value": image_name(LAYER, "light")},
                    {"appearance": "dark", "value": image_name(LAYER, "dark")},
                    {"appearance": "tinted", "value": image_name(LAYER, "dark")},
                ],
                "name": LAYER,
            }
        ],
        "shadow": {"kind": "neutral", "opacity": 0},
        "translucency": {"enabled": false, "value": 0},
    });
    let light = extended_srgb(colors.get("background", "light")?);
    let dark = extended_srgb(colors.get("background", "dark")?);
    let document = json!({
        "fill-specializations": [
            {"value": {"solid": light}},
            {"appearance": "dark", "value": {"solid": dark}},
            {"appearance": "tinted", "value": {"solid": dark}},
        ],
        "groups": [group],
        "supported-platforms": {"squares": "shared"},
    });
    Ok(py_json(&document, &DEFAULT_JSON) + "\n")
}

fn center(parts: &[Part]) -> (f64, f64) {
    let values: Vec<f64> = parts.iter().flat_map(|(_, d)| numbers(d)).collect();
    let xs = values.iter().step_by(2).copied();
    let ys = values.iter().skip(1).step_by(2).copied();
    let span = |axis: Vec<f64>| {
        let low = axis.iter().copied().fold(f64::INFINITY, f64::min);
        let high = axis.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (low + high) / 2.0
    };
    (span(xs.collect()), span(ys.collect()))
}

fn android_vector(
    parts: &[Part],
    fill: &dyn Fn(&str) -> Result<String, String>,
    middle: (f64, f64),
) -> Result<String, String> {
    let canvas = android_canvas();
    let mut lines = vec![
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>".to_string(),
        "<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"".to_string(),
        "    android:width=\"108dp\"".to_string(),
        "    android:height=\"108dp\"".to_string(),
        format!("    android:viewportWidth=\"{}\"", py_g(canvas)),
        format!("    android:viewportHeight=\"{}\">", py_g(canvas)),
        "    <group".to_string(),
        format!(
            "        android:translateX=\"{}\"",
            py_g(round2(canvas / 2.0 - middle.0))
        ),
        format!(
            "        android:translateY=\"{}\">",
            py_g(round2(canvas / 2.0 - middle.1))
        ),
    ];
    for (role, d) in parts {
        lines.push(format!(
            "        <path android:fillColor=\"{}\" android:pathData=\"{d}\" />",
            fill(role)?
        ));
    }
    lines.extend([
        "    </group>".to_string(),
        "</vector>".to_string(),
        String::new(),
    ]);
    Ok(lines.join("\n"))
}

fn preview_name(appearance: &str) -> String {
    format!("tuck-icon-{appearance}.svg")
}

fn preview_contents() -> String {
    let contents = json!({
        "images": [
            {"filename": preview_name("light"), "idiom": "universal"},
            {
                "appearances": [{"appearance": "luminosity", "value": "dark"}],
                "filename": preview_name("dark"),
                "idiom": "universal",
            },
        ],
        "info": {"author": "xcode", "version": 1},
        "properties": {"preserves-vector-representation": true},
    });
    py_json(&contents, &DEFAULT_JSON) + "\n"
}

fn outline(parts: &[Part]) -> Vec<Part> {
    parts
        .iter()
        .filter(|(role, _)| role == OUTLINE_ROLE)
        .cloned()
        .collect()
}

fn built(tree: &Tree) -> Result<Vec<(String, String)>, String> {
    let colors = read_colors(tree)?;
    let shapes = tuck::shapes(&read_text(&tree.path(SOURCE))?)?;
    let placed = fit(&shapes)?;
    if let Some((x, y)) = outside_safe_area(&placed).first() {
        return Err(format!(
            "{SOURCE} does not fit the safe area after the icon generator scales it: a point lands at ({}, {}), outside a circle of radius {} at the center of the {} square.",
            py_g(*x),
            py_g(*y),
            py_g(SAFE_RADIUS),
            py_g(CANVAS)
        ));
    }
    let mut files = vec![(format!("{APPLE_ICON}/icon.json"), apple_document(&colors)?)];
    for appearance in APPEARANCES {
        files.push((
            format!("{APPLE_ICON}/Assets/{}", image_name(LAYER, appearance)),
            apple_layer(&placed, &colors, appearance)?,
        ));
    }
    files.push((format!("{APPLE_PREVIEW}/Contents.json"), preview_contents()));
    for appearance in APPEARANCES {
        files.push((
            format!("{APPLE_PREVIEW}/{}", preview_name(appearance)),
            apple_layer(&placed, &colors, appearance)?,
        ));
    }
    let middle = (CANVAS / 2.0, CANVAS / 2.0);
    files.push((
        format!("{ANDROID_RES}/ic_tuck_foreground.xml"),
        android_vector(
            &placed,
            &|role| color(&colors, role, "light").map(str::to_string),
            middle,
        )?,
    ));
    let line = outline(&placed);
    let ink = colors.get("foreground", "light")?.to_string();
    files.push((
        format!("{ANDROID_RES}/ic_tuck_monochrome.xml"),
        android_vector(&line, &|_| Ok(ink.clone()), center(&line))?,
    ));
    Ok(files)
}

fn strays(tree: &Tree, files: &[(String, String)]) -> Vec<PathBuf> {
    let assets = tree.path(&format!("{APPLE_ICON}/Assets"));
    let Ok(entries) = std::fs::read_dir(&assets) else {
        return Vec::new();
    };
    let wanted: BTreeSet<PathBuf> = files
        .iter()
        .map(|(relative, _)| tree.path(relative))
        .collect();
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| !wanted.contains(path))
        .collect();
    found.sort();
    found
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
    let strays = strays(tree, &files);
    if parsed.flag("--check") {
        let mut lines: Vec<String> = tuck::stale(tree, &files)
            .iter()
            .map(|relative| format!("::error::{relative} is not what xtask {GATE} writes from {SOURCE} and design/tokens.json. Run xtask {GATE} and commit."))
            .collect();
        lines.extend(strays.iter().map(|path| {
            format!(
                "::error::{} is not a layer xtask {GATE} writes. Delete it, or run xtask {GATE}.",
                relative(&tree.root, path)
            )
        }));
        return if lines.is_empty() {
            Outcome::pass(lines)
        } else {
            Outcome::fail(lines)
        };
    }
    let mut lines = match tuck::write_all(tree, &files) {
        Ok(lines) => lines,
        Err(problem) => return Outcome::refuse(vec![problem]),
    };
    for path in strays {
        if let Err(error) = std::fs::remove_file(&path) {
            return Outcome::refuse(vec![format!(
                "{} cannot be removed: {error}. Delete it by hand, then run it again.",
                path.display()
            )]);
        }
        lines.push(format!("  removed {}", relative(&tree.root, &path)));
    }
    Outcome::pass(lines)
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::gates::tokens::colors_in;
    use crate::gates::tuck::ROLES;

    fn colors() -> Colors {
        let mut pairs: Vec<String> = ROLES
            .iter()
            .enumerate()
            .filter(|(_, (_, token))| *token != "background")
            .map(|(index, (_, token))| {
                format!(
                    "\"{token}\": {{\"light\": \"#{index:06x}\", \"dark\": \"#{:06x}\"}}",
                    index + 16
                )
            })
            .collect();
        pairs.push("\"background\": {\"light\": \"#FF8000\", \"dark\": \"#000000\"}".to_string());
        colors_in(&format!("{{\"colors\": {{{}}}}}", pairs.join(", "))).expect("colors")
    }

    const FIGURE: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"177 86 10 10\" role=\"img\">\n<path class=\"outline\" transform=\"scale(2)\" d=\"M100 100L140 100L140 140L100 140Z\"/>\n<path class=\"crab\" d=\"M210 210L250 210L250 250L210 250Z\"/>\n</svg>\n";

    #[test]
    fn the_figure_scales_into_the_safe_area() {
        let shapes = tuck::shapes(FIGURE).expect("shapes");
        let placed = fit(&shapes).expect("fit");
        assert_eq!(placed.len(), 2, "every path of the figure is placed");
        assert!(
            outside_safe_area(&placed).is_empty(),
            "the placed figure sits inside the safe circle of radius {SAFE_RADIUS}"
        );
        let span = numbers(&placed[0].1)
            .chunks_exact(2)
            .map(|pair| (pair[0] - CANVAS / 2.0).hypot(pair[1] - CANVAS / 2.0))
            .fold(0.0_f64, f64::max);
        assert!(
            span > FIT_RADIUS - 1.0,
            "the figure fills the safe area, so a corner reaches the fit radius"
        );
    }

    #[test]
    fn the_apple_document_is_one_figure_layer_on_the_plate() {
        let colors = colors();
        let document: Value =
            serde_json::from_str(&apple_document(&colors).expect("document")).expect("json");
        let groups = document["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 1, "the figure is one layer, not a stack");
        assert_eq!(groups[0]["layers"][0]["name"], LAYER);
        let specs = groups[0]["layers"][0]["image-name-specializations"]
            .as_array()
            .unwrap();
        let named: Vec<(Option<&str>, &str)> = specs
            .iter()
            .map(|spec| {
                (
                    spec.get("appearance").and_then(Value::as_str),
                    spec["value"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            named,
            vec![
                (None, "tuck.svg"),
                (Some("dark"), "tuck-dark.svg"),
                (Some("tinted"), "tuck-dark.svg")
            ],
            "the default takes the light figure, and dark and tinted take the dark one"
        );
        let plate = document["fill-specializations"].as_array().unwrap();
        assert!(
            plate[0]["value"]["solid"] == extended_srgb("#FF8000")
                && plate[1]["appearance"] == "dark",
            "the plate is the background token, light and dark"
        );
    }

    #[test]
    fn each_appearance_fills_the_figure_by_token() {
        let colors = colors();
        let shapes = tuck::shapes(FIGURE).expect("shapes");
        let placed = fit(&shapes).expect("fit");
        let drawn = apple_layer(&placed, &colors, "dark").expect("draws");
        assert!(
            drawn.contains(color(&colors, "crab", "dark").unwrap())
                && drawn.contains(color(&colors, "outline", "dark").unwrap())
                && !drawn.contains("class="),
            "an Apple layer fills each role with the token for its appearance"
        );
    }

    #[test]
    fn the_monochrome_layer_is_the_outline_role_only() {
        let shapes = tuck::shapes(FIGURE).expect("shapes");
        let placed = fit(&shapes).expect("fit");
        let line = outline(&placed);
        assert_eq!(
            line.iter()
                .map(|(role, _)| role.as_str())
                .collect::<Vec<_>>(),
            vec!["outline"],
            "the monochrome launcher icon carries the figure outline alone"
        );
        let vector =
            android_vector(&line, &|_| Ok("#000001".to_string()), center(&line)).expect("draws");
        assert!(
            vector.contains("android:fillColor=\"#000001\"") && vector.contains("<group"),
            "the monochrome vector draws the outline in one ink color on the adaptive canvas"
        );
    }

    #[test]
    fn the_preview_imageset_names_both_appearances() {
        let contents: Value = serde_json::from_str(&preview_contents()).expect("json");
        assert_eq!(contents["images"][0]["filename"], "tuck-icon-light.svg");
        assert_eq!(contents["images"][1]["filename"], "tuck-icon-dark.svg");
        assert_eq!(contents["images"][1]["appearances"][0]["value"], "dark");
        assert_eq!(
            contents["properties"]["preserves-vector-representation"],
            true
        );
    }
}
