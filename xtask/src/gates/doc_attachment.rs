use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::args::plain_run;
use super::text::{files_under, plain, py_repr, py_strip, read_text, relative, split_lines};
use super::Outcome;
use crate::tree::Tree;

const MARKER: &str = "///";
const SUFFIXES: [&str; 2] = [".swift", ".rs"];
const SEARCH_ROOTS: [&str; 9] = [
    "Whelk",
    "WhelkKit/Sources",
    "WhelkSSH/Sources",
    "whelk-core/src",
    "whelk-server/src",
    "whelk-tools/src",
    "whelk-connectors/src",
    "whelk-sandbox/src",
    "whelk-acp/src",
];
const SKIP_PARTS: [&str; 6] = ["build", ".build", "target", "DerivedData", "Tests", "tests"];

static CLOSES_SCOPE: LazyLock<Regex> = LazyLock::new(|| plain(r"^\s*[})\]]"));

pub fn run_lint(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run("lint-doc-attachment", args) {
        return Outcome::usage(problem);
    }
    match offenders(&tree.root) {
        Ok(found) => report(found),
        Err(problem) => Outcome::refuse(vec![problem]),
    }
}

pub fn run_cases(_: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run("test-doc-attachment", args) {
        return Outcome::usage(problem);
    }
    let failures = case_failures();
    let mut lines = vec![format!(
        "==> {} cases against both languages: {} checks",
        CASES.len(),
        CASES.len() * 2
    )];
    if failures.is_empty() {
        lines.push("Doc attachment cases clean.".to_string());
        return Outcome::pass(lines);
    }
    for failure in &failures {
        let wanted = if failure.expected {
            "a finding"
        } else {
            "no finding"
        };
        lines.push(format!("  FAIL {}: {}", failure.language, failure.label));
        lines.push(format!(
            "       expected {wanted}, got {}",
            found_repr(&failure.found)
        ));
    }
    lines.push(String::new());
    lines.extend(
        [
            "  A finding must be true and a documented claim must fire. This",
            "  script exists because the checker had neither guarantee and cost",
            "  five review rounds learning it.",
        ]
        .map(str::to_string),
    );
    Outcome::fail(lines)
}

fn trivia_detaches(suffix: &str) -> bool {
    suffix == ".swift"
}

fn source_files(root: &Path) -> Vec<(PathBuf, &'static str)> {
    let mut found = Vec::new();
    for base in SEARCH_ROOTS {
        let directory = root.join(base);
        if !directory.is_dir() {
            continue;
        }
        for suffix in SUFFIXES {
            for path in files_under(&directory, &|name| name.ends_with(suffix)) {
                let shown = relative(root, &path);
                if shown.split('/').any(|part| SKIP_PARTS.contains(&part)) {
                    continue;
                }
                found.push((path, suffix));
            }
        }
    }
    found
}

fn doc_runs(lines: &[&str], marker: &str) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut start: Option<usize> = None;
    let mut in_block = false;
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        let stripped = py_strip(line);
        if in_block {
            if stripped.contains("*/") {
                in_block = false;
            }
            continue;
        }
        if stripped.starts_with("/*") && !stripped.starts_with("/**") {
            if let Some(open) = start.take() {
                runs.push((open, number - 1));
            }
            if !stripped[2..].contains("*/") {
                in_block = true;
            }
            continue;
        }
        let opens_block = stripped.starts_with("/**");
        if opens_block {
            if let Some(closer) = stripped[3..].find("*/").map(|at| at + 3) {
                if !py_strip(&stripped[closer + 2..]).is_empty() {
                    if let Some(open) = start.take() {
                        runs.push((open, number - 1));
                    }
                    continue;
                }
            }
        }
        let is_doc = stripped.starts_with(marker) || opens_block;
        if opens_block && !stripped[3..].contains("*/") {
            in_block = true;
        }
        if is_doc && start.is_none() {
            start = Some(number);
        } else if !is_doc {
            if let Some(open) = start.take() {
                runs.push((open, number - 1));
            }
        }
    }
    if let Some(open) = start {
        runs.push((open, lines.len()));
    }
    runs
}

