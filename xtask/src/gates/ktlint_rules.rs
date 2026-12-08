use std::sync::LazyLock;

use regex::Regex;

use super::args::plain_run;
use super::text::{plain, read_text};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "lint-ktlint-rules";
const EDITORCONFIG: &str = "android/.editorconfig";
const REQUIRED: [(&str, &str); 1] = [(
    "no-unused-imports",
    "the only unused-import check in the repo; Apple has none and cannot have a textual one",
)];

static DISABLED: LazyLock<Regex> = LazyLock::new(|| {
    plain(r"(?m)^\s*ktlint_(?:standard|experimental)_([a-z0-9-]+)\s*=\s*disabled\s*$")
});

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run(GATE, args) {
        return Outcome::usage(problem);
    }
    let path = tree.path(EDITORCONFIG);
    if !path.is_file() {
        return Outcome::fail(vec![format!(
            "::error::{EDITORCONFIG} is missing, so no ktlint rule is configured."
        )]);
    }
    let text = match read_text(&path) {
        Ok(text) => text,
        Err(problem) => return Outcome::refuse(vec![problem]),
    };
    let problems = findings_in(&text);
    if problems.is_empty() {
        return Outcome::pass(vec![format!(
            "ktlint rule lint clean ({} required rule(s) still on).",
            REQUIRED.len()
        )]);
    }
    let mut lines: Vec<String> = problems
        .into_iter()
        .map(|problem| format!("::error::{problem}"))
        .collect();
    lines.extend(
        [
            "",
            "  A rule something else depends on cannot be switched off quietly.",
            "  Remove the line, or remove the rule from REQUIRED in xtask/src/gates/ktlint_rules.rs and",
            "  correct what depends on it (AGENTS.md records what does).",
        ]
        .map(str::to_string),
    );
    Outcome::fail(lines)
}

fn findings_in(text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for hit in DISABLED.captures_iter(text) {
        let rule = &hit[1];
        let Some((_, why)) = REQUIRED.iter().find(|(name, _)| *name == rule) else {
            continue;
        };
        let start = hit.get(0).expect("the whole match").start();
        let line = text[..start].matches('\n').count() + 1;
        problems.push(format!(
            "{EDITORCONFIG}:{line}: `{rule}` is disabled: {why}"
        ));
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fires(text: &str) -> bool {
        !findings_in(text).is_empty()
    }

    #[test]
    fn the_rule_this_repo_depends_on_switched_off() {
        assert!(fires(
            "[*.{kt,kts}]\nktlint_standard_no-unused-imports = disabled\n"
        ));
        assert_eq!(
            findings_in("[*.{kt,kts}]\nktlint_standard_no-unused-imports = disabled\n"),
            vec![format!(
                "{EDITORCONFIG}:2: `no-unused-imports` is disabled: {}",
                REQUIRED[0].1
            )]
        );
    }

    #[test]
    fn the_same_rule_switched_off_in_the_experimental_namespace() {
        assert!(fires(
            "[*.{kt,kts}]\nktlint_experimental_no-unused-imports = disabled\n"
        ));
    }

    #[test]
    fn another_rule_switched_off_which_is_allowed_and_is_done_today() {
        assert!(!fires(
            "[*.{kt,kts}]\nktlint_standard_function-naming = disabled\n"
        ));
    }

    #[test]
    fn the_real_file_which_switches_nothing_this_depends_on_off() {
        let root = crate::tree::repo_root();
        let text = read_text(&root.join(EDITORCONFIG)).expect("the file reads");
        assert!(!fires(&text));
    }

    #[test]
    fn the_rule_named_in_a_comment_rather_than_set() {
        assert!(!fires(
            "# never write ktlint_standard_no-unused-imports = disabled here\n"
        ));
    }

    #[test]
    fn the_rule_set_to_something_other_than_disabled() {
        assert!(!fires(
            "[*.{kt,kts}]\nktlint_standard_no-unused-imports = enabled\n"
        ));
    }
}
