use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::args::plain_run;
use super::text::{
    files_under, is_py_space, plain, py_strip, read_text, read_text_lossy, relative, split_lines,
};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "lint-unused-deps";
const RUST_DIRS: [&str; 4] = ["src", "tests", "benches", "examples"];

static DEP_TABLES: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r"^\[(dependencies|dev-dependencies|build-dependencies|target\.[^\]]+\.(?:dev-|build-)?dependencies)\]\s*$",
    )
});
static DEP_LINE: LazyLock<Regex> = LazyLock::new(|| plain(r"^([A-Za-z0-9_-]+)\s*=\s*(.*)$"));
static ALLOW: LazyLock<Regex> = LazyLock::new(|| plain(r"#\s*unused-deps:\s*ok\s*,\s*(\S.*)$"));
static BARE_ALLOW: LazyLock<Regex> = LazyLock::new(|| plain(r"#\s*unused-deps:\s*ok\s*$"));

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run(GATE, args) {
        return Outcome::usage(problem);
    }
    let manifests = match tracked_manifests(tree) {
        Ok(manifests) => manifests,
        Err(problem) => return Outcome::refuse(vec![problem]),
    };
    let found = match findings(&tree.root, &manifests) {
        Ok(found) => found,
        Err(problem) => return Outcome::refuse(vec![problem]),
    };
    if found.is_empty() {
        return Outcome::pass(vec![format!(
            "every declared dependency is named in its crate ({} manifests read).",
            manifests.len()
        )]);
    }
    let count = found.len();
    let mut lines: Vec<String> = found
        .into_iter()
        .map(|line| format!("::error::{line}"))
        .collect();
    lines.push(String::new());
    lines.push(format!(
        "{count} declared dependenc{} nothing links.",
        if count == 1 { "y" } else { "ies" }
    ));
    Outcome::fail(lines)
}

fn tracked_manifests(tree: &Tree) -> Result<Vec<PathBuf>, String> {
    let mut found: Vec<PathBuf> = tree
        .tracked()?
        .iter()
        .filter(|path| {
            (*path == "Cargo.toml" || path.ends_with("/Cargo.toml")) && !path.contains("/target/")
        })
        .map(|path| tree.path(path))
        .collect();
    found.sort();
    found.dedup();
    Ok(found)
}

struct Declared {
    name: String,
    allowance: Option<String>,
    table: String,
}

fn declared(text: &str) -> Vec<Declared> {
    let mut rows = Vec::new();
    let mut table: Option<String> = None;
    for raw in split_lines(text) {
        let line = raw.trim_end_matches(is_py_space);
        if line.starts_with('[') {
            table = DEP_TABLES.captures(line).map(|hit| hit[1].to_string());
            continue;
        }
        let Some(current) = &table else {
            continue;
        };
        if line.is_empty() || line.trim_start_matches(is_py_space).starts_with('#') {
            continue;
        }
        let Some(hit) = DEP_LINE.captures(line) else {
            continue;
        };
        let rest = &hit[2];
        let allowance = match ALLOW.captures(rest) {
            Some(allowed) => Some(py_strip(&allowed[1]).to_string()),
            None if BARE_ALLOW.is_match(rest) => Some(String::new()),
            None => None,
        };
        rows.push(Declared {
            name: hit[1].to_string(),
            allowance,
            table: current.clone(),
        });
    }
    rows
}

fn rust_text(krate: &Path) -> String {
    let mut parts = Vec::new();
    for directory in RUST_DIRS {
        for path in files_under(&krate.join(directory), &|name| name.ends_with(".rs")) {
            parts.push(read_text_lossy(&path).unwrap_or_default());
        }
    }
    let build = krate.join("build.rs");
    if build.exists() {
        parts.push(read_text_lossy(&build).unwrap_or_default());
    }
    parts.join("\n")
}

