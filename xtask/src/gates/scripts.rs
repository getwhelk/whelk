use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::text::{files_under, plain, read_text_lossy, split_lines};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "lint-scripts";
const README: &str = "scripts/README.md";
const OWNER_SOURCES: &str = "xtask/src";
const RUNNERS: [&str; 5] = [
    ".github/workflows/*",
    ".github/actions/*",
    ".githooks/*",
    "scripts/precheck.sh",
    "project.yml",
];

static TABLE_ROW: LazyLock<Regex> = LazyLock::new(|| plain(r"^\|\s*`([^`]+)`\s*\|"));

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = super::args::plain_run(GATE, args) {
        return Outcome::usage(problem);
    }
    let found = match findings(tree) {
        Ok(found) => found,
        Err(problem) => return Outcome::refuse(vec![problem]),
    };
    if found.is_empty() {
        let count = tracked_scripts(tree).map(|it| it.len()).unwrap_or(0);
        return Outcome::pass(vec![format!(
            "every tracked script is run by something or says it is run by hand ({count} files)."
        )]);
    }
    let count = found.len();
    let mut lines: Vec<String> = found
        .into_iter()
        .map(|line| format!("::error::{line}"))
        .collect();
    lines.push(String::new());
    lines.push(format!("{count} script(s) unaccounted for."));
    Outcome::fail(lines)
}

fn tracked_scripts(tree: &Tree) -> Result<Vec<String>, String> {
    Ok(tree
        .tracked()?
        .iter()
        .filter(|path| path.starts_with("scripts/"))
        .cloned()
        .collect())
}

fn runners(tree: &Tree) -> Result<Vec<String>, String> {
    let tracked = tree.tracked()?;
    let mut found: Vec<String> = Vec::new();
    for pattern in RUNNERS {
        found.extend(
            tracked
                .iter()
                .filter(|path| match pattern.strip_suffix('*') {
                    Some(prefix) => path.starts_with(prefix),
                    None => path.as_str() == pattern,
                })
                .cloned(),
        );
    }
    Ok(found)
}

fn read(tree: &Tree, relative: &str) -> String {
    read_text_lossy(&tree.path(relative)).unwrap_or_default()
}

fn base_name(relative: &str) -> &str {
    relative.rsplit('/').next().unwrap_or(relative)
}

struct Script<'a> {
    base: &'a str,
    import: Option<Regex>,
}