fn verdict(lines: &[&str], end: usize, marker: &str, detaches: bool) -> Option<&'static str> {
    if end >= lines.len() {
        return Some("the file ends, so it documents nothing");
    }
    let following = lines[end];
    let stripped = py_strip(following);
    if CLOSES_SCOPE.is_match(following) {
        return Some("a closing brace follows, so it documents nothing");
    }
    if !detaches {
        return None;
    }
    if stripped.is_empty() {
        return Some("a blank line follows, which detaches it from whatever comes next");
    }
    if stripped.starts_with("//") && !stripped.starts_with(marker) {
        return Some("a plain comment follows, which detaches it from the declaration");
    }
    if stripped.starts_with("/*") && !stripped.starts_with("/**") {
        return Some("a block comment follows, which detaches it from the declaration");
    }
    None
}

fn findings(source: &str, detaches: bool) -> Vec<(usize, &'static str)> {
    let lines = split_lines(source);
    doc_runs(&lines, MARKER)
        .into_iter()
        .filter_map(|(start, end)| verdict(&lines, end, MARKER, detaches).map(|why| (start, why)))
        .collect()
}

fn offenders(root: &Path) -> Result<Vec<(String, usize, &'static str)>, String> {
    let mut found = Vec::new();
    for (path, suffix) in source_files(root) {
        let text = read_text(&path)?;
        let shown = relative(root, &path);
        for (start, why) in findings(&text, trivia_detaches(suffix)) {
            found.push((shown.clone(), start, why));
        }
    }
    Ok(found)
}

