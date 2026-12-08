use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use regex::{Captures, Regex};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::args;
use super::pyformat::{py_g, py_json, JsonStyle};
use super::text::{plain, read_text};
use super::tokens::{read_colors, Colors};
use super::tuck::{self, ROLES};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "build-store-assets";
const FONTS: &str = "Whelk/Resources/Fonts";
const STORE: &str = "brand/store";
const MANIFEST: &str = "brand/store/exports.json";
const APPEARANCE: &str = "light";
const SOURCES: [(&str, &str, &str); 3] = [
    (
        "store",
        "brand/store-source.svg",
        "Tuck, a hermit crab in a whelk, over the line: An agent that answers to you. Private by Whelk.",
    ),
    (
        "event-card",
        "brand/event-card-source.svg",
        "Tuck carries a card between two apps side by side, over the line: Side by side. Drag between them.",
    ),
    (
        "event-details",
        "brand/event-details-source.svg",
        "Tuck carries a card between two apps side by side.",
    ),
];
const FAMILIES: [&str; 2] = ["Fraunces 72pt", "Inter"];
const TEXT_ROLES: [(&str, &str); 4] = [
    ("ink", "foreground"),
    ("secondary", "secondary"),
    ("accent", "accent"),
    ("edge", "hairlineEmphasis"),
];

#[derive(Clone, Copy)]
pub struct Target {
    width: u32,
    height: u32,
    scale: f64,
    middle: f64,
}

const TARGETS: [(&str, &str, Target); 5] = [
    (
        "app-store-header-3840x1646",
        "store",
        Target {
            width: 3840,
            height: 1646,
            scale: 1.2,
            middle: 0.5,
        },
    ),
    (
        "app-store-search-3840x2560",
        "store",
        Target {
            width: 3840,
            height: 2560,
            scale: 1.85,
            middle: 0.5,
        },
    ),
    (
        "play-feature-graphic-1024x500",
        "store",
        Target {
            width: 1024,
            height: 500,
            scale: 0.41,
            middle: 0.5,
        },
    ),
    (
        "app-store-event-card-1920x1080",
        "event-card",
        Target {
            width: 1920,
            height: 1080,
            scale: 0.92,
            middle: 0.355,
        },
    ),
    (
        "app-store-event-details-1080x1920",
        "event-details",
        Target {
            width: 1080,
            height: 1920,
            scale: 0.88,
            middle: 0.2604,
        },
    ),
];
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const RGB: u8 = 2;

