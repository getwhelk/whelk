use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;

use super::args::{parse, self_test_moved};
use super::text::plain;
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "lint-no-google";

const ALLOWED: [(&str, &str); 4] = [
    (
        "com.google.guava",
        "an Apache-2 stub interface, no implementation and no service",
    ),
    (
        "com.google.common.util.concurrent",
        "the class form of the same stub",
    ),
    (
        "com.google.errorprone",
        "compile-time annotations, no runtime behavior",
    ),
    (
        "com.google.j2objc",
        "compile-time annotations, no runtime behavior",
    ),
];

static COORDINATE: LazyLock<Regex> = LazyLock::new(|| plain(r"com\.google\.[A-Za-z0-9_.]+"));
static CLASS_PATH: LazyLock<Regex> = LazyLock::new(|| plain(r"com/google/[A-Za-z0-9_/$]+"));

pub fn run(_: &Tree, args: &[String]) -> Outcome {
    let parsed = match parse(GATE, args, &["--classpath", "--dex"], &["--self-test"]) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    let classpath = parsed.value("--classpath");
    let dex = parsed.value("--dex");
    let self_test = parsed.flag("--self-test");
    let chosen =
        usize::from(classpath.is_some()) + usize::from(dex.is_some()) + usize::from(self_test);
    if chosen != 1 {
        return Outcome::usage(format!(
            "xtask {GATE} takes exactly one of --classpath <file>, --dex <directory> and --self-test. \
             Run it as `xtask {GATE} --classpath build/foss-deps.txt`."
        ));
    }
    if self_test {
        return Outcome::usage(self_test_moved(GATE));
    }
    match (classpath, dex) {
        (Some(path), _) => check_classpath(Path::new(path)),
        (_, Some(directory)) => check_dex(Path::new(directory)),
        _ => unreachable!("exactly one mode was chosen"),
    }
}

fn is_allowed(name: &str) -> bool {
    ALLOWED.iter().any(|(prefix, _)| {
        name == *prefix
            || name
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('.'))
    })
}

fn findings_in_classpath(text: &str) -> BTreeSet<String> {
    COORDINATE
        .find_iter(text)
        .map(|found| found.as_str())
        .filter(|name| !is_allowed(name))
        .map(str::to_string)
        .collect()
}

fn findings_in_strings(text: &str) -> BTreeSet<String> {
    CLASS_PATH
        .find_iter(text)
        .map(|found| found.as_str().replace('/', "."))
        .filter(|dotted| !is_allowed(dotted))
        .map(|dotted| dotted.split('.').take(4).collect::<Vec<_>>().join("."))
        .collect()
}

fn report(kind: &str, findings: &BTreeSet<String>) -> Outcome {
    if findings.is_empty() {
        return Outcome::pass(vec![format!("==> {kind}: no Google code")]);
    }
    let mut lines = vec![format!(
        "::error::the foss channel carries Google code ({kind})"
    )];
    lines.extend(findings.iter().map(|name| format!("  {name}")));
    lines.push(String::new());
    lines.push(
        "If this belongs in the play flavor, move it there. If it is genuinely inert, add it to \
         ALLOWED in xtask/src/gates/no_google.rs with the reason, and say the same thing in the \
         manifest comment."
            .to_string(),
    );
    Outcome::fail(lines)
}

fn check_classpath(path: &Path) -> Outcome {
    match std::fs::read(path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => report("runtime classpath", &findings_in_classpath(&text)),
            Err(_) => Outcome::fail(vec![format!(
                "{} is not UTF-8, so it is not a Gradle dependency tree. Write it again with \
                 ./gradlew -q :app:dependencies --configuration fossReleaseRuntimeClasspath.",
                path.display()
            )]),
        },
        Err(error) => Outcome::fail(vec![format!(
            "{} cannot be read: {error}. Write the dependency tree first, with \
             ./gradlew -q :app:dependencies --configuration fossReleaseRuntimeClasspath > {}",
            path.display(),
            path.display()
        )]),
    }
}

fn dex_files(directory: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with("classes") && name.ends_with(".dex") && name.len() >= 11
        })
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found
}