fn findings_for(manifest: &Path, root: &Path) -> Result<Vec<String>, String> {
    let krate = manifest.parent().expect("a manifest has a directory");
    let text = rust_text(krate);
    let shown = relative(root, manifest);
    let crate_shown = match relative(root, krate) {
        empty if empty.is_empty() => ".".to_string(),
        other => other,
    };
    let mut out = Vec::new();
    for row in declared(&read_text(manifest)?) {
        let ident = row.name.replace('-', "_");
        match row.allowance.as_deref() {
            Some("") => {
                out.push(format!(
                    "{shown}: `{}` is marked `unused-deps: ok` with no reason. \
                     Say what it is for, or remove it.",
                    row.name
                ));
                continue;
            }
            Some(_) => continue,
            None => {}
        }
        if plain(&format!(r"\b{}\b", regex::escape(&ident))).is_match(&text) {
            continue;
        }
        out.push(format!(
            "{shown}: `{}` ([{}]) is declared and nothing in {crate_shown}/ names `{ident}`. \
             Remove it, or if it is taken for a side effect, add `# unused-deps: ok, <why>` on its line.",
            row.name, row.table
        ));
    }
    Ok(out)
}

fn findings(root: &Path, manifests: &[PathBuf]) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    for manifest in manifests {
        found.extend(findings_for(manifest, root)?);
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    #[test]
    fn a_dead_dependency_and_a_bare_allowance_are_caught_and_nothing_else() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let root = dir.path();
        let write = |relative: &str, text: &str| {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
            fs::write(path, text).expect("the file");
        };
        write(
            "thing/Cargo.toml",
            "[package]\nname = \"thing\"\n\n[dependencies]\n\
             serde_json = \"1\"\n\
             dead-weight = \"1\"\n\
             openssl = { version = \"0.10\", features = [\"vendored\"] } # unused-deps: ok, links libssl for the release build\n\
             bare = \"1\" # unused-deps: ok\n\
             \n[dev-dependencies]\n\
             tempfile = \"3\"\n\
             \n[target.'cfg(unix)'.dependencies]\n\
             libc = \"0.2\"\n",
        );
        write(
            "thing/src/lib.rs",
            "pub fn f() -> serde_json::Value { serde_json::json!({}) }\n#[cfg(unix)] extern crate libc;\n",
        );
        write(
            "thing/tests/t.rs",
            "#[test] fn t() { let _ = tempfile::tempdir(); }\n",
        );
        for args in [vec!["init", "-q"], vec!["add", "-A"]] {
            let status = Command::new("git")
                .arg("-C")
                .arg(root)
                .args(&args)
                .env_remove("GIT_DIR")
                .env_remove("GIT_INDEX_FILE")
                .env_remove("GIT_WORK_TREE")
                .status()
                .expect("git runs");
            assert!(status.success());
        }
        let tree = Tree::at(root.to_path_buf());
        let manifests = tracked_manifests(&tree).expect("git answers");
        let found = findings(root, &manifests).expect("the fixture reads");
        let mut names: Vec<&str> = found
            .iter()
            .map(|line| line.split('`').nth(1).unwrap_or(""))
            .collect();
        names.sort();
        assert_eq!(names, vec!["bare", "dead-weight"], "{found:?}");
        let bare = found
            .iter()
            .find(|line| line.contains("`bare`"))
            .expect("a bare finding");
        assert!(bare.contains("no reason"), "{bare}");
        let dead = found
            .iter()
            .find(|line| line.contains("`dead-weight`"))
            .expect("a dead finding");
        assert_eq!(
            dead,
            "thing/Cargo.toml: `dead-weight` ([dependencies]) is declared and nothing in thing/ names `dead_weight`. \
             Remove it, or if it is taken for a side effect, add `# unused-deps: ok, <why>` on its line."
        );
    }

    #[test]
    fn a_root_manifest_names_its_crate_as_the_current_directory() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        fs::write(
            dir.path().join("Cargo.toml"),
            "[dependencies]\nunused = \"1\"\n",
        )
        .expect("the file");
        let found = findings_for(&dir.path().join("Cargo.toml"), dir.path()).expect("it reads");
        assert!(
            found[0].contains("nothing in ./ names `unused`"),
            "{found:?}"
        );
    }
}
