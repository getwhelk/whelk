use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;

use super::text::plain;
use crate::tree::Tree;

static TEST_PATH: LazyLock<Regex> = LazyLock::new(|| {
    plain(r"(^|/)(WhelkTests|WhelkUITests|Tests|tests|test|androidTest|testFixtures)(/|$)")
});
static GENERATED_PATH: LazyLock<Regex> = LazyLock::new(|| plain(r"(^|/)(uniffi|bindings)(/|$)"));
static TOOL_PATH: LazyLock<Regex> = LazyLock::new(|| plain(r"^(scripts|xtask)/"));

pub fn excluded(relative: &str) -> bool {
    TEST_PATH.is_match(relative)
        || GENERATED_PATH.is_match(relative)
        || TOOL_PATH.is_match(relative)
}

pub fn tracked(tree: &Tree, suffix: &str) -> Result<Vec<String>, String> {
    let mut found: Vec<PathBuf> = tree
        .tracked_with(suffix)?
        .into_iter()
        .filter(|relative| !excluded(relative) && tree.path(relative).is_file())
        .map(PathBuf::from)
        .collect();
    found.sort();
    Ok(found
        .into_iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exclusion_rule_holds_each_case() {
        let cases = [
            ("Whelk/Views/ChatView.swift", false, "an app source"),
            (
                "WhelkWidgets/ArmedSessionActivity.swift",
                false,
                "the lock-screen surface",
            ),
            (
                "WhelkShareExtension/ShareViewController.swift",
                false,
                "the share extension",
            ),
            (
                "android/app/src/play/kotlin/A.kt",
                false,
                "a product flavor",
            ),
            (
                "android/app/src/foss/kotlin/A.kt",
                false,
                "the other flavor",
            ),
            ("WhelkTests/RecordArchiveTests.swift", true, "an app test"),
            (
                "WhelkKit/Tests/WhelkKitTests/A.swift",
                true,
                "a package test",
            ),
            (
                "android/core/src/test/kotlin/A.kt",
                true,
                "an Android unit test",
            ),
            (
                "android/core/src/androidTest/java/A.kt",
                true,
                "an instrumented test",
            ),
            (
                "whelk-core/bindings/whelk_core.swift",
                true,
                "the generated Swift bindings",
            ),
            (
                "android/core/src/main/kotlin/uniffi/whelk_core/whelk_core.kt",
                true,
                "generated Kotlin",
            ),
            (
                "scripts/render-icons.swift",
                true,
                "a build tool that writes the palette",
            ),
            ("xtask/src/gates/copy.rs", true, "the gates themselves"),
            ("linux/src/window.rs", false, "the Linux client"),
            ("whelk-tui/src/ui.rs", false, "the terminal client"),
            (
                "whelk-core/tests/wire_format.rs",
                true,
                "a Cargo integration test",
            ),
            ("linux/tests/wire_parity.rs", true, "the Linux parity test"),
            (
                "whelk-core/src/highlight.rs",
                false,
                "core source is in scope",
            ),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter(|(relative, expected, _)| excluded(relative) != *expected)
            .map(|(relative, expected, name)| {
                format!("{name} ({relative}): expected excluded={expected}")
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn the_real_tree_lists_each_language_and_the_widgets() {
        let tree = Tree::at(crate::tree::repo_root());
        let swift = tracked(&tree, ".swift").expect("git answers");
        let kotlin = tracked(&tree, ".kt").expect("git answers");
        let rust = tracked(&tree, ".rs").expect("git answers");
        assert!(
            !swift.is_empty(),
            "tracked(.swift) found nothing, so a gate using it checks nothing"
        );
        assert!(
            !kotlin.is_empty(),
            "tracked(.kt) found nothing, so a gate using it checks nothing"
        );
        assert!(
            !rust.is_empty(),
            "tracked(.rs) found nothing, so a gate using it checks nothing"
        );
        assert!(
            swift.iter().any(|path| path.starts_with("WhelkWidgets/")),
            "tracked(.swift) does not include WhelkWidgets/, which is the gap"
        );
    }

    #[test]
    fn git_unavailable_is_an_error_never_an_empty_pass() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let tree = Tree::at(dir.path().to_path_buf());
        assert!(tracked(&tree, ".swift").is_err());
    }
}
