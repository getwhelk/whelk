use std::process::Command;

fn run(env: &[(&str, &str)]) -> (Option<i32>, String) {
    let home = std::env::temp_dir().join(format!("whelk-old-names-{}", std::process::id()));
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
fn a_server_with_an_old_name_and_no_new_twin_refuses_and_names_it() {
    let (code, stderr) = run(&[
        ("WHELK_HUB_TOKEN", "an-operator-secret"),
        ("WHELK_HUB_HOST", "127.0.0.1"),
    ]);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("WHELK_HUB_HOST, WHELK_HUB_TOKEN"),
        "{stderr}"
    );
    assert!(stderr.contains("whelk server update"), "{stderr}");
    assert!(!stderr.contains("an-operator-secret"), "{stderr}");
}

#[test]
fn an_old_name_beside_its_new_twin_is_not_the_refusal() {
    let (code, stderr) = run(&[("WHELK_HUB_TOKEN", "old"), ("WHELK_SERVER_TOKEN", "")]);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(!stderr.contains("WHELK_HUB_TOKEN"), "{stderr}");
    assert!(stderr.contains("insecure bearer token"), "{stderr}");
}
