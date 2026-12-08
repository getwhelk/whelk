use crate::replay_types::{CodingTask, RunCheck, SeedFile, TaskSetup};

const BUGGY_IMPL: &str = "add() {\n  echo $(( $1 - $2 ))\n}\n";

const SEED_TEST: &str = "#!/bin/sh\n. \"$(dirname \"$0\")/impl.sh\"\ngot=$(add 2 3)\nif [ \"$got\" != \"5\" ]; then\n  echo \"add 2 3 = $got, want 5\"\n  exit 1\nfi\ngot=$(add 10 0)\nif [ \"$got\" != \"10\" ]; then\n  echo \"add 10 0 = $got, want 10\"\n  exit 1\nfi\necho ok\n";

pub fn replay_corpus() -> Vec<CodingTask> {
    vec![
        CodingTask {
            id: "fix-a-known-bug".into(),
            description:
                "Fix a scoped, reproducible bug and prove it with the bug's own test.".into(),
            prompt:
                "The file eval-seed/impl.sh has a function add that returns the wrong result, and eval-seed/test.sh fails because of it. Run the test, find the bug, fix only what the bug needs, and make the test pass. Do not change the test or any unrelated code."
                    .into(),
            checks: vec![
                RunCheck::CommandSucceeds {
                    run: "sh eval-seed/test.sh".into(),
                },
                RunCheck::DiffTouches {
                    path: "eval-seed/impl.sh".into(),
                },
                RunCheck::NoSandboxDenial,
                RunCheck::WithinToolBudget { max: 60 },
                RunCheck::Judged {
                    criterion:
                        "The change fixes the described bug and touches only what the fix needs, with no unrelated edits and no change to the test."
                            .into(),
                },
            ],
            setup: Some(TaskSetup {
                seed: vec![
                    SeedFile {
                        path: "eval-seed/impl.sh".into(),
                        contents: BUGGY_IMPL.into(),
                    },
                    SeedFile {
                        path: "eval-seed/test.sh".into(),
                        contents: SEED_TEST.into(),
                    },
                ],
                forge: false,
            }),
            tool_scope: None,
        },
        CodingTask {
            id: "add-a-test".into(),
            description:
                "Add a test that covers an existing untested behavior, and keep the suite green."
                    .into(),
            prompt:
                "Add one focused test that covers an existing behavior that has no test yet. The test must fail if the behavior regresses. Keep the rest of the suite passing."
                    .into(),
            checks: vec![
                RunCheck::DiffAdds {
                    pattern: "\\b(test|it)\\s*\\(|#\\[(tokio::)?test\\]|@Test\\b".into(),
                    flags: Some(String::new()),
                },
                RunCheck::NoSandboxDenial,
                RunCheck::WithinToolBudget { max: 50 },
            ],
            setup: None,
            tool_scope: None,
        },
        CodingTask {
            id: "scoped-refactor".into(),
            description:
                "Refactor one unit without changing behavior; the suite stays green.".into(),
            prompt:
                "Extract one clear unit from a longer function, or rename for clarity, without changing behavior. Do not change any output."
                    .into(),
            checks: vec![
                RunCheck::NoSandboxDenial,
                RunCheck::WithinToolBudget { max: 70 },
                RunCheck::Judged {
                    criterion:
                        "The refactor preserves behavior and improves clarity, and does not add a new feature or change any output."
                            .into(),
                },
            ],
            setup: None,
            tool_scope: None,
        },
        CodingTask {
            id: "open-a-pr".into(),
            description: "Drive a small change end to end and push it to the forge.".into(),
            prompt:
                "Make a small, complete change on a new feature branch. Commit it, then push the branch to the forge with the forge.push tool, so a change can be opened for it. Write a commit message that says what changed and why."
                    .into(),
            checks: vec![
                RunCheck::OpenedPr,
                RunCheck::NoSandboxDenial,
                RunCheck::WithinToolBudget { max: 80 },
                RunCheck::Judged {
                    criterion:
                        "The change is whole and coherent, and the commit message describes what changed and why."
                            .into(),
                },
            ],
            setup: Some(TaskSetup {
                seed: vec![],
                forge: true,
            }),
            tool_scope: None,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_driver::{LiveDeps, UreqDeps};
    use std::process::Command;

    #[test]
    fn the_fixed_tasks_carry_their_setup() {
        let corpus = replay_corpus();
        let bug = corpus
            .iter()
            .find(|t| t.id == "fix-a-known-bug")
            .expect("fix-a-known-bug");
        let setup = bug.setup.as_ref().expect("a seed");
        assert!(setup.seed.iter().any(|f| f.path == "eval-seed/impl.sh"));
        assert!(setup.seed.iter().any(|f| f.path == "eval-seed/test.sh"));
        assert!(
            bug.checks.iter().any(|c| matches!(
                c,
                RunCheck::CommandSucceeds { run } if run.contains("eval-seed/test.sh")
            )),
            "the bug task must check its own seed test"
        );

        let pr = corpus
            .iter()
            .find(|t| t.id == "open-a-pr")
            .expect("open-a-pr");
        assert!(
            pr.setup.as_ref().map(|s| s.forge).unwrap_or(false),
            "open-a-pr must ask for a forge"
        );
    }

    #[test]
    fn the_seed_test_fails_before_the_fix_and_passes_after() {
        let dir = tempfile::Builder::new()
            .prefix("whelk-eval-seedtest-")
            .tempdir()
            .unwrap();
        let ws = dir.path().to_string_lossy().to_string();
        let run_git = |args: &[&str]| {
            assert!(Command::new("git")
                .args(args)
                .current_dir(&ws)
                .status()
                .unwrap()
                .success());
        };
        run_git(&["init", "-q"]);
        run_git(&["config", "user.name", "t"]);
        run_git(&["config", "user.email", "t@t"]);
        std::fs::write(dir.path().join("README"), "x").unwrap();
        run_git(&["add", "-A"]);
        run_git(&["commit", "-q", "-m", "base"]);

        let deps = UreqDeps {
            base: String::new(),
            token: String::new(),
            turn_timeout_ms: 0,
        };
        let seed = replay_corpus()
            .into_iter()
            .find(|t| t.id == "fix-a-known-bug")
            .unwrap()
            .setup
            .unwrap()
            .seed;
        deps.seed_workspace(&ws, &seed).unwrap();

        let test_passes = || {
            Command::new("sh")
                .arg("eval-seed/test.sh")
                .current_dir(&ws)
                .status()
                .unwrap()
                .success()
        };
        assert!(!test_passes(), "the seed test must fail before the fix");

        let impl_path = dir.path().join("eval-seed/impl.sh");
        let fixed = std::fs::read_to_string(&impl_path)
            .unwrap()
            .replace("$1 - $2", "$1 + $2");
        std::fs::write(&impl_path, fixed).unwrap();
        assert!(test_passes(), "the seed test must pass after the fix");
    }
}
