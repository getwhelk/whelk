use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::text::{plain, read_text};
use super::Outcome;
use crate::tree::Tree;

const FONT_SUFFIXES: [&str; 4] = [".ttf", ".otf", ".woff", ".woff2"];
const LICENSE_MARKERS: [&str; 5] = ["ofl", "license", "licence", "notice", "copying"];
const SKIP_PARTS: [&str; 4] = ["build", "DerivedData", ".build", "node_modules"];
const APPLE_FONTS: &str = "Whelk/Resources/Fonts";
const ANDROID_RAW: &str = "android/app/src/main/res/raw";
const SITE_FONTS: &str = "site/fonts";
const GRADLE: &str = "android/app/build.gradle.kts";
const GRADLE_FONT_SOURCE: &str = "../Whelk/Resources/Fonts";
const BUILD_LIMITED: &str = "Android app";

static COPY_TASK: LazyLock<Regex> = LazyLock::new(|| plain(r"copyBrandFonts\b"));
static INCLUDED_FACE: LazyLock<Regex> = LazyLock::new(|| plain(r#""([^"]+\.(?:ttf|otf|woff2?))""#));
static OPTICAL_SIZE: LazyLock<Regex> = LazyLock::new(|| plain(r"\d+pt$"));
static NAME_TOKEN: LazyLock<Regex> = LazyLock::new(|| plain(r"[-_. ]+"));

struct Package {
    name: String,
    fonts_at: PathBuf,
    license_at: PathBuf,
}

pub fn run(tree: &Tree, _: &[String]) -> Outcome {
    let package = |name: &str, fonts: &str, licenses: &str| Package {
        name: name.to_string(),
        fonts_at: tree.path(fonts),
        license_at: tree.path(licenses),
    };
    let packages = [
        package("Apple app", APPLE_FONTS, APPLE_FONTS),
        package("Android app", APPLE_FONTS, ANDROID_RAW),
        package("Site", SITE_FONTS, SITE_FONTS),
        package("Linux client", APPLE_FONTS, APPLE_FONTS),
    ];
    let gradle = tree.path(GRADLE);
    match check(&tree.root, &packages, Some((&gradle, GRADLE_FONT_SOURCE))) {
        Ok(findings) if findings.is_empty() => {
            Outcome::pass(vec!["every bundled font ships its license.".to_string()])
        }
        Ok(findings) => {
            let count = findings.len();
            let mut lines = findings;
            lines.push(String::new());
            lines.push(format!("{count} finding(s) above."));
            Outcome::fail(lines)
        }
        Err(problem) => Outcome::fail(vec![format!("lint-font-licenses: {problem}")]),
    }
}

fn shown(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

fn skipped(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .any(|part| SKIP_PARTS.iter().any(|skip| part.as_os_str() == *skip))
}

fn entries_under(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        found.push(path.clone());
        if is_dir {
            entries_under(&path, found);
        }
    }
}

fn suffix(path: &Path) -> String {
    path.extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn fonts_in(root: &Path, at: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    entries_under(at, &mut all);
    all.into_iter()
        .filter(|path| FONT_SUFFIXES.contains(&suffix(path).to_lowercase().as_str()))
        .filter(|path| !skipped(root, path))
        .collect()
}

fn licenses_in(root: &Path, at: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    entries_under(at, &mut all);
    all.into_iter()
        .filter(|path| path.is_file())
        .filter(|path| {
            let name = file_name(path).to_lowercase();
            LICENSE_MARKERS.iter().any(|marker| name.contains(marker))
        })
        .filter(|path| !skipped(root, path))
        .collect()
}

fn gradle_includes(text: &str) -> BTreeSet<String> {
    let Some(task) = COPY_TASK.find(text) else {
        return BTreeSet::new();
    };
    INCLUDED_FACE
        .captures_iter(&text[task.start()..])
        .map(|found| found[1].to_string())
        .collect()
}

fn font_family(path: &Path) -> String {
    let mut stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    for separator in ['-', '_'] {
        if let Some(head) = stem.split(separator).next() {
            stem = head.to_string();
        }
    }
    OPTICAL_SIZE.replace(&stem, "").to_lowercase()
}

fn licensed(font: &Path, licenses: &[PathBuf]) -> bool {
    let family = font_family(font);
    licenses.iter().any(|license| {
        NAME_TOKEN
            .split(&file_name(license).to_lowercase())
            .any(|token| token == family)
    })
}

fn check(
    root: &Path,
    packages: &[Package],
    gradle: Option<(&Path, &str)>,
) -> Result<Vec<String>, String> {
    let mut findings = Vec::new();
    let gradle_text = match gradle {
        Some((path, _)) if path.exists() => Some(read_text(path)?),
        _ => None,
    };
    if let (Some((path, source)), Some(text)) = (gradle, &gradle_text) {
        if !text.contains(source) {
            findings.push(format!(
                "{}: no longer copies fonts from {source}. This gate reads the Android package's fonts \
                 from the Apple target on the strength of that copy, so the rule needs rewriting rather \
                 than the check deleting.",
                shown(root, path)
            ));
        }
    }
    for package in packages {
        let mut fonts = fonts_in(root, &package.fonts_at);
        if package.name == BUILD_LIMITED {
            if let Some(text) = &gradle_text {
                let shipped = gradle_includes(text);
                if !shipped.is_empty() {
                    fonts.retain(|font| shipped.contains(&file_name(font)));
                }
            }
        }
        if fonts.is_empty() {
            continue;
        }
        let licenses = licenses_in(root, &package.license_at);
        let missing: BTreeSet<PathBuf> = fonts
            .into_iter()
            .filter(|font| !licensed(font, &licenses))
            .collect();
        if missing.is_empty() {
            continue;
        }
        let names: Vec<String> = missing.iter().map(|font| file_name(font)).collect();
        let families: BTreeSet<String> = missing.iter().map(|font| font_family(font)).collect();
        let families: Vec<String> = families.into_iter().collect();
        findings.push(format!(
            "{}: ships {} with no license naming {}. A license must travel with the font, \
             so put one in {}/ with the family in its name.",
            package.name,
            names.join(", "),
            families.join(" or "),
            shown(root, &package.license_at)
        ));
    }
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FONT: &[u8] = b"\x00";

    fn dir_with(files: &[(&str, &[u8])]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a temporary directory");
        for (name, body) in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
            std::fs::write(path, body).expect("the file");
        }
        dir
    }

    fn package(name: &str, fonts: &tempfile::TempDir, licenses: &tempfile::TempDir) -> Package {
        Package {
            name: name.to_string(),
            fonts_at: fonts.path().to_path_buf(),
            license_at: licenses.path().to_path_buf(),
        }
    }

    fn count(packages: &[Package], gradle: Option<(&Path, &str)>) -> usize {
        check(Path::new("/nowhere"), packages, gradle)
            .expect("the fixture reads")
            .len()
    }

    #[test]
    fn each_package_case() {
        let mut wrong = Vec::new();
        let mut expect = |name: &str, packages: Vec<Package>, expected: usize| {
            let got = count(&packages, None);
            if got != expected {
                wrong.push(format!("{name}: {got} findings, expected {expected}"));
            }
        };
        let d = dir_with(&[("A.ttf", FONT), ("OFL-A.txt", b"the license")]);
        expect(
            "a font with its license passes",
            vec![package("T", &d, &d)],
            0,
        );
        let d = dir_with(&[("A.ttf", FONT), ("B.ttf", FONT)]);
        expect(
            "a font with no license is caught",
            vec![package("T", &d, &d)],
            1,
        );
        let d = dir_with(&[]);
        expect(
            "a package with no fonts is not a finding",
            vec![package("T", &d, &d)],
            0,
        );
        let fonts = dir_with(&[("A.ttf", FONT)]);
        let empty = dir_with(&[]);
        expect(
            "a package whose fonts live elsewhere still needs its license",
            vec![package("T", &fonts, &empty)],
            1,
        );
        let licensed = dir_with(&[("OFL-A.txt", b"x")]);
        expect(
            "that package passes once the license is there",
            vec![package("T", &fonts, &licensed)],
            0,
        );
        let d = dir_with(&[
            ("Newsreader-Light.ttf", FONT),
            ("OFL-Newsreader.txt", b"c"),
            ("SomeOther-Regular.ttf", FONT),
        ]);
        expect(
            "a second face with no license of its own is caught",
            vec![package("T", &d, &d)],
            1,
        );
        let d = dir_with(&[
            ("Newsreader-Light.ttf", FONT),
            ("OFL-Newsreader.txt", b"c"),
            ("SomeOther-Regular.ttf", FONT),
            ("OFL-SomeOther.txt", b"c2"),
        ]);
        expect("both faces licensed passes", vec![package("T", &d, &d)], 0);
        let d = dir_with(&[
            ("IBMPlexMono-Regular.ttf", FONT),
            ("OFL-IBMPlexMono.txt", b"c"),
            ("Plex-Regular.ttf", FONT),
        ]);
        expect(
            "a shorter family does not borrow a longer license",
            vec![package("T", &d, &d)],
            1,
        );
        let fonts = dir_with(&[("Newsreader-Light.ttf", FONT)]);
        let licenses = dir_with(&[("ofl_newsreader.txt", b"c")]);
        expect(
            "a renamed license still claims the family",
            vec![package("T", &fonts, &licenses)],
            0,
        );
        let d = dir_with(&[("Fraunces72pt-Light.ttf", FONT), ("OFL-Fraunces.txt", b"c")]);
        expect(
            "an optical-size tag is not part of the family",
            vec![package("T", &d, &d)],
            0,
        );
        let d = dir_with(&[("Fraunces72pt-Light.ttf", FONT), ("OFL-Inter.txt", b"c")]);
        expect(
            "an optical-size face still needs its own license",
            vec![package("T", &d, &d)],
            1,
        );
        let fonts = dir_with(&[("Newsreader-Light.ttf", FONT)]);
        let licenses = dir_with(&[("LICENCE-Newsreader.txt", b"c")]);
        expect(
            "a license file spelled the British way is still a license",
            vec![package("T", &fonts, &licenses)],
            0,
        );
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn each_gradle_source_case() {
        let ok = dir_with(&[(
            "build.gradle.kts",
            b"from(dir(\"../Whelk/Resources/Fonts\"))",
        )]);
        let moved = dir_with(&[("build.gradle.kts", b"from(dir(\"../somewhere/else\"))")]);
        let gone = tempfile::tempdir().expect("a temporary directory");
        let licensed = dir_with(&[("A.ttf", FONT), ("OFL-A.txt", b"x")]);
        let source = "../Whelk/Resources/Fonts";
        let cases = [
            (
                "a gradle file still copying from the Apple target is fine",
                ok.path().join("build.gradle.kts"),
                0,
            ),
            (
                "a gradle file that stopped copying from it is caught",
                moved.path().join("build.gradle.kts"),
                1,
            ),
            (
                "no gradle file is not a finding",
                gone.path().join("build.gradle.kts"),
                0,
            ),
        ];
        let wrong: Vec<&str> = cases
            .iter()
            .filter(|(_, gradle, expected)| {
                count(
                    &[package("T", &licensed, &licensed)],
                    Some((gradle, source)),
                ) != *expected
            })
            .map(|(name, ..)| *name)
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn each_include_list_case() {
        let apple = dir_with(&[
            ("Newsreader-Light.ttf", FONT),
            ("SomeOther-Regular.ttf", FONT),
        ]);
        let raw = dir_with(&[("ofl_newsreader.txt", b"c")]);
        let narrow = dir_with(&[(
            "build.gradle.kts",
            b"val copyBrandFonts by tasks.registering(Copy::class) {\n  from(dir(\"../Whelk/Resources/Fonts\")) { include(\"Newsreader-Light.ttf\") }\n}",
        )]);
        let wide = dir_with(&[(
            "build.gradle.kts",
            b"val copyBrandFonts by tasks.registering(Copy::class) {\n  from(dir(\"../Whelk/Resources/Fonts\")) { include(\"Newsreader-Light.ttf\", \"SomeOther-Regular.ttf\") }\n}",
        )]);
        let decoyed = dir_with(&[(
            "build.gradle.kts",
            b"packaging { resources { include(\"legacy.ttf\") } }\nval copyBrandFonts by tasks.registering(Copy::class) {\n  from(dir(\"../Whelk/Resources/Fonts\")) { include(\"Newsreader-Light.ttf\", \"SomeOther-Regular.ttf\") }\n}",
        )]);
        let cases = [
            (
                "a face the build does not copy is not Android's problem",
                &narrow,
                0,
            ),
            (
                "once the build copies it, Android needs its license",
                &wide,
                1,
            ),
            (
                "an unrelated include earlier in the file is not the shipped set",
                &decoyed,
                1,
            ),
        ];
        let wrong: Vec<&str> = cases
            .iter()
            .filter(|(_, gradle, expected)| {
                let path = gradle.path().join("build.gradle.kts");
                count(
                    &[package("Android app", &apple, &raw)],
                    Some((&path, "../Whelk/Resources/Fonts")),
                ) != *expected
            })
            .map(|(name, ..)| *name)
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_finding_names_each_face_and_family_in_order() {
        let d = dir_with(&[
            ("B-Light.ttf", FONT),
            ("A-Bold.otf", FONT),
            ("A-Light.otf", FONT),
        ]);
        let found =
            check(Path::new("/nowhere"), &[package("T", &d, &d)], None).expect("the fixture reads");
        assert_eq!(found.len(), 1);
        assert!(
            found[0].starts_with(
                "T: ships A-Bold.otf, A-Light.otf, B-Light.ttf with no license naming a or b."
            ),
            "{}",
            found[0]
        );
    }
}
