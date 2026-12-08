use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::args::plain_run;
use super::text::{plain, py_strip, read_text};
use super::Outcome;
use crate::tree::Tree;

static SPECIFIER: LazyLock<Regex> = LazyLock::new(|| {
    plain(r#"(?m)^\s*"?PROVISIONING_PROFILE_SPECIFIER(?:\[[^\]]*\])?"?\s*:\s*"?([^"\n]+)"?\s*$"#)
});
static ENTITLEMENTS: LazyLock<Regex> = LazyLock::new(|| {
    plain(r#"(?m)^\s*"?CODE_SIGN_ENTITLEMENTS(?:\[[^\]]*\])?"?\s*:\s*"?([^"\n]+)"?\s*$"#)
});

const NETWORK_EXTENSION: &str = "com.apple.developer.networking.networkextension";
const APP_GROUP: &str = "group.app.whelk.Whelk";

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run("lint-signing", args) {
        return Outcome::usage(problem);
    }
    let project = tree.path("project.yml");
    if !project.exists() {
        return Outcome::refuse(vec!["project.yml is missing".to_string()]);
    }
    match read_text(&project) {
        Ok(text) => check(&tree.root, &text),
        Err(problem) => Outcome::fail(vec![problem]),
    }
}

fn pinned_profiles(text: &str) -> BTreeSet<String> {
    SPECIFIER
        .captures_iter(text)
        .map(|found| py_strip(&found[1]).to_string())
        .collect()
}

fn referenced_entitlements(text: &str) -> BTreeSet<String> {
    ENTITLEMENTS
        .captures_iter(text)
        .map(|found| py_strip(&found[1]).to_string())
        .collect()
}

fn missing_entitlements(root: &Path, text: &str) -> Vec<String> {
    referenced_entitlements(text)
        .into_iter()
        .filter(|path| !root.join(path).exists())
        .collect()
}

fn networkextension_without_group(root: &Path, text: &str) -> Vec<String> {
    referenced_entitlements(text)
        .into_iter()
        .filter(|path| match read_text(&root.join(path)) {
            Ok(body) => body.contains(NETWORK_EXTENSION) && !body.contains(APP_GROUP),
            Err(_) => false,
        })
        .collect()
}

fn check(root: &Path, project: &str) -> Outcome {
    let pinned = pinned_profiles(project);
    let mut findings: Vec<String> = missing_entitlements(root, project)
        .into_iter()
        .map(|path| {
            format!("project.yml points CODE_SIGN_ENTITLEMENTS at {path}, which does not exist.")
        })
        .collect();
    findings.extend(networkextension_without_group(root, project).into_iter().map(|path| {
        format!(
            "{path} grants the Network Extension capability but is not in the {APP_GROUP} app group. \
             macOS cannot host the packet-tunnel provider unless the app and the extension share it, \
             so the join saves and the tunnel never starts."
        )
    }));
    if !findings.is_empty() {
        let mut lines = vec!["==> the signing surface disagrees with itself:".to_string()];
        lines.extend(findings.iter().map(|finding| format!("  {finding}")));
        lines.push(String::new());
        lines.push(
            "Each of these fails at archive or run time, which a simulator build never reaches."
                .to_string(),
        );
        return Outcome::fail(lines);
    }
    Outcome::pass(vec![format!(
        "Signing lint clean ({} profiles pinned, entitlements present and app-group consistent).",
        pinned.len()
    )])
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_real_project_passes() {
        let tree = Tree::at(crate::tree::repo_root());
        let outcome = run(&tree, &[]);
        assert!(outcome.ok, "{:#?}", outcome.lines);
    }

    #[test]
    fn a_missing_entitlements_file_is_a_finding_and_profiles_are_counted() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        fs::write(dir.path().join("Here.entitlements"), "").expect("the file");
        let project = "settings:\n  CODE_SIGN_ENTITLEMENTS: Here.entitlements\n  \"CODE_SIGN_ENTITLEMENTS[sdk=macosx*]\": \"Gone.entitlements\"\n  PROVISIONING_PROFILE_SPECIFIER: \"Whelk App Store \"\n  PROVISIONING_PROFILE_SPECIFIER[sdk=iphoneos*]: Whelk App Store\n  PROVISIONING_PROFILE_SPECIFIER: Other\n";
        assert_eq!(
            missing_entitlements(dir.path(), project),
            vec!["Gone.entitlements"]
        );
        assert_eq!(pinned_profiles(project).len(), 2);
        let outcome = check(dir.path(), project);
        assert!(!outcome.ok);
        assert_eq!(
            outcome.lines[1],
            "  project.yml points CODE_SIGN_ENTITLEMENTS at Gone.entitlements, which does not exist."
        );
        let clean = check(dir.path(), "PROVISIONING_PROFILE_SPECIFIER: A\n");
        assert!(clean.ok);
        assert_eq!(
            clean.lines,
            vec![
                "Signing lint clean (1 profiles pinned, entitlements present and app-group consistent)."
            ]
        );
    }

    #[test]
    fn network_extension_without_the_app_group_is_a_finding() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let without = format!("<dict><key>{NETWORK_EXTENSION}</key></dict>");
        let with =
            format!("<dict><key>{NETWORK_EXTENSION}</key><string>{APP_GROUP}</string></dict>");
        fs::write(dir.path().join("NoGroup.entitlements"), &without).expect("the file");
        fs::write(dir.path().join("WithGroup.entitlements"), &with).expect("the file");

        assert_eq!(
            networkextension_without_group(
                dir.path(),
                "CODE_SIGN_ENTITLEMENTS: NoGroup.entitlements\n"
            ),
            vec!["NoGroup.entitlements"]
        );
        assert!(networkextension_without_group(
            dir.path(),
            "CODE_SIGN_ENTITLEMENTS: WithGroup.entitlements\n"
        )
        .is_empty());

        let outcome = check(dir.path(), "CODE_SIGN_ENTITLEMENTS: NoGroup.entitlements\n");
        assert!(!outcome.ok);
        assert!(outcome.lines[1].contains("is not in the"));
        assert!(outcome.lines[1].contains(APP_GROUP));
    }
}
