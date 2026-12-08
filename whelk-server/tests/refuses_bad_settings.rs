use std::process::Command;

fn run(env: &[(&str, &str)]) -> (Option<i32>, String) {
    let home = std::env::temp_dir().join(format!("whelk-bad-settings-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_whelk-server"))
        .env_clear()
        .env("HOME", &home)
        .env("PATH", "/usr/bin:/bin")
        .env("WHELK_SERVER_PORT", "1")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn a_model_timeout_outside_its_range_stops_the_server_and_names_the_setting() {
    let (code, stderr) = run(&[("WHELK_SERVER_MODEL_RESPONSE_TIMEOUT_SECS", "5")]);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("WHELK_SERVER_MODEL_RESPONSE_TIMEOUT_SECS is \"5\""),
        "{stderr}"
    );
    assert!(stderr.contains("from 10 to 7200"), "{stderr}");
    assert!(
        !stderr.contains("insecure bearer token"),
        "the timeout refusal comes before the server reads its token: {stderr}"
    );
}

#[test]
fn a_persistence_switch_that_is_not_true_or_false_stops_the_server() {
    let (code, stderr) = run(&[("WHELK_SERVER_PERSIST_PERSONAL_SESSIONS", "yes")]);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("WHELK_SERVER_PERSIST_PERSONAL_SESSIONS is \"yes\""),
        "{stderr}"
    );
    assert!(stderr.contains("true or false"), "{stderr}");
}
