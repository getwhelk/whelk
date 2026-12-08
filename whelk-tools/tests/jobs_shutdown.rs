#![cfg(unix)]

use std::time::{Duration, Instant};

fn alive(pid: i32) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[test]
fn stopping_every_job_kills_the_processes_a_job_started() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = std::env::temp_dir().join(format!("whelk-jobs-shutdown-{}", std::process::id()));
    std::fs::create_dir_all(&ws).unwrap();
    whelk_tools::execute(
        "job_start",
        &serde_json::json!({ "command": "sleep 300 & echo $! > child.pid; wait" }),
        &ws,
    )
    .unwrap();
    let pid_file = ws.join("child.pid");
    let started = Instant::now();
    let child: i32 = loop {
        if let Some(pid) = std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|text| text.trim().parse().ok())
        {
            break pid;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the job never started"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(alive(child));

    whelk_tools::jobs::stop_every_job();

    let stopped = Instant::now();
    while alive(child) && stopped.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!alive(child), "the job's child {child} outlived the stop");
    let _ = std::fs::remove_dir_all(&ws);
}