fn report(found: Vec<(String, usize, &'static str)>) -> Outcome {
    let mut lines = vec![format!(
        "==> doc comments not attached to a declaration: {} found",
        found.len()
    )];
    if found.is_empty() {
        lines.push("Doc attachment clean.".to_string());
        return Outcome::pass(lines);
    }
    for (shown, line, why) in found {
        lines.push(format!("  {shown}:{line}: {why}"));
    }
    lines.push(String::new());
    lines.extend(
        [
            "  In Swift a doc comment must immediately precede its declaration, and",
            "  anything between them moves the docstring onto the wrong item while",
            "  leaving the right one undocumented. In Rust only a doc with no",
            "  following item at all is reported, because `///` is an attribute and",
            "  binds across blank lines and comments.",
        ]
        .map(str::to_string),
    );
    Outcome::fail(lines)
}

struct Case {
    label: &'static str,
    source: &'static str,
    swift: bool,
    rust: bool,
}

const CASES: [Case; 20] = [
    Case {
        label: "a doc sitting on its declaration",
        source: "/// Documents f.\nfunc f() {}\n",
        swift: false,
        rust: false,
    },
    Case {
        label: "a doc detached by a blank line",
        source: "/// Documents nothing.\n\nfunc f() {}\n",
        swift: true,
        rust: false,
    },
    Case {
        label: "a doc detached by a plain line comment",
        source: "/// Documents f.\n// a note\nfunc f() {}\n",
        swift: true,
        rust: false,
    },
    Case {
        label: "a doc detached by a one-line block comment",
        source: "/// Documents f.\n/* a note */\nfunc f() {}\n",
        swift: true,
        rust: false,
    },
    Case {
        label: "a doc detached by a multi-line block comment",
        source: "/// Documents f.\n/*\n * a note\n */\nfunc f() {}\n",
        swift: true,
        rust: false,
    },
    Case {
        label: "a doc with nothing after it but a closing brace",
        source: "struct S {\n    /// Documents nothing.\n}\n",
        swift: true,
        rust: true,
    },
    Case {
        label: "a doc at the end of the file",
        source: "/// Documents nothing.\n",
        swift: true,
        rust: true,
    },
    Case {
        label: "a commented-out documented declaration",
        source: "/*\n/// old doc\n\nfunc old() {}\n*/\n",
        swift: false,
        rust: false,
    },
    Case {
        label: "a doc-looking line inside a multi-line plain comment",
        source: "/*\n * /// not a doc\n */\n/// Documents f.\nfunc f() {}\n",
        swift: false,
        rust: false,
    },
    Case {
        label: "a block doc sitting on its declaration",
        source: "/**\n * Documents f.\n */\nfunc f() {}\n",
        swift: false,
        rust: false,
    },
    Case {
        label: "a block doc detached by a blank line",
        source: "/**\n * Documents nothing.\n */\n\nfunc f() {}\n",
        swift: true,
        rust: false,
    },
    Case {
        label: "a block doc with nothing after it but a closing brace",
        source: "struct S {\n    /**\n     * Documents nothing.\n     */\n}\n",
        swift: true,
        rust: true,
    },
    Case {
        label: "a same-line block doc with its declaration after it",
        source: "struct S {\n    /** Documents f. */ func f() {}\n\n}\n",
        swift: false,
        rust: false,
    },
    Case {
        label: "a same-line block doc with nothing after it",
        source: "struct S {\n    /** Documents nothing. */\n\n}\n",
        swift: true,
        rust: false,
    },
    Case {
        label: "a doc followed by an attribute, then the declaration",
        source: "/// Documents f.\n@available(iOS 17, *)\nfunc f() {}\n",
        swift: false,
        rust: false,
    },
    Case {
        label: "a doc followed by a conditional-compilation directive",
        source: "/// Documents f.\n#if os(iOS)\nfunc f() {}\n#endif\n",
        swift: false,
        rust: false,
    },
    Case {
        label: "two docs each on their own declaration",
        source: "/// Documents a.\nfunc a() {}\n\n/// Documents b.\nfunc b() {}\n",
        swift: false,
        rust: false,
    },
    Case {
        label: "a doc run of several lines on its declaration",
        source: "/// Documents f.\n///\n/// More about f.\nfunc f() {}\n",
        swift: false,
        rust: false,
    },
    Case {
        label: "an empty file",
        source: "",
        swift: false,
        rust: false,
    },
    Case {
        label: "a file of only code",
        source: "func f() {}\n",
        swift: false,
        rust: false,
    },
];

struct Failure {
    language: &'static str,
    label: &'static str,
    expected: bool,
    found: Vec<(usize, &'static str)>,
}

fn case_failures() -> Vec<Failure> {
    let mut failures = Vec::new();
    for case in &CASES {
        for (language, suffix, expected) in
            [("Swift", ".swift", case.swift), ("Rust", ".rs", case.rust)]
        {
            let found = findings(case.source, trivia_detaches(suffix));
            if found.is_empty() == expected {
                failures.push(Failure {
                    language,
                    label: case.label,
                    expected,
                    found,
                });
            }
        }
    }
    failures
}

fn found_repr(found: &[(usize, &str)]) -> String {
    if found.is_empty() {
        return "none".to_string();
    }
    let items: Vec<String> = found
        .iter()
        .map(|(line, why)| format!("({line}, {})", py_repr(why)))
        .collect();
    format!("[{}]", items.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swift_treats_trivia_as_detaching_and_rust_does_not() {
        assert!(trivia_detaches(".swift"));
        assert!(!trivia_detaches(".rs"));
    }

    #[test]
    fn every_case_holds_in_both_languages() {
        let failures: Vec<String> = case_failures()
            .iter()
            .map(|failure| {
                format!(
                    "{}: {}: expected finding={}, got {}",
                    failure.language,
                    failure.label,
                    failure.expected,
                    found_repr(&failure.found)
                )
            })
            .collect();
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn the_cases_gate_passes_and_counts_both_languages() {
        let tree = Tree::at(PathBuf::from("."));
        let outcome = run_cases(&tree, &[]);
        assert!(outcome.ok);
        assert_eq!(
            outcome.lines[0],
            "==> 20 cases against both languages: 40 checks"
        );
    }

    #[test]
    fn a_failure_shows_what_was_found_the_way_python_did() {
        assert_eq!(
            found_repr(&[(1, "the file ends, so it documents nothing")]),
            "[(1, 'the file ends, so it documents nothing')]"
        );
        assert_eq!(found_repr(&[]), "none");
    }

    #[test]
    fn an_orphan_in_a_scanned_root_is_reported_and_a_test_directory_is_skipped() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let write = |relative: &str, text: &str| {
            let path = dir.path().join(relative);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
            std::fs::write(path, text).expect("the file");
        };
        write("Whelk/A.swift", "/// Documents nothing.\n\nfunc f() {}\n");
        write("Whelk/Tests/B.swift", "/// Documents nothing.\n");
        write("whelk-core/src/c.rs", "/// Documents f.\n\nfn f() {}\n");
        write("whelk-core/src/d.rs", "struct S {\n    /// x\n}\n");
        let found = offenders(dir.path()).expect("the fixture reads");
        assert_eq!(
            found,
            vec![
                (
                    "Whelk/A.swift".to_string(),
                    1,
                    "a blank line follows, which detaches it from whatever comes next"
                ),
                (
                    "whelk-core/src/d.rs".to_string(),
                    2,
                    "a closing brace follows, so it documents nothing"
                ),
            ]
        );
    }
}