static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"<g class="tuck" transform="([^"]+)"/>"#));
static OPENING: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r#"^<svg xmlns="http://www\.w3\.org/2000/svg" viewBox="0 0 ([0-9.]+) ([0-9.]+)" role="img">\n"#,
    )
});
static FAMILY: LazyLock<Regex> = LazyLock::new(|| plain(r#"font-family="([^"]+)""#));
static CLASS: LazyLock<Regex> = LazyLock::new(|| plain(r#"class="([^"]+)""#));

fn roles() -> Vec<(&'static str, &'static str)> {
    ROLES.iter().chain(TEXT_ROLES.iter()).copied().collect()
}

fn figure(tuck_source: &str, transform: &str) -> Result<String, String> {
    let [left, top, _, _] = tuck::viewbox(tuck_source)?;
    let paths: Vec<String> = tuck::shapes(tuck_source)?
        .into_iter()
        .map(|(role, scale, d)| {
            format!(
                "<path class=\"{role}\" transform=\"scale({})\" d=\"{d}\"/>",
                py_g(scale)
            )
        })
        .collect();
    Ok(format!(
        "<g transform=\"{transform}\">\n<g transform=\"translate({} {})\">\n{}\n</g>\n</g>",
        py_g(-left),
        py_g(-top),
        paths.join("\n")
    ))
}

fn parse_float(text: &str) -> f64 {
    text.parse().unwrap_or(f64::NAN)
}

fn compose(
    source: &str,
    tuck_source: &str,
    target: Target,
    origin: &str,
    label: &str,
) -> Result<String, String> {
    let opening = OPENING.captures(source).ok_or_else(|| {
        format!("{origin} must open with <svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 w h\" role=\"img\"> on its own line.")
    })?;
    if PLACEHOLDER.find_iter(source).count() != 1 {
        return Err(format!(
            "{origin} must hold exactly one <g class=\"tuck\" transform=\"...\"/>, which this script fills from brand/tuck-source.svg."
        ));
    }
    let families: BTreeSet<&str> = FAMILY
        .captures_iter(source)
        .map(|caps| caps.get(1).map_or("", |m| m.as_str()))
        .filter(|family| !FAMILIES.contains(family))
        .collect();
    if let Some(family) = families.first() {
        let mut known = FAMILIES.to_vec();
        known.sort();
        return Err(format!(
            "{origin} names the font {family}, which Whelk does not bundle. Use one of {}.",
            known.join(", ")
        ));
    }
    let box_width = parse_float(&opening[1]);
    let box_height = parse_float(&opening[2]);
    let rest = &source[opening.get(0).expect("a whole match").end()..];
    let body = rest.rfind("</svg>").map_or(rest, |at| &rest[..at]);
    let body = body.trim_end_matches('\n');
    let mut failure = None;
    let body = PLACEHOLDER.replace_all(body, |caps: &Captures| {
        figure(tuck_source, &caps[1]).unwrap_or_else(|problem| {
            failure = Some(problem);
            String::new()
        })
    });
    if let Some(problem) = failure {
        return Err(problem);
    }
    let (width, height) = (f64::from(target.width), f64::from(target.height));
    let x = (width - box_width * target.scale) / 2.0;
    let y = height * target.middle - box_height * target.scale / 2.0;
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" role=\"img\" aria-label=\"{label}\">\n<rect class=\"paper\" width=\"{w}\" height=\"{h}\"/>\n<g transform=\"translate({} {}) scale({})\">\n{body}\n</g>\n</svg>\n",
        py_g(x),
        py_g(y),
        py_g(target.scale),
        w = target.width,
        h = target.height,
    ))
}

fn resolve(
    svg: &str,
    colors: &Colors,
    table: &[(&str, &str)],
    origin: &str,
) -> Result<String, String> {
    let token = |role: &str| {
        table
            .iter()
            .find(|(name, _)| *name == role)
            .map(|(_, token)| *token)
    };
    let unknown: BTreeSet<&str> = CLASS
        .captures_iter(svg)
        .map(|caps| caps.get(1).map_or("", |m| m.as_str()))
        .filter(|role| token(role).is_none())
        .collect();
    if let Some(role) = unknown.first() {
        let mut names: Vec<&str> = table.iter().map(|(name, _)| *name).collect();
        names.sort();
        return Err(format!(
            "{origin} uses the role {role}, which has no token. Use one of {}, or add it to TEXT_ROLES in xtask/src/gates/store_assets.rs.",
            names.join(", ")
        ));
    }
    let mut failure = None;
    let out = CLASS.replace_all(svg, |caps: &Captures| {
        let role = token(&caps[1]).expect("every role was checked");
        match colors.get(role, APPEARANCE) {
            Ok(value) => format!("fill=\"{value}\""),
            Err(problem) => {
                failure = Some(problem);
                String::new()
            }
        }
    });
    match failure {
        Some(problem) => Err(problem),
        None => Ok(out.into_owned()),
    }
}

fn built(tree: &Tree) -> Result<Vec<(&'static str, String)>, String> {
    let tuck_source = read_text(&tree.path(tuck::SOURCE))?;
    let colors = read_colors(tree)?;
    let table = roles();
    let mut files = Vec::new();
    for (name, kind, target) in TARGETS {
        let (_, origin, label) = SOURCES
            .iter()
            .find(|(source, _, _)| *source == kind)
            .expect("each target names a source");
        let svg = compose(
            &read_text(&tree.path(origin))?,
            &tuck_source,
            target,
            origin,
            label,
        )?;
        files.push((name, resolve(&svg, &colors, &table, origin)?));
    }
    Ok(files)
}

fn digest(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn header(png: &[u8]) -> Result<(u32, u32, u8, u8), String> {
    if png.len() < 26 || &png[..8] != PNG_SIGNATURE || &png[12..16] != b"IHDR" {
        return Err("not a PNG".to_string());
    }
    let word = |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
    Ok((word(16), word(20), png[24], png[25]))
}

fn target_of(name: &str) -> Target {
    TARGETS
        .iter()
        .find(|(target, _, _)| *target == name)
        .map(|(_, _, target)| *target)
        .expect("a built name is a target")
}

fn entry<'a>(manifest: &'a Map<String, Value>, name: &str, key: &str) -> Option<&'a str> {
    manifest.get(name)?.get(key)?.as_str()
}

fn findings(
    svgs: &[(&str, String)],
    manifest: &Map<String, Value>,
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Vec<String> {
    let mut found = Vec::new();
    for (name, svg) in svgs {
        let target = target_of(name);
        let svg_path = format!("brand/store/{name}.svg");
        let png_path = format!("brand/store/{name}.png");
        if read(&svg_path).as_deref() != Some(svg.as_bytes()) {
            found.push(format!("{svg_path} is not what xtask build-store-assets writes from brand/store-source.svg, brand/tuck-source.svg and design/tokens.json."));
            continue;
        }
        if entry(manifest, name, "svg_sha256") != Some(digest(svg.as_bytes()).as_str()) {
            found.push(format!("{png_path} was rendered from an older {svg_path}."));
            continue;
        }
        let png = read(&png_path);
        let Some(png) =
            png.filter(|png| entry(manifest, name, "png_sha256") == Some(digest(png).as_str()))
        else {
            found.push(format!(
                "{png_path} is not the PNG that xtask build-store-assets rendered."
            ));
            continue;
        };
        if header(&png).ok() != Some((target.width, target.height, 8, RGB)) {
            found.push(format!(
                "{png_path} must be a {}x{} 24-bit PNG with no alpha.",
                target.width, target.height
            ));
        }
    }
    let built: BTreeSet<&str> = svgs.iter().map(|(name, _)| *name).collect();
    let mut stale: Vec<&String> = manifest
        .keys()
        .filter(|name| !built.contains(name.as_str()))
        .collect();
    stale.sort();
    for name in stale {
        found.push(format!(
            "brand/store/exports.json names {name}, which TARGETS no longer holds."
        ));
    }
    found
}

fn read_manifest(tree: &Tree) -> Result<Map<String, Value>, String> {
    if !tree.exists(MANIFEST) {
        return Ok(Map::new());
    }
    match serde_json::from_str(&read_text(&tree.path(MANIFEST))?) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(format!(
            "{MANIFEST} is not a JSON object. Run xtask {GATE} on a Mac with rsvg-convert to write it again."
        )),
    }
}

fn check(tree: &Tree) -> Result<Outcome, String> {
    let manifest = read_manifest(tree)?;
    let svgs = built(tree)?;
    let found = findings(&svgs, &manifest, &|relative| {
        std::fs::read(tree.path(relative)).ok()
    });
    let lines: Vec<String> = found
        .iter()
        .map(|finding| {
            format!("::error::{finding} Run xtask {GATE} on a Mac with rsvg-convert, and commit.")
        })
        .collect();
    Ok(if lines.is_empty() {
        Outcome::pass(lines)
    } else {
        Outcome::fail(lines)
    })
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

fn fontconfig(tree: &Tree, directory: &Path) -> Result<std::path::PathBuf, String> {
    let conf = directory.join("fonts.conf");
    let fonts = tree.path(FONTS);
    std::fs::write(
        &conf,
        format!(
            "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"fonts.dtd\">\n<fontconfig>\n<dir>{}</dir>\n<cachedir>{}</cachedir>\n</fontconfig>\n",
            fonts.display(),
            directory.join("cache").display()
        ),
    )
    .map_err(|error| format!("the fontconfig file cannot be written: {error}. Check the temporary directory."))?;
    Ok(conf)
}

fn rasterize(tree: &Tree, svgs: &[(&str, String)]) -> Result<Vec<(String, Vec<u8>)>, String> {
    if !on_path("rsvg-convert") {
        return Err("rsvg-convert is not on PATH. Install it with brew install librsvg, then run this again.".to_string());
    }
    let scratch = std::env::temp_dir().join(format!("xtask-store-assets-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).map_err(|error| {
        format!(
            "{} cannot be made: {error}. Check the temporary directory.",
            scratch.display()
        )
    })?;
    let result = rasterize_in(tree, svgs, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    result
}

fn rasterize_in(
    tree: &Tree,
    svgs: &[(&str, String)],
    scratch: &Path,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let conf = fontconfig(tree, scratch)?;
    let mut pngs = Vec::new();
    for (name, _) in svgs {
        let target = target_of(name);
        let out = scratch.join(format!("{name}.png"));
        let status = Command::new("rsvg-convert")
            .args([
                "-w",
                &target.width.to_string(),
                "-h",
                &target.height.to_string(),
                "-o",
            ])
            .arg(&out)
            .arg(tree.path(&format!("{STORE}/{name}.svg")))
            .env("FONTCONFIG_FILE", &conf)
            .env("PANGOCAIRO_BACKEND", "fc")
            .status()
            .map_err(|error| {
                format!(
                    "rsvg-convert could not start: {error}. Install it with brew install librsvg."
                )
            })?;
        if !status.success() {
            return Err(format!("rsvg-convert exited {status} on {name}.svg. Run it by hand on that file to see why."));
        }
        let png = std::fs::read(&out).map_err(|error| {
            format!("rsvg-convert wrote no {name}.png: {error}. Run it by hand to see why.")
        })?;
        pngs.push((name.to_string(), png));
    }
    Ok(pngs)
}

fn write(tree: &Tree) -> Result<Outcome, String> {
    let svgs = built(tree)?;
    let failed = |relative: &str, error: std::io::Error| {
        format!("{relative} cannot be written: {error}. Check its permissions, then run it again.")
    };
    std::fs::create_dir_all(tree.path(STORE)).map_err(|error| failed(STORE, error))?;
    for (name, svg) in &svgs {
        let relative = format!("{STORE}/{name}.svg");
        std::fs::write(tree.path(&relative), svg).map_err(|error| failed(&relative, error))?;
    }
    let mut manifest = Map::new();
    let mut lines = Vec::new();
    for (name, png) in rasterize(tree, &svgs)? {
        let target = target_of(&name);
        if header(&png).ok() != Some((target.width, target.height, 8, RGB)) {
            return Err(format!("rsvg-convert wrote {name}.png with an alpha channel or the wrong size. Check that brand/store-source.svg covers the canvas with an opaque fill."));
        }
        let relative = format!("{STORE}/{name}.png");
        std::fs::write(tree.path(&relative), &png).map_err(|error| failed(&relative, error))?;
        let svg = &svgs
            .iter()
            .find(|(built, _)| *built == name)
            .expect("a rendered name was built")
            .1;
        let mut pair = Map::new();
        pair.insert(
            "svg_sha256".to_string(),
            Value::String(digest(svg.as_bytes())),
        );
        pair.insert("png_sha256".to_string(), Value::String(digest(&png)));
        manifest.insert(name.clone(), Value::Object(pair));
        lines.push(format!(
            "  brand/store/{name}.png ({}x{})",
            target.width, target.height
        ));
    }
    let style = JsonStyle {
        ensure_ascii: true,
        sort_keys: true,
    };
    std::fs::write(
        tree.path(MANIFEST),
        py_json(&Value::Object(manifest), &style) + "\n",
    )
    .map_err(|error| failed(MANIFEST, error))?;
    Ok(Outcome::pass(lines))
}

pub fn run(tree: &Tree, raw: &[String]) -> Outcome {
    if let Err(problem) = args::plain_run(GATE, raw) {
        return Outcome::usage(problem);
    }
    let parsed = match args::parse(GATE, raw, &[], &["--check"]) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    let outcome = if parsed.flag("--check") {
        check(tree)
    } else {
        write(tree)
    };
    outcome.unwrap_or_else(|problem| Outcome::refuse(vec![problem]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::tuck::tests::sample_colors;
    use std::collections::HashMap;

    const SOURCE: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 50\" role=\"img\">\n<g class=\"tuck\" transform=\"translate(10 0) scale(0.1)\"/>\n<text class=\"ink\" font-family=\"Inter\">Hi</text>\n</svg>\n";

    fn real() -> Tree {
        Tree::at(crate::tree::repo_root())
    }

    fn tuck_source() -> String {
        read_text(&real().path(tuck::SOURCE)).expect("the Tuck source")
    }

    fn colors() -> Colors {
        let tokens: Vec<&str> = roles().iter().map(|(_, token)| *token).collect();
        sample_colors(&tokens, Some("#ffffff"))
    }

    fn at(width: u32, height: u32, scale: f64, middle: f64) -> Target {
        Target {
            width,
            height,
            scale,
            middle,
        }
    }

    fn composed(source: &str, middle: f64) -> Result<String, String> {
        compose(
            source,
            &tuck_source(),
            at(400, 100, 2.0, middle),
            "the source",
            "",
        )
    }

    #[test]
    fn the_composition_takes_its_tokens_and_its_place() {
        let colors = colors();
        let svg = resolve(
            &composed(SOURCE, 0.5).expect("composes"),
            &colors,
            &roles(),
            "the source",
        )
        .expect("resolves");
        assert!(
            !svg.contains("class="),
            "no role name is left in the output"
        );
        assert!(
            svg.contains(colors.get("foreground", "light").unwrap())
                && svg.contains(colors.get("work", "light").unwrap()),
            "the text and Tuck's crab take their tokens"
        );
        assert!(
            !svg.contains("#ffffff"),
            "the store assets take the light appearance only"
        );
        assert!(
            svg.contains("translate(100 0) scale(2)"),
            "the composition is centered on the canvas at its scale"
        );
        assert!(
            composed(SOURCE, 0.25)
                .expect("composes")
                .contains("translate(100 -25) scale(2)"),
            "the composition centers on the height the target names, above the event title"
        );
    }

    #[test]
    fn the_real_sources_fit_their_targets() {
        let tree = real();
        let (_, _, details) = TARGETS
            .iter()
            .find(|(name, _, _)| *name == "app-store-event-details-1080x1920")
            .expect("target");
        let source = read_text(&tree.path(SOURCES[2].1)).expect("the event details source");
        let caps = OPENING.captures(&source).expect("an opening");
        let size = parse_float(&caps[2]) * details.scale;
        let height = f64::from(details.height);
        assert!(
            height * details.middle - size / 2.0 >= 100.0 && height * details.middle + size / 2.0 <= 900.0,
            "the event details art sits between y 100 and y 900, above the event title and its scrim"
        );
        for (kind, origin, _) in SOURCES {
            assert!(
                tree.exists(origin) && TARGETS.iter().any(|(_, target, _)| *target == kind),
                "the source {origin} exists and a target renders it"
            );
        }
    }

    #[test]
    fn a_bad_source_is_refused() {
        let colors = colors();
        for (bad, why) in [
            (
                SOURCE.replace("Inter", "Helvetica"),
                "a font Whelk does not bundle is refused",
            ),
            (
                SOURCE.replace("class=\"ink\"", "class=\"sand\""),
                "an unknown role is refused",
            ),
            (
                SOURCE.replace(
                    "<g class=\"tuck\" transform=\"translate(10 0) scale(0.1)\"/>\n",
                    "",
                ),
                "a source with no Tuck is refused",
            ),
        ] {
            let result =
                composed(&bad, 0.5).and_then(|svg| resolve(&svg, &colors, &roles(), "the source"));
            assert!(result.is_err(), "{why}");
        }
    }

    fn png_for(width: u32, height: u32, color: u8) -> Vec<u8> {
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend(13u32.to_be_bytes());
        png.extend(b"IHDR");
        png.extend(width.to_be_bytes());
        png.extend(height.to_be_bytes());
        png.extend([8, color, 0, 0, 0]);
        png
    }

    fn manifest(pairs: &[(&str, &str, &str)]) -> Map<String, Value> {
        let mut map = Map::new();
        for (name, svg, png) in pairs {
            let mut pair = Map::new();
            pair.insert("svg_sha256".to_string(), Value::String(svg.to_string()));
            pair.insert("png_sha256".to_string(), Value::String(png.to_string()));
            map.insert(name.to_string(), Value::Object(pair));
        }
        map
    }

    #[test]
    fn the_check_holds_each_png_to_its_svg() {
        let (name, _, target) = TARGETS[0];
        let png = png_for(target.width, target.height, RGB);
        let svgs = vec![(name, "<svg/>".to_string())];
        let files: HashMap<String, Vec<u8>> = HashMap::from([
            (format!("brand/store/{name}.svg"), b"<svg/>".to_vec()),
            (format!("brand/store/{name}.png"), png.clone()),
        ]);
        let read = |files: HashMap<String, Vec<u8>>| move |path: &str| files.get(path).cloned();
        let svg_digest = digest(b"<svg/>");
        let png_digest = digest(&png);
        let good = manifest(&[(name, &svg_digest, &png_digest)]);
        assert!(
            findings(&svgs, &good, &read(files.clone())).is_empty(),
            "a PNG rendered from the current SVG passes"
        );
        assert!(
            !findings(
                &[(name, "<svg>new</svg>".to_string())],
                &good,
                &read(files.clone())
            )
            .is_empty(),
            "an SVG that no longer matches the source fails"
        );
        assert!(
            !findings(
                &svgs,
                &manifest(&[(name, "0", &png_digest)]),
                &read(files.clone())
            )
            .is_empty(),
            "a PNG rendered from an older SVG fails"
        );
        let mut edited = files.clone();
        edited.insert(
            format!("brand/store/{name}.png"),
            [png.clone(), b"x".to_vec()].concat(),
        );
        assert!(
            !findings(&svgs, &good, &read(edited)).is_empty(),
            "a PNG edited by hand fails"
        );
        let alpha = png_for(target.width, target.height, 6);
        let mut with_alpha = files.clone();
        with_alpha.insert(format!("brand/store/{name}.png"), alpha.clone());
        assert!(
            !findings(
                &svgs,
                &manifest(&[(name, &svg_digest, &digest(&alpha))]),
                &read(with_alpha)
            )
            .is_empty(),
            "a PNG with an alpha channel fails"
        );
        assert!(
            !findings(
                &svgs,
                &manifest(&[
                    (name, &svg_digest, &png_digest),
                    ("retired-target", &svg_digest, &png_digest)
                ]),
                &read(files)
            )
            .is_empty(),
            "an exports.json entry for a target that TARGETS no longer holds fails"
        );
    }
}
