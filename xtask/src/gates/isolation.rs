use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::args::plain_run;
use super::text::{files_under, is_py_space, plain, py_strip, read_text, relative, split_lines};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "lint-isolation";
const UNANNOTATED_CALLBACK_APIS: [&str; 3] = [
    "SFSpeechRecognizer.requestAuthorization",
    "AVAudioApplication.requestRecordPermission",
    "AVAudioSession.sharedInstance().requestRecordPermission",
];
const HOME: &str = "Whelk/Support/MediaAuthorization.swift";
const MODULE_CONFIG: [(&str, &str, Option<&str>); 3] = [
    ("WhelkKit/Sources/", "WhelkKit/Package.swift", None),
    ("WhelkSSH/Sources/", "WhelkSSH/Package.swift", None),
    ("Whelk/", "project.yml", Some("Whelk")),
];
const SEARCH_ROOTS: [&str; 3] = ["Whelk", "WhelkKit/Sources", "WhelkSSH/Sources"];
const PRUNED: [&str; 3] = [".build", "build", "DerivedData"];

static DEFAULT_ISOLATION: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r#"SWIFT_DEFAULT_ACTOR_ISOLATION\s*[:=]\s*["']?MainActor|defaultIsolation\s*\(\s*MainActor\.self|defaultIsolation\s*:\s*MainActor\.self"#,
    )
});

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run(GATE, args) {
        return Outcome::usage(problem);
    }
    let home = tree.path(HOME);
    if !home.is_file() {
        return Outcome::refuse(vec![
            format!("error: {HOME} is missing."),
            "  It is where these callbacks are allowed to live. If it was renamed,".to_string(),
            "  update HOME in xtask/src/gates/isolation.rs and keep the new file free of isolation.".to_string(),
        ]);
    }
    match findings(&tree.root) {
        Ok(found) => report(found),
        Err(problem) => Outcome::refuse(vec![problem]),
    }
}

fn rstrip(text: &str) -> &str {
    text.trim_end_matches(is_py_space)
}

fn governs_target(text: &str, line_number: usize, target: &str) -> bool {
    let lines = split_lines(text);
    let Some(start) = lines.iter().position(|line| rstrip(line) == "targets:") else {
        return true;
    };
    if line_number - 1 < start {
        return true;
    }
    let end = (start + 1..lines.len())
        .find(|index| {
            let line = lines[*index];
            line.chars().next().is_some_and(|first| !is_py_space(first))
                && rstrip(line).ends_with(':')
        })
        .unwrap_or(lines.len());
    if line_number > end {
        return false;
    }
    let mut index = line_number as isize - 2;
    while index > start as isize {
        let line = lines[index as usize];
        let stripped = py_strip(line);
        if line.starts_with("  ") && !line.starts_with("   ") && stripped.ends_with(':') {
            return &stripped[..stripped.len() - 1] == target;
        }
        index -= 1;
    }
    false
}

fn is_comment(line: &str) -> bool {
    let stripped = py_strip(line);
    stripped.starts_with("//") || stripped.starts_with('*')
}

fn xcconfigs(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(root, &mut found);
    found.sort();
    found
}

fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if PRUNED.contains(&name.as_str()) || name.contains(".xcodeproj") {
            continue;
        }
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            walk(&path, found);
        } else if name.ends_with(".xcconfig") && path.is_file() {
            found.push(path);
        }
    }
}

fn swift_files(root: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    for base in SEARCH_ROOTS {
        let directory = root.join(base);
        if !directory.is_dir() {
            continue;
        }
        for path in files_under(&directory, &|name| name.ends_with(".swift")) {
            let posix = relative(root, &path);
            let name = path
                .file_name()
                .map(|it| it.to_string_lossy().into_owned())
                .unwrap_or_default();
            if format!("/{posix}").contains("/Tests/") || name.ends_with("Tests.swift") {
                continue;
            }
            found.push((path, posix));
        }
    }
    found
}

type Finding = (String, usize, String);

fn home_findings(root: &Path) -> Result<Vec<Finding>, String> {
    let text = read_text(&root.join(HOME))?;
    Ok(split_lines(&text)
        .into_iter()
        .enumerate()
        .filter(|(_, line)| !is_comment(line) && line.contains("@MainActor"))
        .map(|(index, _)| {
            (
                HOME.to_string(),
                index + 1,
                "the permission bridge must carry no actor isolation; \
                 a callback written here would inherit it"
                    .to_string(),
            )
        })
        .collect())
}

fn setting_findings(root: &Path) -> Result<Vec<Finding>, String> {
    let owns: Vec<(PathBuf, String, Option<&str>)> = MODULE_CONFIG
        .iter()
        .filter(|(prefix, _, _)| HOME.starts_with(prefix))
        .map(|(_, name, target)| (root.join(name), name.to_string(), *target))
        .collect();
    let may_reach: Vec<(PathBuf, String, Option<&str>)> = xcconfigs(root)
        .into_iter()
        .map(|path| {
            let name = relative(root, &path);
            (path, name, None)
        })
        .collect();
    let definite = format!(
        "module-wide main-actor isolation would isolate {HOME} with no change to it; \
         that file has to stay unisolated, so exempt it or drop this setting"
    );
    let possible = format!(
        "module-wide main-actor isolation; if this applies to the target that builds {HOME}, \
         that file has to be exempted, because it must stay unisolated"
    );
    let mut found = Vec::new();
    for (group, why) in [(owns, definite), (may_reach, possible)] {
        for (config, name, target) in group {
            if !config.is_file() {
                continue;
            }
            let text = read_text(&config)?;
            for (index, line) in split_lines(&text).into_iter().enumerate() {
                let stripped = py_strip(line);
                if stripped.starts_with('#') || stripped.starts_with("//") {
                    continue;
                }
                if !DEFAULT_ISOLATION.is_match(line) {
                    continue;
                }
                if let Some(target) = target {
                    if !governs_target(&text, index + 1, target) {
                        continue;
                    }
                }
                found.push((name.clone(), index + 1, why.clone()));
            }
        }
    }
    Ok(found)
}

