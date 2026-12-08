use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use toml::{Table, Value};

use super::args;
use super::text::{files_under, plain, read_text, read_text_lossy, relative};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "build-xcode-filelists";
const OUT: &str = "scripts/xcfilelists";
const WORKSPACE_FILES: [&str; 3] = ["Cargo.toml", "Cargo.lock", ".cargo/config.toml"];

static INCLUDE: LazyLock<Regex> =
    LazyLock::new(|| plain(r#"include_(?:str|bytes)!\(\s*"([^"]+)""#));

pub struct Spec {
    crate_dir: Option<&'static str>,
    extra: &'static [&'static str],
}

const LISTS: [(&str, Spec); 2] = [
    (
        "whelk-terminal-client.xcfilelist",
        Spec {
            crate_dir: Some("whelk-cli"),
            extra: &["scripts/build-whelk-tui.sh"],
        },
    ),
    (
        "wireguard-go.xcfilelist",
        Spec {
            crate_dir: None,
            extra: &["scripts/build-wireguard-go.sh", "project.yml"],
        },
    ),
];

fn normpath(path: &Path) -> PathBuf {
    let mut parts: Vec<Component> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                Some(Component::RootDir) => {}
                _ => parts.push(component),
            },
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return PathBuf::from(".");
    }
    parts.iter().collect()
}

