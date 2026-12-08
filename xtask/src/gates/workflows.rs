use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use toml::{Table, Value};

use super::args::plain_run;
use super::Outcome;
use crate::tree::Tree;

const WORKFLOWS: &str = ".github/workflows";
const ACTIONS: &str = ".github/actions";
const RELEASE: &str = ".github/workflows/release.yml";
const UNPROVISIONED: &str = "ci/unprovisioned-releases.toml";

const SCHEDULED_PUBLISH_JOBS: [&str; 8] = [
    "release-apple",
    "release-apple-archive",
    "release-android",
    "release-server",
    "release-server-macos",
    "release-tui-linux",
    "release-tui-macos",
    "release-libwhelk-macos",
];

static READ_ONLY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^permissions:\n  contents: read\n(?:\n|\S|\z)").unwrap());
static PULL_REQUEST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(?:  pull_request:|on: *pull_request\b|on: *\[[^\]]*\bpull_request\b)")
        .unwrap()
});
static USES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*(?:-\s+)?uses:\s*(\S+)(.*)$").unwrap());
static PINNED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$").unwrap());
static VERSION_NOTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s+# v[0-9][\w.-]*\s*$").unwrap());
static TASK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^WHK-[0-9]+$").unwrap());

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run("lint-workflows", args) {
        return Outcome::usage(problem);
    }
    let findings = findings(&tree.root);
    if findings.is_empty() {
        return Outcome::pass(vec![
            "lint-workflows: every workflow is read-only by default, pinned, and keeps self-hosted runners away from pull requests.".to_string(),
        ]);
    }
    Outcome::fail(findings)
}

fn yaml_files(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(yaml_files(&path));
        } else if matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("yml" | "yaml")
        ) {
            found.push(path);
        }
    }
    found.sort();
    found
}

fn findings(root: &Path) -> Vec<String> {
    let workflows = yaml_files(&root.join(WORKFLOWS));
    let mut out = Vec::new();
    if workflows.is_empty() {
        out.push(format!("{WORKFLOWS} holds no workflow."));
    }
    for path in &workflows {
        let name = relative(root, path);
        let text = std::fs::read_to_string(path).unwrap_or_default();
        out.extend(workflow_findings(&name, &text));
    }
    for path in yaml_files(&root.join(ACTIONS)) {
        let name = relative(root, &path);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        out.extend(pin_findings(&name, &text));
    }
    let release = std::fs::read_to_string(root.join(RELEASE)).unwrap_or_default();
    out.extend(release_findings(&release));
    out.extend(unprovisioned_findings(root));
    out
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

fn workflow_findings(name: &str, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    if !READ_ONLY.is_match(text) {
        out.push(format!(
            "{name}: the top-level permissions must be exactly `contents: read`. Grant more on the job that needs it."
        ));
    }
    if text.contains("pull_request_target") {
        out.push(format!(
            "{name}: pull_request_target runs fork code with the secrets of the repository. Use pull_request."
        ));
    }
    if PULL_REQUEST.is_match(text)
        && (text.contains("self-hosted") || text.contains("whelk-release"))
    {
        out.push(format!(
            "{name}: a workflow that a pull request starts must not name a self-hosted runner. Move the job to release.yml."
        ));
    }
    out.extend(pin_findings(name, text));
    out
}

fn pin_findings(name: &str, text: &str) -> Vec<String> {
    USES.captures_iter(text)
        .filter_map(|found| {
            let target = found[1].trim_matches(['"', '\'']);
            if target.starts_with("./") {
                return None;
            }
            if PINNED.is_match(target) && VERSION_NOTE.is_match(&found[2]) {
                return None;
            }
            Some(format!(
                "{name}: `uses: {target}` must pin a full commit SHA with a version note, like `owner/repo@<40 hex> # v1.2.3`."
            ))
        })
        .collect()
}

fn release_jobs(release: &str) -> Vec<String> {
    static JOB: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^  ([a-z][a-z0-9-]*):\n").unwrap());
    static JOBS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^jobs:\n").unwrap());
    let jobs_at = JOBS
        .find(release)
        .map_or(release.len(), |found| found.start());
    JOB.captures_iter(&release[jobs_at..])
        .map(|found| found[1].to_string())
        .collect()
}

fn release_findings(release: &str) -> Vec<String> {
    let jobs = release_jobs(release);
    SCHEDULED_PUBLISH_JOBS
        .iter()
        .filter(|job| !jobs.iter().any(|name| name == *job))
        .map(|job| {
            format!(
                "{RELEASE} has no `{job}` job, and {UNPROVISIONED} and scripts/release-skip.sh name it. Restore the job or drop it from SCHEDULED_PUBLISH_JOBS."
            )
        })
        .collect()
}

fn unprovisioned_findings(root: &Path) -> Vec<String> {
    let text = match std::fs::read_to_string(root.join(UNPROVISIONED)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return vec![format!(
                "{UNPROVISIONED} is missing. scripts/release-skip.sh reads it; restore it (an empty file is valid)."
            )]
        }
        Err(error) => return vec![format!("{UNPROVISIONED} cannot be read: {error}.")],
    };
    let doc: Table = match text.parse() {
        Ok(doc) => doc,
        Err(error) => {
            return vec![format!(
                "{UNPROVISIONED} does not parse: {}",
                error.to_string().trim_end().replace('\n', " ")
            )]
        }
    };
    let mut out = Vec::new();
    for key in doc.keys() {
        if key != "lane" {
            out.push(format!(
                "{UNPROVISIONED}: unknown top-level key `{key}`; only `[[lane]]` entries are allowed."
            ));
        }
    }
    let entries = match doc.get("lane") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    for entry in entries.iter().filter_map(Value::as_table) {
        out.extend(entry_findings(entry));
    }
    out
}

