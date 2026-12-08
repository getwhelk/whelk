use std::fs;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

use super::Outcome;
use crate::tree::Tree;

const BSL: &str = "LicenseRef-Whelk-BSL-1.1";
const DEPENDENCY_TABLES: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];

pub fn run(tree: &Tree, _: &[String]) -> Outcome {
    match findings(&tree.root) {
        Ok(found) => Outcome::from_findings(
            found,
            "licensing finding",
            "every license has its text, the map names every BSL path, and no Apache code depends on BSL code.",
        ),
        Err(problem) => Outcome::fail(vec![problem]),
    }
}

fn annotations(root: &Path) -> Result<Vec<Table>, String> {
    let text = fs::read_to_string(root.join("REUSE.toml"))
        .map_err(|error| format!("REUSE.toml cannot be read: {error}. Restore it from git."))?;
    let doc: Table = text
        .parse()
        .map_err(|error| format!("REUSE.toml is not valid TOML: {error}"))?;
    Ok(doc
        .get("annotations")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.as_table().cloned())
                .collect()
        })
        .unwrap_or_default())
}

fn spdx(annotation: &Table) -> &str {
    annotation
        .get("SPDX-License-Identifier")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

fn paths_of(annotation: &Table) -> Vec<String> {
    match annotation.get("path") {
        Some(Value::String(path)) => vec![path.clone()],
        Some(Value::Array(paths)) => paths
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

fn bsl_globs(root: &Path) -> Result<Vec<String>, String> {
    Ok(annotations(root)?
        .iter()
        .filter(|annotation| spdx(annotation) == BSL)
        .flat_map(paths_of)
        .collect())
}

fn under(path: &str, glob: &str) -> bool {
    match glob.strip_suffix("/**") {
        Some(base) => path == base || path.starts_with(&format!("{base}/")),
        None => path == glob,
    }
}

fn license_text_findings(root: &Path) -> Result<Vec<String>, String> {
    Ok(annotations(root)?
        .iter()
        .map(spdx)
        .filter(|id| !root.join("LICENSES").join(format!("{id}.txt")).is_file())
        .map(|id| {
            format!("REUSE.toml names {id}, and LICENSES/{id}.txt does not exist. Add the text.")
        })
        .collect())
}

fn map_findings(root: &Path) -> Result<Vec<String>, String> {
    let text = fs::read_to_string(root.join("LICENSING.md")).unwrap_or_default();
    let mut findings = Vec::new();
    for glob in bsl_globs(root)? {
        let base = glob.strip_suffix("/**").unwrap_or(&glob);
        if !root.join(base).exists() {
            findings.push(format!(
                "REUSE.toml puts {glob} under the BSL, and {base} does not exist."
            ));
        }
        if !text.contains(&format!("`{base}/`")) && !text.contains(&format!("`{base}`")) {
            findings.push(format!(
                "REUSE.toml puts {glob} under the BSL, and LICENSING.md does not name `{base}`."
            ));
        }
    }
    Ok(findings)
}

fn manifests(root: &Path) -> Vec<PathBuf> {
    let children = |dir: &Path| -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        found.sort();
        found
    };
    let first: Vec<PathBuf> = children(root);
    let mut one: Vec<PathBuf> = first
        .iter()
        .map(|dir| dir.join("Cargo.toml"))
        .filter(|it| it.is_file())
        .collect();
    let mut two: Vec<PathBuf> = first
        .iter()
        .flat_map(|dir| children(dir))
        .map(|dir| dir.join("Cargo.toml"))
        .filter(|it| it.is_file())
        .collect();
    one.sort();
    two.sort();
    one.extend(two);
    one
}

fn relative(root: &Path, path: &Path) -> Option<String> {
    let root = root.canonicalize().ok()?;
    let path = path.canonicalize().ok()?;
    path.strip_prefix(&root)
        .ok()
        .map(|it| it.to_string_lossy().replace('\\', "/"))
}

fn cargo_findings(root: &Path) -> Result<Vec<String>, String> {
    let globs = bsl_globs(root)?;
    let mut findings = Vec::new();
    for manifest in manifests(root) {
        let dir = manifest.parent().expect("a manifest has a directory");
        let Some(crate_path) = relative(root, dir) else {
            continue;
        };
        if globs.iter().any(|glob| under(&crate_path, glob)) {
            continue;
        }
        let Ok(doc) = fs::read_to_string(&manifest)
            .unwrap_or_default()
            .parse::<Table>()
        else {
            continue;
        };
        let mut tables: Vec<&Table> = DEPENDENCY_TABLES
            .iter()
            .filter_map(|name| doc.get(*name).and_then(Value::as_table))
            .collect();
        if let Some(targets) = doc.get("target").and_then(Value::as_table) {
            for target in targets.values().filter_map(Value::as_table) {
                tables.extend(
                    DEPENDENCY_TABLES
                        .iter()
                        .filter_map(|name| target.get(*name).and_then(Value::as_table)),
                );
            }
        }
        for table in tables {
            for (name, spec) in table {
                let Some(path) = spec
                    .as_table()
                    .and_then(|it| it.get("path"))
                    .and_then(Value::as_str)
                else {
                    continue;
                };
                let Some(dependency) = relative(root, &dir.join(path)) else {
                    continue;
                };
                if globs.iter().any(|glob| under(&dependency, glob)) {
                    findings.push(format!(
                        "{crate_path} is Apache-2.0 and depends on {name} at {dependency}, which is BSL. \
                         Move the shared code into an Apache crate, or keep the dependency out of the platform."
                    ));
                }
            }
        }
    }
    Ok(findings)
}

fn android_findings(root: &Path) -> Vec<String> {
    let build = fs::read_to_string(root.join("android/core/build.gradle.kts")).unwrap_or_default();
    if build.contains("project(\":app\")") {
        vec![
            "android/core is Apache-2.0 and depends on :app, which is BSL. Keep :app out of :core."
                .to_string(),
        ]
    } else {
        Vec::new()
    }
}

fn findings(root: &Path) -> Result<Vec<String>, String> {
    let mut found = license_text_findings(root)?;
    found.extend(map_findings(root)?);
    found.extend(cargo_findings(root)?);
    found.extend(android_findings(root));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(core_deps: &str, android_core: &str, licensing: Option<&str>) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let root = dir.path();
        let write = |relative: &str, text: &str| {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
            fs::write(path, text).expect("the file");
        };
        for id in ["Apache-2.0", BSL] {
            write(&format!("LICENSES/{id}.txt"), "text");
        }
        write(
            "REUSE.toml",
            &format!(
                "version = 1\n[[annotations]]\npath = \"**\"\nSPDX-License-Identifier = \"Apache-2.0\"\n\
                 [[annotations]]\npath = [\"linux/**\"]\nSPDX-License-Identifier = \"{BSL}\"\n"
            ),
        );
        write(
            "LICENSING.md",
            licensing.unwrap_or("The Linux app: `linux/`."),
        );
        write(
            "linux/Cargo.toml",
            "[package]\nname = \"whelk-linux\"\n[dependencies]\nwhelk-core = { path = \"../whelk-core\" }\n",
        );
        write(
            "whelk-core/Cargo.toml",
            &format!("[package]\nname = \"whelk-core\"\n[dependencies]\n{core_deps}"),
        );
        write("android/core/build.gradle.kts", android_core);
        dir
    }

    fn count(core_deps: &str, android_core: &str, licensing: Option<&str>) -> usize {
        let dir = fixture(core_deps, android_core, licensing);
        findings(dir.path()).expect("the fixture reads").len()
    }

    #[test]
    fn the_good_tree_passes_and_an_app_may_depend_on_the_core() {
        assert_eq!(count("", "", None), 0);
    }

    #[test]
    fn the_core_depending_on_the_app_is_caught() {
        assert_eq!(count("ui = { path = \"../linux\" }\n", "", None), 1);
    }

    #[test]
    fn a_core_dev_dependency_on_the_app_is_caught() {
        assert_eq!(
            count(
                "\n[dev-dependencies]\nui = { path = \"../linux\" }\n",
                "",
                None
            ),
            1
        );
    }

    #[test]
    fn the_android_core_depending_on_the_app_is_caught() {
        assert_eq!(count("", "implementation(project(\":app\"))", None), 1);
    }

    #[test]
    fn a_bsl_path_missing_from_licensing_md_is_caught() {
        assert_eq!(count("", "", Some("nothing")), 1);
    }

    #[test]
    fn a_license_with_no_text_is_caught() {
        let dir = fixture("", "", None);
        fs::remove_file(dir.path().join(format!("LICENSES/{BSL}.txt"))).expect("the text exists");
        assert_eq!(findings(dir.path()).expect("the fixture reads").len(), 1);
    }
}
