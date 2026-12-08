use std::sync::OnceLock;

use serde::Serialize;
use whelk_core::routing::RouterTask;

pub const KEYWORD: &str = "certified";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Job {
    Chat,
    Coding,
    ToolUse,
    Review,
}

impl Job {
    pub const ALL: [Job; 4] = [Job::Chat, Job::Coding, Job::ToolUse, Job::Review];

    pub fn wire(self) -> &'static str {
        match self {
            Job::Chat => "chat",
            Job::Coding => "coding",
            Job::ToolUse => "tool_use",
            Job::Review => "review",
        }
    }

    pub fn for_task(task: RouterTask) -> Job {
        match task {
            RouterTask::General | RouterTask::Research => Job::Chat,
            RouterTask::Code => Job::Coding,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Memory {
    Unified,
    Vram,
}

impl Memory {
    fn phrase(self) -> &'static str {
        match self {
            Memory::Unified => "of unified memory on Apple silicon",
            Memory::Vram => "of GPU memory",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Hardware {
    pub memory: Memory,
    pub gb: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Tier {
    pub memory: Memory,
    pub gb: u32,
}

impl Tier {
    pub fn describe(self) -> String {
        format!("{} GB or more {}", self.gb, self.memory.phrase())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct EvalRun {
    pub task: &'static str,
    pub date: &'static str,
    pub suite: &'static str,
    pub harness: &'static str,
    pub served_as: &'static str,
    pub hardware: &'static str,
    pub result: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Pin {
    pub task: &'static str,
    pub since: &'static str,
    pub served_as: &'static str,
    pub hardware: &'static str,
    pub note: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Provenance {
    Evaluated(EvalRun),
    Pinned(Pin),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Certified {
    pub tier: Tier,
    pub repo: &'static str,
    pub revision: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quant: Option<&'static str>,
    pub license: &'static str,
    pub engine: &'static str,
    pub provenance: Provenance,
    pub meets: &'static [Job],
}

impl Certified {
    pub fn meets(&self, job: Job) -> bool {
        self.meets.contains(&job)
    }
}

const fn unified(gb: u32) -> Tier {
    Tier {
        memory: Memory::Unified,
        gb,
    }
}

const fn vram(gb: u32) -> Tier {
    Tier {
        memory: Memory::Vram,
        gb,
    }
}

pub const TIERS: &[Tier] = &[
    unified(16),
    unified(32),
    unified(64),
    unified(128),
    unified(256),
    unified(512),
    vram(8),
    vram(12),
    vram(16),
    vram(24),
    vram(32),
    vram(48),
    vram(80),
];

pub const CATALOG: &[Certified] = &[
    Certified {
        tier: unified(128),
        repo: "lmstudio-community/Qwen3.8-27B-MLX-4bit",
        revision: "6067b15cf581666a4aecf6af3afaba4bb5efc20c",
        quant: None,
        license: "apache-2.0",
        engine: "mlx",
        provenance: Provenance::Evaluated(EvalRun {
            task: "WHK-1267",
            date: "2026-10-03",
            suite: "eval/coding-run.ts",
            harness: "whelk",
            served_as: "lmstudio/qwen3.8-27b-mlx",
            hardware: "Apple M5 Max, 128 GB unified memory",
            result: "add-a-test and scoped-refactor finished with the suite green, 0 false solves, about 16 tokens/s",
        }),
        meets: &[],
    },
    Certified {
        tier: unified(64),
        repo: "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF",
        revision: "b17cb02dd882d5b6ab62fc777ad2995f19668350",
        quant: Some("Q8_0"),
        license: "apache-2.0",
        engine: "llama",
        provenance: Provenance::Pinned(Pin {
            task: "WHK-1596",
            since: "2026-10-13",
            served_as: "llama/qwen3-coder-30b-a3b-instruct",
            hardware: "Apple silicon, 64 GB unified memory",
            note: "the daily-driver model (WHK-1432); pinned to this revision, not yet measured by the coding eval",
        }),
        meets: &[],
    },
];

pub fn tier_for(hardware: Hardware) -> Option<Tier> {
    TIERS
        .iter()
        .filter(|tier| tier.memory == hardware.memory && tier.gb <= hardware.gb)
        .max_by_key(|tier| tier.gb)
        .copied()
}

pub fn certified_for(tier: Tier) -> Option<&'static Certified> {
    CATALOG.iter().find(|entry| entry.tier == tier)
}

pub fn pick(hardware: Option<Hardware>) -> Result<&'static Certified, String> {
    let Some(hardware) = hardware else {
        return Err("Whelk Server cannot read the unified memory or the GPU memory of this machine, so it cannot pick a certified model. Name a model as owner/name in WHELK_MODEL_HOST_MODEL, then restart Whelk Server.".to_string());
    };
    let Some(tier) = tier_for(hardware) else {
        return Err(format!(
            "this machine has {} GB {}, which is below the smallest tier, so no model is certified for it. Name a model as owner/name in WHELK_MODEL_HOST_MODEL, then restart Whelk Server.",
            hardware.gb,
            hardware.memory.phrase()
        ));
    };
    certified_for(tier).ok_or_else(|| {
        format!(
            "no model is certified for the tier of {}, because no coding eval measured a model on it. Name a model as owner/name in WHELK_MODEL_HOST_MODEL, then restart Whelk Server.",
            tier.describe()
        )
    })
}

pub fn chosen(
    raw: Option<&str>,
    hardware: impl FnOnce() -> Option<Hardware>,
) -> Option<&'static Certified> {
    raw.filter(|value| value.trim().eq_ignore_ascii_case(KEYWORD))
        .and_then(|_| pick(hardware()).ok())
}

pub struct Wanted {
    pub repo: Option<String>,
    pub revision: String,
    pub quant: Option<String>,
    pub refused: Option<String>,
}

pub fn split_quant(spec: &str) -> (String, Option<String>) {
    match spec.rsplit_once(':') {
        Some((repo, quant)) if !quant.is_empty() && !quant.contains('/') && repo.contains('/') => {
            (repo.to_string(), Some(quant.to_string()))
        }
        _ => (spec.to_string(), None),
    }
}

pub fn resolve(raw: Option<String>, hardware: impl FnOnce() -> Option<Hardware>) -> Wanted {
    match raw {
        Some(value) if value.eq_ignore_ascii_case(KEYWORD) => match pick(hardware()) {
            Ok(entry) => Wanted {
                repo: Some(entry.repo.to_string()),
                revision: entry.revision.to_string(),
                quant: entry.quant.map(str::to_string),
                refused: None,
            },
            Err(why) => Wanted {
                repo: None,
                revision: "main".to_string(),
                quant: None,
                refused: Some(why),
            },
        },
        Some(value) => {
            let (repo, quant) = split_quant(&value);
            Wanted {
                repo: Some(repo),
                revision: "main".to_string(),
                quant,
                refused: None,
            }
        }
        None => Wanted {
            repo: None,
            revision: "main".to_string(),
            quant: None,
            refused: None,
        },
    }
}

pub fn report(hardware: Option<Hardware>) -> serde_json::Value {
    let tier = hardware.and_then(tier_for);
    let (entry, reason) = match pick(hardware) {
        Ok(entry) => (Some(entry), None),
        Err(why) => (None, Some(why)),
    };
    serde_json::json!({
        "hardware": hardware,
        "tier": tier,
        "certified": entry,
        "reason": reason,
        "catalog": CATALOG,
        "tiers": TIERS,
    })
}

pub fn parse_gpu_mib(text: &str) -> Option<u64> {
    text.lines()
        .filter_map(|line| line.trim().parse::<u64>().ok())
        .max()
}

pub fn gb_of(bytes: u64) -> u32 {
    let gib = 1u64 << 30;
    ((bytes + gib / 2) / gib) as u32
}

pub fn detected() -> Option<Hardware> {
    static DETECTED: OnceLock<Option<Hardware>> = OnceLock::new();
    *DETECTED.get_or_init(detect)
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = whelk_connectors::child_env::command(program)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn detect() -> Option<Hardware> {
    if cfg!(target_os = "macos") {
        let arm = output("/usr/sbin/sysctl", &["-n", "hw.optional.arm64"])?;
        if arm != "1" {
            return None;
        }
        let bytes = output("/usr/sbin/sysctl", &["-n", "hw.memsize"])?
            .parse::<u64>()
            .ok()?;
        return Some(Hardware {
            memory: Memory::Unified,
            gb: gb_of(bytes),
        });
    }
    let mib = parse_gpu_mib(&output(
        "nvidia-smi",
        &["--query-gpu=memory.total", "--format=csv,noheader,nounits"],
    )?)?;
    Some(Hardware {
        memory: Memory::Vram,
        gb: gb_of(mib << 20),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac(gb: u32) -> Option<Hardware> {
        Some(Hardware {
            memory: Memory::Unified,
            gb,
        })
    }

    #[test]
    fn a_128_gb_mac_gets_the_model_the_coding_eval_certified() {
        let entry = pick(mac(128)).expect("certified");
        assert_eq!(entry.repo, "lmstudio-community/Qwen3.8-27B-MLX-4bit");
        assert_eq!(entry.license, "apache-2.0");
        let Provenance::Evaluated(run) = entry.provenance else {
            panic!("the 128 GB model is eval-measured");
        };
        assert_eq!(run.task, "WHK-1267");
        assert_eq!(entry.engine, "mlx");
    }

    #[test]
    fn a_64_gb_mac_serves_the_pinned_daily_driver() {
        let entry = pick(mac(64)).expect("the 64 GB tier has a pinned model");
        assert_eq!(entry.repo, "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF");
        assert_eq!(entry.quant, Some("Q8_0"));
        assert_eq!(entry.engine, "llama");
        let Provenance::Pinned(pin) = entry.provenance else {
            panic!("the 64 GB model is a pin, not an eval run");
        };
        assert_eq!(pin.task, "WHK-1596");
        assert!(pin.note.contains("not yet measured"));
    }

    #[test]
    fn memory_between_two_tiers_takes_the_lower_tier() {
        assert_eq!(
            tier_for(Hardware {
                memory: Memory::Unified,
                gb: 192
            }),
            Some(unified(128))
        );
        assert_eq!(
            tier_for(Hardware {
                memory: Memory::Vram,
                gb: 24
            }),
            Some(vram(24))
        );
        assert_eq!(
            tier_for(Hardware {
                memory: Memory::Unified,
                gb: 8
            }),
            None
        );
    }

    #[test]
    fn a_tier_with_no_eval_run_has_no_certified_model() {
        let why = pick(mac(16)).expect_err("no model on the 16 GB tier");
        assert!(why.contains("no model is certified"), "{why}");
        assert!(why.contains("16 GB or more of unified memory"), "{why}");
        let why = pick(mac(512)).expect_err("a larger tier is its own tier");
        assert!(why.contains("512 GB"), "{why}");
        let why = pick(Some(Hardware {
            memory: Memory::Vram,
            gb: 80,
        }))
        .expect_err("no gpu eval");
        assert!(why.contains("GPU memory"), "{why}");
    }

    #[test]
    fn unreadable_hardware_and_too_little_memory_are_refused_with_the_fix() {
        assert!(pick(None).unwrap_err().contains("WHELK_MODEL_HOST_MODEL"));
        assert!(pick(mac(8))
            .unwrap_err()
            .contains("below the smallest tier"));
    }

    #[test]
    fn every_entry_sits_on_a_tier_names_a_pinned_commit_and_a_license() {
        for entry in CATALOG {
            assert!(TIERS.contains(&entry.tier), "{} is on no tier", entry.repo);
            assert!(
                entry.revision.len() == 40 && entry.revision.chars().all(|c| c.is_ascii_hexdigit()),
                "{} must pin a commit, so a later push cannot change what was certified",
                entry.repo
            );
            assert!(!entry.license.is_empty());
            match entry.provenance {
                Provenance::Evaluated(run) => {
                    assert!(!run.task.is_empty() && !run.result.is_empty())
                }
                Provenance::Pinned(pin) => assert!(!pin.task.is_empty() && !pin.note.is_empty()),
            }
            assert!(crate::model_store::validate_repo(entry.repo).is_ok());
            assert_eq!(
                CATALOG
                    .iter()
                    .filter(|other| other.tier == entry.tier)
                    .count(),
                1,
                "one certified model per tier"
            );
        }
    }

    #[test]
    fn every_entry_is_served_by_the_engine_it_names() {
        for entry in CATALOG {
            let spec = crate::engine::KNOWN
                .iter()
                .chain(std::iter::once(&crate::engine::BUNDLED))
                .find(|spec| spec.id == entry.engine)
                .expect("the engine is one Whelk Server knows how to start");
            assert!(crate::engine::supports(spec, entry.repo), "{}", entry.repo);
        }
    }

    #[test]
    fn the_keyword_resolves_to_the_pinned_commit_and_a_repo_passes_through() {
        let wanted = resolve(Some("Certified".to_string()), || mac(128));
        assert_eq!(wanted.repo.as_deref(), Some(CATALOG[0].repo));
        assert_eq!(wanted.revision, CATALOG[0].revision);
        assert!(wanted.refused.is_none());

        let wanted = resolve(Some("certified".to_string()), || mac(32));
        assert!(wanted.repo.is_none());
        assert!(wanted.refused.is_some());

        let wanted = resolve(Some("org/model".to_string()), || {
            panic!("not read for a repo")
        });
        assert_eq!(wanted.repo.as_deref(), Some("org/model"));
        assert_eq!(wanted.revision, "main");

        assert!(resolve(None, || panic!("not read")).repo.is_none());
    }

    #[test]
    fn the_report_names_the_tier_the_pick_and_the_whole_catalog() {
        let value = report(mac(128));
        assert_eq!(value["tier"]["memory"], "unified");
        assert_eq!(value["tier"]["gb"], 128);
        assert_eq!(value["certified"]["license"], "apache-2.0");
        assert_eq!(value["certified"]["provenance"]["kind"], "evaluated");
        assert_eq!(value["certified"]["provenance"]["task"], "WHK-1267");
        assert!(value["reason"].is_null());
        assert_eq!(
            value["catalog"].as_array().map(Vec::len),
            Some(CATALOG.len())
        );

        let value = report(mac(64));
        assert_eq!(
            value["certified"]["repo"],
            "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF"
        );
        assert_eq!(value["certified"]["provenance"]["kind"], "pinned");
        assert!(value["reason"].is_null());

        let value = report(mac(16));
        assert!(value["certified"].is_null());
        assert!(value["reason"]
            .as_str()
            .is_some_and(|r| r.contains("no model is certified")));
    }

    #[test]
    fn a_job_names_its_wire_value_and_each_router_task_maps_to_one() {
        let wires: Vec<&str> = Job::ALL.iter().map(|job| job.wire()).collect();
        assert_eq!(wires, ["chat", "coding", "tool_use", "review"]);
        for job in Job::ALL {
            assert_eq!(serde_json::to_value(job).unwrap(), job.wire());
        }
        assert_eq!(Job::for_task(RouterTask::General), Job::Chat);
        assert_eq!(Job::for_task(RouterTask::Research), Job::Chat);
        assert_eq!(Job::for_task(RouterTask::Code), Job::Coding);
    }

    #[test]
    fn only_the_keyword_chooses_a_catalog_entry() {
        assert_eq!(
            chosen(Some(" Certified "), || mac(128)).map(|entry| entry.repo),
            Some(CATALOG[0].repo)
        );
        assert!(chosen(Some("certified"), || mac(32)).is_none());
        assert!(chosen(Some(CATALOG[0].repo), || panic!("not read")).is_none());
        assert!(chosen(None, || panic!("not read")).is_none());
    }

    #[test]
    fn the_report_lists_every_tier_and_what_each_entry_meets() {
        let value = report(mac(128));
        assert_eq!(value["tiers"].as_array().map(Vec::len), Some(TIERS.len()));
        assert!(value["catalog"][0]["meets"].is_array());
    }

    #[test]
    fn gpu_memory_reads_the_largest_card_and_rounds_to_whole_gigabytes() {
        assert_eq!(parse_gpu_mib("24564\n8192\n"), Some(24564));
        assert_eq!(parse_gpu_mib("not a number"), None);
        assert_eq!(gb_of(24564 << 20), 24);
        assert_eq!(gb_of(137_438_953_472), 128);
    }
}