fn entry_findings(entry: &Table) -> Vec<String> {
    let mut out = Vec::new();
    for key in entry.keys() {
        if !matches!(key.as_str(), "name" | "reason" | "task") {
            out.push(format!(
                "{UNPROVISIONED}: an entry has an unknown key `{key}`; use name, reason and task."
            ));
        }
    }
    let Some(name) = entry.get("name").and_then(Value::as_str) else {
        out.push(format!("{UNPROVISIONED}: an entry has no string `name`."));
        return out;
    };
    if !SCHEDULED_PUBLISH_JOBS.contains(&name) {
        out.push(format!(
            "{UNPROVISIONED}: `{name}` is not a scheduled publish job. The teeth cover only: {}.",
            SCHEDULED_PUBLISH_JOBS.join(", ")
        ));
    }
    if !entry
        .get("reason")
        .and_then(Value::as_str)
        .is_some_and(|reason| !reason.trim().is_empty())
    {
        out.push(format!(
            "{UNPROVISIONED}: `{name}` needs a non-empty `reason` saying why the credential is absent."
        ));
    }
    if !entry
        .get("task")
        .and_then(Value::as_str)
        .is_some_and(|task| TASK.is_match(task))
    {
        out.push(format!(
            "{UNPROVISIONED}: `{name}` needs a `task` naming the WHK task that tracks it, like WHK-1771."
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    const PIN: &str = "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1";

    fn good() -> String {
        format!(
            "name: CI\non:\n  pull_request:\npermissions:\n  contents: read\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: {PIN}\n      - uses: ./.github/actions/setup-rust\n"
        )
    }

    #[test]
    fn a_good_workflow_has_no_findings() {
        assert_eq!(workflow_findings("ci.yml", &good()), Vec::<String>::new());
    }

    #[test]
    fn each_mistake_is_caught() {
        let cases: [(&str, String, &str); 7] = [
            (
                "write by default",
                good().replace("  contents: read\n", "  contents: write\n"),
                "top-level permissions",
            ),
            (
                "extra default grant",
                good().replace("  contents: read\n", "  contents: read\n  actions: write\n"),
                "top-level permissions",
            ),
            (
                "pull_request_target",
                good().replace("  pull_request:", "  pull_request_target:"),
                "pull_request_target",
            ),
            (
                "self-hosted on a pull request",
                good().replace(
                    "runs-on: ubuntu-latest",
                    "runs-on: [self-hosted, macOS, ARM64, whelk-release]",
                ),
                "self-hosted runner",
            ),
            (
                "a tag in place of a SHA",
                good().replace(PIN, "actions/checkout@v7"),
                "full commit SHA",
            ),
            (
                "a SHA with no version note",
                good().replace(
                    PIN,
                    "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
                ),
                "full commit SHA",
            ),
            (
                "a short SHA",
                good().replace(PIN, "actions/checkout@3d3c42e # v7.0.1"),
                "full commit SHA",
            ),
        ];
        let failures: Vec<String> = cases
            .iter()
            .filter(|(_, text, expected)| {
                !workflow_findings("ci.yml", text)
                    .iter()
                    .any(|finding| finding.contains(expected))
            })
            .map(|(label, _, _)| label.to_string())
            .collect();
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn self_hosted_without_a_pull_request_passes() {
        let text = good()
            .replace("  pull_request:", "  push:\n    tags: [\"v*\"]")
            .replace(
                "runs-on: ubuntu-latest",
                "runs-on: [self-hosted, macOS, ARM64, whelk-release]",
            );
        assert_eq!(
            workflow_findings("release.yml", &text),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_missing_publish_job_is_caught() {
        let release = "jobs:\n  release-apple:\n    runs-on: x\n";
        let found = release_findings(release);
        assert_eq!(found.len(), SCHEDULED_PUBLISH_JOBS.len() - 1);
    }

    #[test]
    fn the_unprovisioned_file_is_validated() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(UNPROVISIONED);
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        fs::write(&path, "").unwrap();
        assert!(unprovisioned_findings(dir.path()).is_empty());

        fs::write(
            &path,
            "[[lane]]\nname = \"release-apple\"\nreason = \"identity not yet on the mini\"\ntask = \"WHK-1771\"\n",
        )
        .unwrap();
        assert!(unprovisioned_findings(dir.path()).is_empty());

        fs::write(
            &path,
            "[[lane]]\nname = \"not-a-job\"\nreason = \"x\"\ntask = \"WHK-1\"\n",
        )
        .unwrap();
        assert!(unprovisioned_findings(dir.path())
            .iter()
            .any(|f| f.contains("not a scheduled publish job")));

        fs::write(
            &path,
            "[[lane]]\nname = \"release-apple\"\nreason = \"  \"\ntask = \"nope\"\n",
        )
        .unwrap();
        let found = unprovisioned_findings(dir.path());
        assert!(found.iter().any(|f| f.contains("reason")));
        assert!(found.iter().any(|f| f.contains("task")));

        fs::remove_file(&path).unwrap();
        assert!(unprovisioned_findings(dir.path())
            .iter()
            .any(|f| f.contains("missing")));
    }

    #[test]
    fn the_real_workflows_pass() {
        let tree = Tree::at(crate::tree::repo_root());
        let outcome = run(&tree, &[]);
        assert!(outcome.ok, "{:#?}", outcome.lines);
    }
}