impl<'a> Script<'a> {
    fn new(relative: &'a str) -> Script<'a> {
        let base = base_name(relative);
        let import = base.strip_suffix(".py").map(|stem| {
            plain(&format!(
                r"(?m)^\s*(import|from)\s+{}\b",
                regex::escape(stem)
            ))
        });
        Script { base, import }
    }

    fn named_in(&self, text: &str) -> bool {
        text.contains(self.base)
            || self
                .import
                .as_ref()
                .is_some_and(|pattern| pattern.is_match(text))
    }
}

fn hand_run_table(tree: &Tree) -> Vec<String> {
    split_lines(&read(tree, README))
        .into_iter()
        .filter_map(|line| {
            TABLE_ROW
                .captures(line)
                .map(|hit| super::text::py_strip(&hit[1]).to_string())
        })
        .collect()
}

fn owner_sources(root: &Path) -> Vec<String> {
    files_under(&root.join(OWNER_SOURCES), &|_| true)
        .iter()
        .map(|path| read_text_lossy(path).unwrap_or_default())
        .collect()
}

fn lost_executable_bit(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.permissions().mode() & 0o111 != 0 {
        return false;
    }
    let mut head = [0u8; 2];
    use std::io::Read;
    std::fs::File::open(path)
        .and_then(|mut file| file.read(&mut head))
        .is_ok_and(|read| read == 2 && &head == b"#!")
}

fn findings(tree: &Tree) -> Result<Vec<String>, String> {
    let scripts = tracked_scripts(tree)?;
    let runner_text: Vec<(String, String)> = runners(tree)?
        .into_iter()
        .map(|relative| {
            let text = read(tree, &relative);
            (relative, text)
        })
        .collect();
    let script_text: Vec<(String, String)> = scripts
        .iter()
        .map(|relative| (relative.clone(), read(tree, relative)))
        .collect();
    let owners = owner_sources(&tree.root);
    let declared = hand_run_table(tree);
    let mut found = Vec::new();

    for relative in &scripts {
        if lost_executable_bit(&tree.path(relative)) {
            found.push(format!(
                "{relative}: it starts with #! and is not executable. A merge or a copy lost the \
                 bit; run chmod +x {relative} and commit the mode."
            ));
        }
    }
    for relative in &scripts {
        if relative == README {
            continue;
        }
        let script = Script::new(relative);
        let base = script.base;
        let run_by: Vec<&str> = runner_text
            .iter()
            .filter(|(runner, text)| runner != relative && script.named_in(text))
            .map(|(runner, _)| runner.as_str())
            .collect();
        let named_by_script = script_text
            .iter()
            .any(|(other, text)| other != relative && other != README && script.named_in(text));
        let named_by_xtask = owners.iter().any(|text| script.named_in(text));
        let in_table = declared.iter().any(|row| row == base);
        if run_by.is_empty() && !named_by_script && !named_by_xtask && !in_table {
            found.push(format!(
                "{relative}: nothing runs it and nothing names it. Add it to the \
                 \"Run by hand\" table in {README} with the occasion, or delete it."
            ));
        }
        if in_table && !run_by.is_empty() {
            found.push(format!(
                "{relative}: listed as run by hand in {README}, but {} runs it. \
                 Drop the row: the table is for what nothing else runs.",
                run_by.join(", ")
            ));
        }
    }

    let present: HashSet<&str> = scripts.iter().map(|it| base_name(it)).collect();
    for base in &declared {
        if !present.contains(base.as_str()) {
            found.push(format!(
                "{README}: `{base}` is in the \"Run by hand\" table and is not a \
                 tracked file in scripts/. Remove the row."
            ));
        }
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for base in &declared {
        if !seen.insert(base.as_str()) {
            found.push(format!("{README}: `{base}` is listed twice."));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    fn names(text: &str, relative: &str) -> bool {
        Script::new(relative).named_in(text)
    }

    fn git(root: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_WORK_TREE")
            .status()
            .expect("git runs");
        assert!(status.success(), "git {args:?} failed");
    }

    fn write(root: &Path, relative: &str, text: &str) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
        fs::write(path, text).expect("the file");
    }

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let root = dir.path();
        git(root, &["init", "-q"]);
        write(
            root,
            ".github/workflows/ci.yml",
            "jobs:\n  lint:\n    steps:\n      - run: python3 scripts/v2-only.py\n      - run: python3 scripts/lint-thing.py\n",
        );
        write(
            root,
            "scripts/v2-only.py",
            "#!/usr/bin/env python3\nprint('v2')\n",
        );
        fs::set_permissions(
            root.join("scripts/v2-only.py"),
            fs::Permissions::from_mode(0o644),
        )
        .expect("the mode");
        write(root, "scripts/lint-thing.py", "import helper\n");
        write(root, "scripts/helper.py", "X = 1\n");
        write(root, "scripts/by-hand.sh", "echo hi\n");
        write(root, "scripts/orphan.py", "print('nobody')\n");
        write(
            root,
            "scripts/README.md",
            "# Scripts\n\n## Run by hand\n\n| Script | When | How |\n|---|---|---|\n\
             | `by-hand.sh` | now and then | `bash scripts/by-hand.sh` |\n\
             | `lint-thing.py` | never, ci runs it | `python3 scripts/lint-thing.py` |\n\
             | `gone.py` | once | `python3 scripts/gone.py` |\n",
        );
        git(root, &["add", "-A"]);
        dir
    }

    #[test]
    fn each_mistake_is_caught_and_nothing_else() {
        let dir = fixture();
        let found = findings(&Tree::at(dir.path().to_path_buf())).expect("git answers");
        let expect = [
            "scripts/orphan.py: nothing runs it",
            "scripts/lint-thing.py: listed as run by hand",
            "`gone.py` is in the",
            "scripts/v2-only.py: it starts with #! and is not executable",
        ];
        let missing: Vec<&&str> = expect
            .iter()
            .filter(|wanted| !found.iter().any(|line| line.contains(**wanted)))
            .collect();
        let extra: Vec<&String> = found
            .iter()
            .filter(|line| !expect.iter().any(|wanted| line.contains(wanted)))
            .collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "missing {missing:?}; unexpected {extra:?}"
        );
    }

    #[test]
    fn a_script_that_xtask_names_has_an_owner() {
        let dir = fixture();
        write(
            dir.path(),
            "xtask/src/gates/reader.rs",
            "const DATA: &str = \"scripts/orphan.py\";\n",
        );
        let found = findings(&Tree::at(dir.path().to_path_buf())).expect("git answers");
        assert!(
            !found.iter().any(|line| line.contains("orphan.py")),
            "{found:?}"
        );
    }

    #[test]
    fn xtask_naming_a_hand_run_script_does_not_make_the_row_a_finding() {
        let dir = fixture();
        write(
            dir.path(),
            "xtask/src/gates/reader.rs",
            "const FIXTURE: &str = \"scripts/by-hand.sh\";\n",
        );
        let found = findings(&Tree::at(dir.path().to_path_buf())).expect("git answers");
        assert!(
            !found.iter().any(|line| line.contains("by-hand.sh")),
            "{found:?}"
        );
    }

    #[test]
    fn a_python_module_is_named_by_its_import() {
        assert!(names("  from helper import x\n", "scripts/helper.py"));
        assert!(names("import helper\n", "scripts/helper.py"));
        assert!(!names("import helpers\n", "scripts/helper.py"));
        assert!(names("run helper.sh", "scripts/helper.sh"));
        assert!(!names("import helper\n", "scripts/helper.sh"));
    }
}