fn posix(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn manifest(root: &Path, crate_dir: &str) -> Result<Table, String> {
    let path = root.join(crate_dir).join("Cargo.toml");
    read_text(&path)?.parse::<Table>().map_err(|error| {
        format!(
            "{} is not valid TOML: {error}. Fix it, then run the generator again.",
            path.display()
        )
    })
}

fn path_deps(root: &Path, crate_dir: &str) -> Result<Vec<String>, String> {
    let manifest = manifest(root, crate_dir)?;
    let table = |parent: &Table, key: &str| parent.get(key).and_then(Value::as_table).cloned();
    let mut tables: Vec<Table> = vec![
        table(&manifest, "dependencies").unwrap_or_default(),
        table(&manifest, "build-dependencies").unwrap_or_default(),
    ];
    if let Some(targets) = manifest.get("target").and_then(Value::as_table) {
        for target in targets.values().filter_map(Value::as_table) {
            tables.push(table(target, "dependencies").unwrap_or_default());
            tables.push(table(target, "build-dependencies").unwrap_or_default());
        }
    }
    let mut found = Vec::new();
    for spec in tables.iter().flat_map(|table| table.values()) {
        if let Some(path) = spec.get("path").and_then(Value::as_str) {
            found.push(posix(&normpath(&Path::new(crate_dir).join(path))));
        }
    }
    Ok(found)
}

fn crate_closure(root: &Path, start: &str) -> Result<Vec<String>, String> {
    let mut seen: Vec<String> = Vec::new();
    let mut todo = vec![start.to_string()];
    while let Some(crate_dir) = todo.pop() {
        if seen.contains(&crate_dir) {
            continue;
        }
        todo.extend(path_deps(root, &crate_dir)?);
        seen.push(crate_dir);
    }
    seen.sort();
    Ok(seen)
}

fn relpath(target: &Path, root: &Path) -> String {
    let target: Vec<Component> = target.components().collect();
    let base: Vec<Component> = root.components().collect();
    let shared = target
        .iter()
        .zip(&base)
        .take_while(|(left, right)| left == right)
        .count();
    let mut parts: Vec<String> = vec!["..".to_string(); base.len() - shared];
    parts.extend(
        target[shared..]
            .iter()
            .map(|part| part.as_os_str().to_string_lossy().into_owned()),
    );
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

fn crate_files(root: &Path, crate_dir: &str) -> Result<BTreeSet<String>, String> {
    let base = root.join(crate_dir);
    let mut files = BTreeSet::from([format!("{crate_dir}/Cargo.toml")]);
    if base.join("build.rs").is_file() {
        files.insert(format!("{crate_dir}/build.rs"));
    }
    for path in files_under(&base.join("src"), &|_| true) {
        files.insert(relative(root, &path));
        if path.extension().is_some_and(|ext| ext == "rs") {
            let text = read_text_lossy(&path)?;
            for found in INCLUDE.captures_iter(&text) {
                let parent = path.parent().unwrap_or(root);
                let target = normpath(&parent.join(&found[1]));
                if target.is_file() {
                    files.insert(relpath(&target, &normpath(root)));
                }
            }
        }
    }
    Ok(files)
}

fn render(root: &Path, spec: &Spec) -> Result<String, String> {
    let mut files: BTreeSet<String> = spec.extra.iter().map(|name| name.to_string()).collect();
    if let Some(crate_dir) = spec.crate_dir {
        files.extend(
            WORKSPACE_FILES
                .iter()
                .filter(|name| root.join(name).is_file())
                .map(|name| name.to_string()),
        );
        for member in crate_closure(root, crate_dir)? {
            files.extend(crate_files(root, &member)?);
        }
    }
    Ok(files
        .iter()
        .map(|name| format!("$(SRCROOT)/{name}\n"))
        .collect())
}

fn generate(root: &Path, lists: &[(&str, Spec)], check: bool) -> Result<Outcome, String> {
    let mut stale = Vec::new();
    let mut lines = Vec::new();
    for (name, spec) in lists {
        let target = root.join(OUT).join(name);
        let want = render(root, spec)?;
        let have = if target.is_file() {
            Some(read_text(&target)?)
        } else {
            None
        };
        if have.as_deref() == Some(want.as_str()) {
            continue;
        }
        if check {
            stale.push(*name);
        } else {
            std::fs::create_dir_all(root.join(OUT))
                .and_then(|()| std::fs::write(&target, &want))
                .map_err(|error| {
                    format!("{OUT}/{name} cannot be written: {error}. Check its permissions, then run it again.")
                })?;
            lines.push(format!("wrote {OUT}/{name}"));
        }
    }
    if !stale.is_empty() {
        lines.push(format!(
            "{} in {OUT} no longer list the files the Xcode build scripts read. Run xtask {GATE} and commit the result.",
            stale.join(", ")
        ));
        return Ok(Outcome::fail(lines));
    }
    if check {
        lines.push("Xcode build input lists are current.".to_string());
    }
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
    generate(&tree.root, &LISTS, parsed.flag("--check"))
        .unwrap_or_else(|problem| Outcome::refuse(vec![problem]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, relative: &str, text: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }

    #[test]
    fn the_list_follows_path_dependencies_and_included_files() {
        let scratch = tempfile::tempdir().expect("tempdir");
        let root = scratch.path();
        write(
            root,
            "app/Cargo.toml",
            "[package]\nname = \"app\"\n[dependencies]\nlib = { path = \"../lib\" }\n",
        );
        write(
            root,
            "lib/Cargo.toml",
            "[package]\nname = \"lib\"\n[dependencies]\n\n",
        );
        write(
            root,
            "lib/src/lib.rs",
            "const X: &str = include_str!(\"../../assets/x.txt\");\n",
        );
        write(root, "app/src/main.rs", "fn main() {}\n");
        write(root, "app/tests/t.rs", "");
        write(root, "assets/x.txt", "x");
        write(root, "Cargo.lock", "");
        let spec = Spec {
            crate_dir: Some("app"),
            extra: &["build.sh"],
        };
        let listed: Vec<String> = render(root, &spec)
            .expect("renders")
            .lines()
            .map(str::to_string)
            .collect();
        assert_eq!(
            listed,
            vec![
                "$(SRCROOT)/Cargo.lock",
                "$(SRCROOT)/app/Cargo.toml",
                "$(SRCROOT)/app/src/main.rs",
                "$(SRCROOT)/assets/x.txt",
                "$(SRCROOT)/build.sh",
                "$(SRCROOT)/lib/Cargo.toml",
                "$(SRCROOT)/lib/src/lib.rs",
            ]
        );
        std::fs::create_dir_all(root.join(OUT)).expect("mkdir");
        let lists = [(
            "t.xcfilelist",
            Spec {
                crate_dir: Some("app"),
                extra: &[],
            },
        )];
        assert!(
            !generate(root, &lists, true).expect("runs").ok,
            "a missing list must fail --check"
        );
        assert!(generate(root, &lists, false).expect("runs").ok);
        assert!(generate(root, &lists, true).expect("runs").ok);
        write(root, "lib/src/new.rs", "");
        assert!(
            !generate(root, &lists, true).expect("runs").ok,
            "a new source file must fail --check"
        );
    }

    #[test]
    fn paths_normalize_the_way_python_does() {
        assert_eq!(
            posix(&normpath(Path::new("whelk-cli/../whelk-core"))),
            "whelk-core"
        );
        assert_eq!(posix(&normpath(Path::new("a/./b/../../c"))), "c");
        assert_eq!(relpath(Path::new("/r/a/b"), Path::new("/r")), "a/b");
        assert_eq!(relpath(Path::new("/x/y"), Path::new("/r")), "../x/y");
    }
}