fn call_findings(root: &Path) -> Result<Vec<Finding>, String> {
    let mut found = Vec::new();
    for (path, posix) in swift_files(root) {
        if posix == HOME {
            continue;
        }
        let text = read_text(&path)?;
        for (index, line) in split_lines(&text).into_iter().enumerate() {
            if is_comment(line) {
                continue;
            }
            for api in UNANNOTATED_CALLBACK_APIS {
                if line.contains(api) {
                    found.push((
                        posix.clone(),
                        index + 1,
                        format!("{api} is called outside {HOME}"),
                    ));
                }
            }
        }
    }
    Ok(found)
}

fn findings(root: &Path) -> Result<Vec<Finding>, String> {
    let mut found = home_findings(root)?;
    found.extend(setting_findings(root)?);
    found.extend(call_findings(root)?);
    Ok(found)
}

fn report(found: Vec<Finding>) -> Outcome {
    let mut lines = vec![format!(
        "==> permission callbacks that could run main-actor isolated: {} found",
        found.len()
    )];
    if found.is_empty() {
        lines.push("Isolation lint clean.".to_string());
        return Outcome::pass(lines);
    }
    for (posix, number, why) in found {
        lines.push(format!("  {posix}:{number}: {why}"));
    }
    lines.push(String::new());
    lines.push(
        "  These callbacks run on a queue the OS picks. Inside a @MainActor type the".to_string(),
    );
    lines.push(
        "  closure inherits main-actor isolation, the compiler emits an executor".to_string(),
    );
    lines.push(format!(
        "  check, and the process traps when TCC answers. Call them from {HOME},"
    ));
    lines.push("  which carries no isolation, and await that from wherever you are.".to_string());
    Outcome::fail(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const PROJECT: &str = "name: Whelk\nsettings:\n  base:\n    A: 1\ntargets:\n  Whelk:\n    settings:\n      base:\n        SWIFT_DEFAULT_ACTOR_ISOLATION: MainActor\n  WhelkWidgets:\n    settings:\n      base:\n        SWIFT_DEFAULT_ACTOR_ISOLATION: MainActor\nschemes:\n  X:\n    SWIFT_DEFAULT_ACTOR_ISOLATION: MainActor\n";

    #[test]
    fn a_setting_counts_only_for_the_target_that_holds_it() {
        assert!(governs_target(PROJECT, 9, "Whelk"));
        assert!(!governs_target(PROJECT, 13, "Whelk"));
        assert!(!governs_target(PROJECT, 16, "Whelk"));
        assert!(governs_target(PROJECT, 4, "Whelk"));
        assert!(governs_target("a: 1\n", 1, "Whelk"));
    }

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let write = |relative: &str, text: &str| {
            let path = dir.path().join(relative);
            fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
            fs::write(path, text).expect("the file");
        };
        write(
            HOME,
            "// @MainActor is the hazard\nenum MediaAuthorization {}\n",
        );
        write("project.yml", PROJECT);
        write(
            "Config/App.xcconfig",
            "SWIFT_DEFAULT_ACTOR_ISOLATION = MainActor\n",
        );
        write(
            "build/Gen.xcconfig",
            "SWIFT_DEFAULT_ACTOR_ISOLATION = MainActor\n",
        );
        write(
            "Whelk/Views/Voice.swift",
            "func f() {\n    SFSpeechRecognizer.requestAuthorization { _ in }\n    // AVAudioApplication.requestRecordPermission\n}\n",
        );
        write(
            "WhelkKit/Tests/X.swift",
            "SFSpeechRecognizer.requestAuthorization\n",
        );
        write(
            "Whelk/Views/VoiceTests.swift",
            "SFSpeechRecognizer.requestAuthorization\n",
        );
        dir
    }

    #[test]
    fn each_shape_is_found_where_it_belongs() {
        let dir = fixture();
        let found = findings(dir.path()).expect("the fixture reads");
        let places: Vec<(String, usize)> = found
            .iter()
            .map(|(path, line, _)| (path.clone(), *line))
            .collect();
        assert_eq!(
            places,
            vec![
                ("project.yml".to_string(), 9),
                ("Config/App.xcconfig".to_string(), 1),
                ("Whelk/Views/Voice.swift".to_string(), 2),
            ]
        );
    }

    #[test]
    fn isolation_written_in_the_home_file_is_a_finding() {
        let dir = fixture();
        fs::write(
            dir.path().join(HOME),
            "@MainActor\nenum MediaAuthorization {}\n",
        )
        .expect("the file");
        let found = home_findings(dir.path()).expect("the fixture reads");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, 1);
    }

    #[test]
    fn a_missing_home_is_refused() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let outcome = run(&Tree::at(dir.path().to_path_buf()), &[]);
        assert!(!outcome.ok);
        assert_eq!(outcome.errors[0], format!("error: {HOME} is missing."));
    }
}
