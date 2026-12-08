use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Vitals {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cores: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_total: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_free: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uptime: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thermal_pressure: Option<String>,
    pub sessions: usize,
    pub loops: usize,
}

pub fn read(sessions: usize, loops: usize) -> Vitals {
    let machine = machine_snapshot();
    Vitals {
        load: machine.load,
        cores: std::thread::available_parallelism()
            .ok()
            .map(|n| n.get() as u32),
        memory_total: machine.memory_total,
        memory_free: machine.memory_free,
        uptime: machine.uptime,
        thermal_pressure: machine.thermal_pressure,
        sessions,
        loops,
    }
}

#[derive(Clone)]
struct MachineSnapshot {
    load: Option<[f64; 3]>,
    memory_total: Option<u64>,
    memory_free: Option<u64>,
    uptime: Option<u64>,
    thermal_pressure: Option<String>,
}

/// How long a reading of the machine is reused. On macOS each field is a
/// process (`sysctl`, `vm_stat`, `pmset`); a client polling `/vitals` must not
/// spawn four of them per request.
const SNAPSHOT_TTL: std::time::Duration = std::time::Duration::from_secs(5);

fn machine_snapshot() -> MachineSnapshot {
    use crate::lock::LockRecover;
    use std::sync::Mutex;
    use std::time::Instant;
    static LAST: Mutex<Option<(Instant, MachineSnapshot)>> = Mutex::new(None);
    let mut last = LAST.lock_recover();
    if let Some((taken, snapshot)) = last.as_ref() {
        if taken.elapsed() < SNAPSHOT_TTL {
            return snapshot.clone();
        }
    }
    let fresh = MachineSnapshot {
        load: load_average(),
        memory_total: memory_total(),
        memory_free: memory_free(),
        uptime: uptime_seconds(),
        thermal_pressure: thermal_pressure(),
    };
    *last = Some((Instant::now(), fresh.clone()));
    fresh
}

fn load_average() -> Option<[f64; 3]> {
    #[cfg(target_os = "linux")]
    {
        let raw = std::fs::read_to_string("/proc/loadavg").ok()?;
        let mut parts = raw.split_whitespace();
        let one = parts.next()?.parse().ok()?;
        let five = parts.next()?.parse().ok()?;
        let fifteen = parts.next()?.parse().ok()?;
        return Some([one, five, fifteen]);
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "vm.loadavg"])
            .output()
            .ok()?;
        let raw = String::from_utf8_lossy(&out.stdout);
        let values: Vec<f64> = raw
            .trim()
            .trim_matches(|c| c == '{' || c == '}')
            .split_whitespace()
            .filter_map(|v| v.parse().ok())
            .collect();
        if values.len() >= 3 {
            return Some([values[0], values[1], values[2]]);
        }
        return None;
    }
    #[allow(unreachable_code)]
    None
}

fn memory_total() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        sysctl_u64("hw.memsize")
    }
    #[cfg(not(target_os = "macos"))]
    {
        meminfo_kib("MemTotal").map(|k| k * 1024)
    }
}

#[cfg(target_os = "macos")]
fn sysctl_u64(name: &str) -> Option<u64> {
    let out = std::process::Command::new("sysctl")
        .args(["-n", name])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

#[cfg(not(target_os = "macos"))]
fn meminfo_kib(key: &str) -> Option<u64> {
    let raw = std::fs::read_to_string("/proc/meminfo").ok()?;
    raw.lines()
        .find(|l| l.starts_with(key))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

fn memory_free() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        page_free_bytes()
    }
    #[cfg(not(target_os = "macos"))]
    {
        meminfo_kib("MemAvailable").map(|k| k * 1024)
    }
}

#[cfg(target_os = "macos")]
fn page_free_bytes() -> Option<u64> {
    let out = std::process::Command::new("vm_stat").output().ok()?;
    let raw = String::from_utf8_lossy(&out.stdout);
    let page_size: u64 = raw
        .lines()
        .next()?
        .split_whitespace()
        .find_map(|w| w.parse().ok())
        .unwrap_or(4096);
    let pages = |key: &str| -> u64 {
        raw.lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().last())
            .map(|v| v.trim_end_matches('.'))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
    };
    Some((pages("Pages free") + pages("Pages inactive")) * page_size)
}

fn uptime_seconds() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let raw = std::fs::read_to_string("/proc/uptime").ok()?;
        return raw
            .split_whitespace()
            .next()?
            .parse::<f64>()
            .ok()
            .map(|s| s as u64);
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "kern.boottime"])
            .output()
            .ok()?;
        let raw = String::from_utf8_lossy(&out.stdout);
        let boot: u64 = raw
            .split("sec = ")
            .nth(1)?
            .split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs();
        return now.checked_sub(boot);
    }
    #[allow(unreachable_code)]
    None
}

fn thermal_pressure() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("pmset")
            .args(["-g", "therm"])
            .output()
            .ok()?;
        let raw = String::from_utf8_lossy(&out.stdout);
        let speed: u32 = raw
            .lines()
            .find(|l| l.contains("CPU_Speed_Limit"))
            .and_then(|l| l.split('=').nth(1))
            .and_then(|v| v.trim().parse().ok())?;
        return Some(
            match speed {
                100 => "nominal",
                70..=99 => "moderate",
                _ => "heavy",
            }
            .to_string(),
        );
    }
    #[allow(unreachable_code)]
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_answers_what_it_can() {
        let vitals = read(3, 1);
        assert_eq!(vitals.sessions, 3);
        assert_eq!(vitals.loops, 1);
        assert!(vitals.cores.unwrap_or(0) > 0);
    }

    #[test]
    fn absent_fields_are_omitted_rather_than_zeroed() {
        let vitals = Vitals {
            sessions: 0,
            loops: 0,
            ..Default::default()
        };
        let json = serde_json::to_value(&vitals).unwrap();
        let object = json.as_object().unwrap();
        assert!(!object.contains_key("load"));
        assert!(!object.contains_key("thermal_pressure"));
        assert!(!object.contains_key("memory_free"));
        assert_eq!(object["sessions"], 0);
        assert_eq!(object["loops"], 0);
    }

    #[test]
    fn load_average_is_three_numbers_or_nothing() {
        if let Some(load) = load_average() {
            assert!(load.iter().all(|v| *v >= 0.0));
        }
    }
}
