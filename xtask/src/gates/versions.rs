use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use toml::{Table, Value};

use super::args::{parse, self_test_moved};
use super::pyvalue::{py_str, truthy};
use super::text::{plain, py_repr, read_text};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "lint-versions";
const MANIFEST: &str = "whelk-release.toml";
const TOOLCHAIN: &str = "rust-toolchain.toml";
const DOCKERFILES: [&str; 1] = ["whelk-server/Dockerfile"];
const SKIP: [&str; 5] = ["target", "build", "node_modules", ".git", ".claude"];

static SEMVER: LazyLock<Regex> = LazyLock::new(|| plain(r"^\d+\.\d+\.\d+\n?\z"));
static MARKETING: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"(?m)^\s*MARKETING_VERSION:\s*"([^"]+)""#));
static VERSION_NAME: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"(?m)^\s*versionName\s*=\s*"([^"]+)""#));
static CHANNEL: LazyLock<Regex> = LazyLock::new(|| plain(r#"channel\s*=\s*"([^"]+)""#));
static RUST_BASE: LazyLock<Regex> = LazyLock::new(|| {
    plain(r"(?m)^FROM\s+(?:--platform=\S+\s+)?(?:docker\.io/library/)?rust:(\S+)")
});
static STAGE: LazyLock<Regex> = LazyLock::new(|| plain(r"(?mi)^FROM\s+.*\s+AS\s+(\S+)\s*$"));
static BASE: LazyLock<Regex> = LazyLock::new(|| plain(r"(?m)^FROM\s+(?:--platform=\S+\s+)?(\S+)"));
static VARIABLE: LazyLock<Regex> = LazyLock::new(|| plain(r"\$\{[^}]*\}"));

const CLOSING: [&str; 6] = [
    "",
    "Each artifact declares its own version in its own file, and whelk-release.toml",
    "records them together. Change the artifact, then record it here.",
    "",
    "Every version is a semantic version: three numeric components. The version is",
    "the build number, <build>.0.0, and the tag names the build (ADR-0175).",
];

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    let parsed = match parse(GATE, args, &["--print"], &["--self-test"]) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    match parsed.value("--print") {
        Some(name) if !name.is_empty() => return print_version(&tree.root, name),
        _ => {}
    }
    if parsed.flag("--self-test") {
        return Outcome::usage(self_test_moved(GATE));
    }
    check(&tree.root)
}

fn load_manifest(root: &Path) -> Result<Table, String> {
    let text = read_text(&root.join(MANIFEST))?;
    text.parse::<Table>().map_err(|error| {
        format!("{MANIFEST} is not valid TOML: {error}. Fix the file, then run the gate again.")
    })
}

fn version_finding(name: &str, source: &str, actual: &str) -> Option<String> {
    if !SEMVER.is_match(actual) {
        return Some(format!(
            "{name}: {source} declares {actual}, which is not a semantic version. \
             Give it three numeric components, e.g. {actual}.0"
        ));
    }
    None
}

enum Manifest {
    Unreadable,
    Parsed(Table),
}

fn cargo_manifest(source: &Path) -> Manifest {
    match std::fs::read_to_string(source)
        .ok()
        .and_then(|text| text.parse::<Table>().ok())
    {
        Some(table) => Manifest::Parsed(table),
        None => Manifest::Unreadable,
    }
}

fn package_version(source: &Path) -> Option<Value> {
    match cargo_manifest(source) {
        Manifest::Parsed(table) => table
            .get("package")
            .and_then(Value::as_table)
            .and_then(|package| package.get("version"))
            .cloned(),
        Manifest::Unreadable => None,
    }
}

fn declared_version(source: &Path) -> Option<String> {
    if !source.exists() {
        return None;
    }
    let name = source.file_name()?.to_string_lossy();
    if name == "Cargo.toml" {
        return match package_version(source)? {
            Value::String(version) => Some(version),
            _ => None,
        };
    }
    let pattern: &Regex = match name.as_ref() {
        "project.yml" => &MARKETING,
        "build.gradle.kts" => &VERSION_NAME,
        _ => return None,
    };
    let text = read_text(source).ok()?;
    let found: BTreeSet<&str> = pattern
        .captures_iter(&text)
        .map(|found| found.get(1).map_or("", |group| group.as_str()))
        .collect();
    if found.len() == 1 {
        found.into_iter().next().map(str::to_string)
    } else {
        None
    }
}

fn inherits_workspace_version(cargo: &Path) -> bool {
    if !cargo.exists() {
        return false;
    }
    matches!(
        package_version(cargo),
        Some(Value::Table(version)) if version.get("workspace") == Some(&Value::Boolean(true))
    )
}

fn crates_in_tree(root: &Path) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    walk(root, &mut Vec::new(), &mut found);
    found.sort();
    found
}

fn walk(dir: &Path, parts: &mut Vec<String>, found: &mut Vec<Vec<String>>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_dir {
            if SKIP.contains(&name.as_str()) {
                continue;
            }
            parts.push(name);
            walk(&entry.path(), parts, found);
            parts.pop();
        } else if name == "Cargo.toml" {
            let path = entry.path();
            if declared_version(&path).is_some() || inherits_workspace_version(&path) {
                let mut relative = parts.clone();
                relative.push(name);
                found.push(relative);
            }
        }
    }
}

fn normalized(source: &str) -> Vec<String> {
    source
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .map(str::to_string)
        .collect()
}

fn pinned_toolchain(root: &Path) -> Option<String> {
    let text = read_text(&root.join(TOOLCHAIN)).ok()?;
    CHANNEL.captures(&text).map(|found| found[1].to_string())
}

fn label(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(relative) => relative.to_string_lossy().into_owned(),
        Err(_) => path.to_string_lossy().into_owned(),
    }
}

fn toolchain_findings(root: &Path, dockerfiles: &[PathBuf]) -> Vec<String> {
    let Some(channel) = pinned_toolchain(root) else {
        return vec!["rust-toolchain.toml names no channel".to_string()];
    };
    let mut findings = Vec::new();
    for dockerfile in dockerfiles {
        let Ok(text) = read_text(dockerfile) else {
            continue;
        };
        let name = label(root, dockerfile);
        let tags: Vec<&str> = RUST_BASE
            .captures_iter(&text)
            .map(|found| found.get(1).map_or("", |group| group.as_str()))
            .collect();
        if tags.is_empty() {
            findings.push(format!("{name} builds without a rust: base image"));
            continue;
        }
        for tag in tags {
            let version = tag.split('@').next().unwrap_or("");
            if version.split('-').next().unwrap_or("") != channel {
                findings.push(format!(
                    "{name} builds on rust:{tag}, but rust-toolchain.toml pins {channel}"
                ));
            }
        }
        findings.extend(unpinned_bases(&name, &text));
    }
    findings
}

fn is_stage(image: &str, stages: &[&str]) -> bool {
    if stages.contains(&image) {
        return true;
    }
    if !image.contains("${") {
        return false;
    }
    let mut shape = String::from("^(?:");
    let mut last = 0;
    for variable in VARIABLE.find_iter(image) {
        shape.push_str(&regex::escape(&image[last..variable.start()]));
        shape.push_str(".+");
        last = variable.end();
    }
    shape.push_str(&regex::escape(&image[last..]));
    shape.push_str(")$");
    let Ok(shape) = Regex::new(&shape) else {
        return false;
    };
    stages.iter().any(|stage| shape.is_match(stage))
}

fn unpinned_bases(name: &str, text: &str) -> Vec<String> {
    let stages: Vec<&str> = STAGE
        .captures_iter(text)
        .map(|found| found.get(1).map_or("", |group| group.as_str()))
        .collect();
    BASE.captures_iter(text)
        .map(|found| found.get(1).map_or("", |group| group.as_str()))
        .filter(|image| {
            !(image.starts_with('$')
                || image.contains("@sha256:")
                || *image == "scratch"
                || is_stage(image, &stages))
        })
        .map(|image| {
            format!(
                "{name} builds on {image} with no digest, so two builds of one commit can differ. \
                 Pin it: `docker buildx imagetools inspect {image}` prints the digest."
            )
        })
        .collect()
}

fn artifact_findings(root: &Path, artifacts: &Table) -> (Vec<String>, BTreeSet<Vec<String>>) {
    let mut findings = Vec::new();
    let mut listed = BTreeSet::new();
    for (name, entry) in artifacts {
        let entry = entry.as_table();
        let source = entry.and_then(|entry| entry.get("source"));
        let recorded = entry.and_then(|entry| entry.get("version"));
        if !truthy(source) || !truthy(recorded) {
            findings.push(format!("{name}: needs both `version` and `source`"));
            continue;
        }
        let source = py_str(source.expect("a truthy source is present"));
        let recorded_value = recorded.expect("a truthy version is present");
        let recorded = py_str(recorded_value);
        listed.insert(normalized(&source));
        match declared_version(&root.join(&source)) {
            None => findings.push(format!(
                "{name}: could not read one agreed version from {source}, so the manifest's {recorded} \
                 is unchecked. Either the file declares none, or it declares several that disagree, \
                 which is the drift this gate exists to catch."
            )),
            Some(actual) if Some(actual.as_str()) != recorded_value.as_str() => findings.push(
                format!("{name}: {source} declares {actual}, the manifest says {recorded}"),
            ),
            Some(actual) => {
                if let Some(finding) = version_finding(name, &source, &actual) {
                    findings.push(finding);
                }
            }
        }
    }
    (findings, listed)
}

fn findings(root: &Path, manifest: &Table, dockerfiles: &[PathBuf]) -> Vec<String> {
    let mut findings = Vec::new();
    findings.extend(toolchain_findings(root, dockerfiles));
    let empty = Table::new();
    let artifacts = manifest
        .get("artifacts")
        .and_then(Value::as_table)
        .unwrap_or(&empty);
    if artifacts.is_empty() {
        findings.push("the manifest lists no artifacts, so it checks nothing".to_string());
    }
    let (artifact_findings, listed) = artifact_findings(root, artifacts);
    findings.extend(artifact_findings);
    for cargo in crates_in_tree(root) {
        if listed.contains(&cargo) {
            continue;
        }
        let parent = cargo[..cargo.len() - 1].join("/");
        let parent = if parent.is_empty() {
            ".".to_string()
        } else {
            parent
        };
        findings.push(format!(
            "{parent}: declares a version and is not in the manifest. \
             Add it with the version it declares, which from 1.0.0 is the train."
        ));
    }
    findings
}

fn check(root: &Path) -> Outcome {
    if !root.join(MANIFEST).exists() {
        return Outcome::fail(vec![format!(
            "::error::no {MANIFEST}, so nothing describes the release train"
        )]);
    }
    let manifest = match load_manifest(root) {
        Ok(manifest) => manifest,
        Err(problem) => return Outcome::fail(vec![problem]),
    };
    let dockerfiles: Vec<PathBuf> = DOCKERFILES.iter().map(|path| root.join(path)).collect();
    let found = findings(root, &manifest, &dockerfiles);
    if !found.is_empty() {
        let mut lines = vec!["::error::the release manifest disagrees with the tree".to_string()];
        lines.extend(found.iter().map(|finding| format!("  {finding}")));
        lines.extend(CLOSING.iter().map(|line| line.to_string()));
        return Outcome::fail(lines);
    }
    let empty = Table::new();
    let artifacts = manifest
        .get("artifacts")
        .and_then(Value::as_table)
        .unwrap_or(&empty);
    let train = artifacts
        .values()
        .next()
        .and_then(Value::as_table)
        .and_then(|entry| entry.get("version"))
        .map(py_str)
        .unwrap_or_default();
    let channel = pinned_toolchain(root).unwrap_or_else(|| "None".to_string());
    let mut lines = vec![
        format!(
            "==> release train {train}, {} artifacts, all agreeing",
            artifacts.len()
        ),
        format!(
            "  {:<12} {channel} (toolchain, and every Dockerfile builder)",
            "rust"
        ),
    ];
    let mut names: Vec<&String> = artifacts.keys().collect();
    names.sort();
    for name in names {
        let version = artifacts[name]
            .as_table()
            .and_then(|entry| entry.get("version"))
            .map(py_str)
            .unwrap_or_default();
        lines.push(format!("  {name:<12} {version}"));
    }
    Outcome::pass(lines)
}

fn print_version(root: &Path, name: &str) -> Outcome {
    let manifest = match load_manifest(root) {
        Ok(manifest) => manifest,
        Err(problem) => return Outcome::refuse(vec![format!("::error::{problem}")]),
    };
    let empty = Table::new();
    let artifacts = manifest
        .get("artifacts")
        .and_then(Value::as_table)
        .unwrap_or(&empty);
    let Some(entry) = artifacts.get(name) else {
        let mut listed: Vec<&str> = artifacts.keys().map(String::as_str).collect();
        listed.sort();
        return Outcome::refuse(vec![format!(
            "::error::no artifact named {}. The manifest lists: {}",
            py_repr(name),
            listed.join(", ")
        )]);
    };
    let field = |key: &str| {
        entry
            .as_table()
            .and_then(|entry| entry.get(key))
            .map(py_str)
    };
    let (Some(source), Some(recorded)) = (field("source"), field("version")) else {
        return Outcome::refuse(vec![format!(
            "::error::[artifacts.{name}] in {MANIFEST} needs both `version` and `source`, so there is \
             nothing to print. Add the missing key."
        )]);
    };
    let Some(actual) = declared_version(&root.join(&source)) else {
        return Outcome::refuse(vec![format!(
            "::error::{source} declares no single agreed version for {name}, so there is nothing to print."
        )]);
    };
    if actual != recorded {
        return Outcome::refuse(vec![format!(
            "::error::{source} declares {actual} and the manifest says {recorded}. \
             Fix the disagreement rather than reading past it."
        )]);
    }
    Outcome::pass(vec![actual])
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn repo() -> PathBuf {
        crate::tree::repo_root()
            .canonicalize()
            .expect("the repository root")
    }

    fn manifest() -> Table {
        load_manifest(&repo()).expect("the manifest parses")
    }

    fn real_dockerfiles() -> Vec<PathBuf> {
        DOCKERFILES.iter().map(|path| repo().join(path)).collect()
    }

    #[test]
    fn reads_the_apple_version_out_of_project_yml() {
        assert!(declared_version(&repo().join("project.yml")).is_some());
    }

    #[test]
    fn prints_the_apple_version() {
        let outcome = print_version(&repo(), "apple");
        assert!(outcome.ok);
        assert_eq!(outcome.lines.len(), 1);
    }

    #[test]
    fn refuses_an_artifact_the_manifest_does_not_list() {
        let outcome = print_version(&repo(), "nope");
        assert_eq!(outcome.status, 1);
        assert!(outcome.lines.is_empty());
        assert!(outcome.errors[0].starts_with("::error::no artifact named 'nope'."));
    }

    #[test]
    fn semantic_versions() {
        assert!(SEMVER.is_match("1.0.0"));
        assert!(!SEMVER.is_match("1.0"));
        assert!(!SEMVER.is_match("1"));
        assert!(!SEMVER.is_match("1.0.0.1"));
        assert!(!SEMVER.is_match("1.0.0-beta.20260803"));
        assert!(!SEMVER.is_match("1.0.x"));
        assert!(SEMVER.is_match("1.0.0\n"));
    }

    #[test]
    fn every_version_in_the_manifest_is_a_semantic_version() {
        let manifest = manifest();
        let artifacts = manifest["artifacts"].as_table().expect("artifacts");
        assert!(artifacts.values().all(|entry| {
            entry["version"]
                .as_str()
                .is_some_and(|version| SEMVER.is_match(version))
        }));
    }

    #[test]
    fn reads_the_pinned_rust_channel() {
        assert!(pinned_toolchain(&repo()).is_some());
    }

    #[test]
    fn quiet_when_every_dockerfile_matches_the_pin() {
        assert_eq!(
            toolchain_findings(&repo(), &real_dockerfiles()),
            Vec::<String>::new()
        );
    }

    #[test]
    fn base_image_digests() {
        assert!(!unpinned_bases("x", "FROM debian:bookworm-slim\n").is_empty());
        assert!(unpinned_bases("x", "FROM scratch AS binary\n").is_empty());
        assert!(!unpinned_bases("x", "FROM scratchpad:latest\n").is_empty());
        assert!(unpinned_bases("x", "FROM debian:bookworm-slim@sha256:ab\n").is_empty());
        assert!(unpinned_bases(
            "x",
            "FROM debian:bookworm-slim@sha256:ab AS engine-build\nFROM scratch AS engine-prebuilt\nFROM engine-${SOURCE} AS engine\n",
        )
        .is_empty());
        assert!(
            !unpinned_bases("x", "FROM scratch AS engine-build\nFROM other-${SOURCE}\n").is_empty()
        );
    }

    #[test]
    fn loud_when_a_dockerfile_drifts_off_the_pin() {
        let real = fs::read_to_string(&real_dockerfiles()[0]).expect("the server Dockerfile");
        let drift = plain(r"(?m)^FROM(\s+(?:--platform=\S+\s+)?(?:docker\.io/library/)?)rust:\S+");
        let drifted_text = drift.replace(&real, "FROM${1}rust:9.9.9-slim").into_owned();
        assert_ne!(drifted_text, real);
        let dir = tempfile::tempdir().expect("a temporary directory");
        let drifted = dir.path().join("Dockerfile");
        fs::write(&drifted, drifted_text).expect("the drifted file");
        let mut dockerfiles = real_dockerfiles();
        dockerfiles.push(drifted);
        assert!(!toolchain_findings(&repo(), &dockerfiles).is_empty());
    }

    #[test]
    fn reads_the_android_and_crate_versions() {
        assert!(declared_version(&repo().join("android/app/build.gradle.kts")).is_some());
        assert!(declared_version(&repo().join("whelk-core/Cargo.toml")).is_some());
    }

    #[test]
    fn cargo_manifests() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let cargo = dir.path().join("Cargo.toml");
        fs::write(
            &cargo,
            "[package]\nname = \"x\"\nversion = \"0.0.1\"\n\n[dependencies.rmcp]\nversion = \"2.2.0\"\nfeatures = [\"client\"]\n",
        )
        .expect("the manifest");
        assert_eq!(declared_version(&cargo).as_deref(), Some("0.0.1"));
        let inherited = dir.path().join("inherited/Cargo.toml");
        fs::create_dir(dir.path().join("inherited")).expect("the directory");
        fs::write(
            &inherited,
            "[package]\nname = \"y\"\nversion.workspace = true\n",
        )
        .expect("the manifest");
        assert_eq!(declared_version(&inherited), None);
        assert!(inherits_workspace_version(&inherited));
    }

    #[test]
    fn reports_none_for_a_file_it_has_no_pattern_for() {
        assert_eq!(declared_version(&repo().join("README.md")), None);
    }

    #[test]
    fn project_yml_declarations_must_agree() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let project = dir.path().join("project.yml");
        fs::write(
            &project,
            "settings:\n  base:\n    MARKETING_VERSION: \"1.0\"\ntargets:\n  Widgets:\n    settings:\n      base:\n        MARKETING_VERSION: \"0.9\"\n",
        )
        .expect("the file");
        assert_eq!(declared_version(&project), None);
        fs::write(
            &project,
            "    MARKETING_VERSION: \"1.0\"\n      MARKETING_VERSION: \"1.0\"\n",
        )
        .expect("the file");
        assert_eq!(declared_version(&project).as_deref(), Some("1.0"));
    }

    #[test]
    fn finds_every_crate_in_the_tree() {
        assert!(crates_in_tree(&repo()).len() >= 4);
    }

    #[test]
    fn a_version_must_be_a_semantic_version() {
        for version in ["2113.0.0", "2026.11.2", "1.0.0", "2200.0.0"] {
            assert!(
                version_finding("apple", "Whelk/Info.plist", version).is_none(),
                "{version}"
            );
        }
        for version in ["2113", "2113.0", "2026.10", "2113.0.0.0", "2113.0.x"] {
            assert!(
                version_finding("apple", "Whelk/Info.plist", version).is_some(),
                "{version}"
            );
        }
    }

    #[test]
    fn the_manifest_agrees_with_the_tree_right_now() {
        let outcome = check(&repo());
        assert!(outcome.ok, "{:#?}", outcome.lines);
    }

    #[test]
    fn unlisted_crates_sort_by_path_component() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        for crate_dir in ["a-b", "a/b"] {
            fs::create_dir_all(dir.path().join(crate_dir)).expect("the directory");
            fs::write(
                dir.path().join(crate_dir).join("Cargo.toml"),
                "[package]\nname = \"x\"\nversion = \"1.0.0\"\n",
            )
            .expect("the manifest");
        }
        let found: Vec<String> = crates_in_tree(dir.path())
            .iter()
            .map(|parts| parts.join("/"))
            .collect();
        assert_eq!(found, vec!["a/b/Cargo.toml", "a-b/Cargo.toml"]);
    }
}