fn check_dex(directory: &Path) -> Outcome {
    let dexes = dex_files(directory);
    if dexes.is_empty() {
        return Outcome::fail(vec![format!(
            "::error::no classes*.dex under {}, so nothing was checked",
            directory.display()
        )]);
    }
    let mut findings = BTreeSet::new();
    for dex in &dexes {
        let output = match Command::new("strings").arg("-a").arg(dex).output() {
            Ok(output) if output.status.success() => output,
            Ok(output) => {
                return Outcome::fail(vec![format!(
                "strings -a {} exited {}. Check that the file is a dex, then run the gate again.",
                dex.display(),
                output.status
            )])
            }
            Err(error) => {
                return Outcome::fail(vec![format!(
                    "strings could not start: {error}. Install binutils, then run the gate again."
                )])
            }
        };
        findings.extend(findings_in_strings(&String::from_utf8_lossy(
            &output.stdout,
        )));
    }
    report(&format!("shipped dex ({} file(s))", dexes.len()), &findings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_self_test_case() {
        let tree = "+--- com.google.android.datatransport:transport-backend-cct:3.1.9\n";
        let cases = [
            (
                "a classpath carrying Clearcut is a finding",
                !findings_in_classpath(tree).is_empty(),
            ),
            (
                "and it is named as the library, not as a class",
                findings_in_strings("Lcom/google/android/datatransport/runtime/TransportRuntime;")
                    .contains("com.google.android.datatransport"),
            ),
            (
                "ML Kit is still a finding",
                !findings_in_classpath("+--- com.google.mlkit:genai-prompt:1.0.0\n").is_empty(),
            ),
            (
                "Play Services is still a finding",
                !findings_in_classpath("+--- com.google.android.gms:play-services-base:18.0.0\n")
                    .is_empty(),
            ),
            (
                "a Google library invented tomorrow is a finding",
                !findings_in_classpath("+--- com.google.somethingnew:widget:1.0.0\n").is_empty(),
            ),
            (
                "the listenablefuture stub is not a finding",
                findings_in_classpath(
                    "+--- com.google.guava:listenablefuture:9999.0-empty-to-avoid-conflict-with-guava\n",
                )
                .is_empty(),
            ),
            (
                "nor is its class in the dex",
                findings_in_strings("Lcom/google/common/util/concurrent/ListenableFuture;")
                    .is_empty(),
            ),
            (
                "nor are the compile-time annotations",
                findings_in_classpath(
                    "+--- com.google.errorprone:error_prone_annotations:2.15.0\n",
                )
                .is_empty(),
            ),
            (
                "a dependency tree with no Google in it is clean",
                findings_in_classpath("+--- androidx.work:work-runtime:2.9.0\n").is_empty(),
            ),
        ];
        let failed: Vec<&str> = cases
            .iter()
            .filter(|(_, ok)| !ok)
            .map(|(name, _)| *name)
            .collect();
        assert!(failed.is_empty(), "{failed:#?}");
    }

    #[test]
    fn a_relative_classpath_reads_from_the_working_directory_and_names_clearcut() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let file = dir.path().join("play-deps.txt");
        std::fs::write(
            &file,
            "+--- com.google.android.datatransport:transport-api:3.1.0\n+--- com.google.guava:listenablefuture:1.0\n",
        )
        .expect("the file");
        let outcome = check_classpath(&file);
        assert_eq!(outcome.status, 1);
        assert_eq!(
            outcome.lines[..2],
            [
                "::error::the foss channel carries Google code (runtime classpath)".to_string(),
                "  com.google.android.datatransport".to_string()
            ]
        );
        assert!(!check_classpath(&dir.path().join("gone.txt")).ok);
    }

    #[test]
    fn the_mode_is_required_and_exclusive() {
        let tree = Tree::at(std::path::PathBuf::from("."));
        assert_eq!(run(&tree, &[]).status, 2);
        let both = ["--classpath", "a", "--dex", "b"].map(String::from);
        assert_eq!(run(&tree, &both).status, 2);
    }
}
