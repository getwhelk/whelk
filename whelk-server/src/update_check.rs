use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::lock::LockRecover;

const TTL: Duration = Duration::from_secs(3600);
const LIMIT: Duration = Duration::from_secs(30);

static CACHE: Mutex<Option<(Instant, serde_json::Value)>> = Mutex::new(None);

pub async fn report() -> serde_json::Value {
    let mut report = match fresh(&CACHE, Instant::now()) {
        Some(cached) => cached,
        None => {
            let report = parse(run_cli().await);
            *CACHE.lock_recover() = Some((Instant::now(), report.clone()));
            report
        }
    };
    report["auto_update"] = timer_installed().into();
    report
}

fn timer_installed() -> bool {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    config.is_some_and(|dir| dir.join("systemd/user/whelk-server-update.timer").is_file())
}

fn fresh(
    cache: &Mutex<Option<(Instant, serde_json::Value)>>,
    now: Instant,
) -> Option<serde_json::Value> {
    let held = cache.lock_recover();
    held.as_ref()
        .filter(|(at, _)| now.duration_since(*at) < TTL)
        .map(|(_, report)| report.clone())
}

fn cli_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("whelk")))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("whelk"))
}

async fn run_cli() -> Result<String, String> {
    let mut command = tokio::process::Command::new(cli_path());
    command
        .args(["server", "update", "--check", "--json", "--running"])
        .arg(env!("CARGO_PKG_VERSION"))
        .kill_on_drop(true);
    let output = tokio::time::timeout(LIMIT, command.output())
        .await
        .map_err(|_| "The update check took more than 30 seconds.".to_string())?
        .map_err(|why| {
            format!("The whelk CLI could not run ({why}). Install it beside the server with `whelk server install`.")
        })?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if detail.is_empty() {
            "The update check failed.".to_string()
        } else {
            detail
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn parse(output: Result<String, String>) -> serde_json::Value {
    let unavailable = |reason: String| {
        serde_json::json!({
            "current": env!("CARGO_PKG_VERSION"),
            "latest": null,
            "available": false,
            "channel": null,
            "reason": reason,
        })
    };
    match output {
        Err(reason) => unavailable(reason),
        Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(report) if report.get("available").is_some_and(|it| it.is_boolean()) => report,
            _ => unavailable("The update check gave an answer that is not readable.".to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_answer_passes_through() {
        let text =
            r#"{"current":"2026.9.0","latest":"2026.10.0","available":true,"channel":"live"}"#;
        let report = parse(Ok(text.to_string()));
        assert_eq!(report["available"], true);
        assert_eq!(report["latest"], "2026.10.0");
    }

    #[test]
    fn a_failed_check_is_never_an_error() {
        let report = parse(Err("no network".to_string()));
        assert_eq!(report["available"], false);
        assert_eq!(report["reason"], "no network");
        let report = parse(Ok("not json".to_string()));
        assert_eq!(report["available"], false);
        assert!(report["reason"].as_str().is_some());
    }

    #[test]
    fn the_cache_holds_for_an_hour() {
        let cache = Mutex::new(None);
        let now = Instant::now();
        assert!(fresh(&cache, now).is_none());
        *cache.lock_recover() = Some((now, serde_json::json!({ "available": true })));
        assert!(fresh(&cache, now + Duration::from_secs(3599)).is_some());
        assert!(fresh(&cache, now + Duration::from_secs(3600)).is_none());
    }
}
