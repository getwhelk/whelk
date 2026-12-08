//! WHK-1108: prove a Work session can run the workspace's own tests inside the
//! sandbox, with the toolchain carve-outs. Skips where the sandbox or the
//! toolchain is not on the host, so it is a no-op on a runner without them.

use std::path::PathBuf;

fn temp_workspace(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "whelk-{tag}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed),
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn run_tests_runs_a_real_cargo_suite_in_the_sandbox() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    if !whelk_sandbox::supported() {
        return;
    }
    if whelk_sandbox::which_on_env_path("cargo").is_none() {
        return;
    }

    let ws = temp_workspace("run-tests-it");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::write(
        ws.join("Cargo.toml"),
        "[package]\nname = \"probe\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[dependencies]\n",
    )
    .unwrap();
    std::fs::write(
        ws.join("src/lib.rs"),
        "#[test]\nfn two_plus_two() { assert_eq!(2 + 2, 4); }\n",
    )
    .unwrap();

    let out = whelk_tools::execute("run_tests", &serde_json::json!({}), &ws);
    let _ = std::fs::remove_dir_all(&ws);

    let out = out.expect("run_tests should not error");
    assert!(
        out.contains("test result: ok") && out.contains("two_plus_two"),
        "expected real cargo test output (the suite ran), got:\n{out}"
    );
}
