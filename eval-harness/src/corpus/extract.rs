use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use crate::corpus::claude_ai::{parse_conversations, read_export};
use crate::corpus::claude_code::parse_session;
use crate::corpus::store::{
    corpus_root_default, dirs, excluded_by, ids_in, load_exclusions, write_json,
};
use crate::corpus::types::{Candidate, Exclusions};

#[derive(Clone, Debug, Default)]
pub struct SourceCounts {
    pub read: usize,
    pub candidates: usize,
    pub by_kind: BTreeMap<String, usize>,
    pub excluded: usize,
    pub already_reviewed: usize,
    pub skipped: BTreeMap<String, usize>,
}

#[derive(Default)]
pub struct ExtractReport {
    pub claude_code: Option<SourceCounts>,
    pub claude_ai: Option<SourceCounts>,
}

fn bump(record: &mut BTreeMap<String, usize>, key: &str, by: usize) {
    if by != 0 {
        *record.entry(key.to_string()).or_insert(0) += by;
    }
}

pub fn session_files(dir: &str) -> Vec<String> {
    let path = Path::new(dir);
    if path.is_file() {
        return vec![dir.to_string()];
    }
    let mut names: Vec<String> = match std::fs::read_dir(path) {
        Ok(entries) => entries
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".jsonl"))
            .collect(),
        Err(_) => Vec::new(),
    };
    names.sort();
    names
        .iter()
        .map(|n| path.join(n).to_string_lossy().to_string())
        .collect()
}

pub struct ExtractOptions {
    pub root: std::path::PathBuf,
    pub claude_code: Option<String>,
    pub claude_ai: Option<String>,
    pub exclusions: Option<Exclusions>,
}

fn keep(
    candidates: Vec<Candidate>,
    counts: &mut SourceCounts,
    exclusions: &Exclusions,
    reviewed: &HashSet<String>,
    out: &Path,
) {
    for candidate in candidates {
        if excluded_by(&candidate, exclusions).is_some() {
            counts.excluded += 1;
            continue;
        }
        if reviewed.contains(candidate.id()) {
            counts.already_reviewed += 1;
            continue;
        }
        if let Ok(value) = serde_json::to_value(&candidate) {
            let _ = write_json(out, candidate.id(), &value);
        }
        counts.candidates += 1;
        bump(&mut counts.by_kind, candidate.kind(), 1);
    }
}

pub fn extract(opts: &ExtractOptions) -> Result<ExtractReport, String> {
    let where_ = dirs(&opts.root);
    let exclusions = opts
        .exclusions
        .clone()
        .unwrap_or_else(|| load_exclusions(&where_.exclude));
    let mut reviewed: HashSet<String> = ids_in(&where_.approved);
    reviewed.extend(ids_in(&where_.rejected));
    let mut report = ExtractReport::default();

    if let Some(dir) = &opts.claude_code {
        let mut counts = SourceCounts::default();
        for file in session_files(dir) {
            counts.read += 1;
            let fallback = Path::new(&file)
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            let (candidates, parsed) = parse_session(&text, &fallback);
            bump(
                &mut counts.skipped,
                "unreadable lines",
                parsed.skipped_lines,
            );
            for (ty, n) in &parsed.other_types {
                bump(&mut counts.skipped, &format!("lines of type {ty}"), *n);
            }
            bump(
                &mut counts.skipped,
                "units with no edit or board call",
                parsed.skipped_units,
            );
            let candidates = candidates.into_iter().map(Candidate::ClaudeCode).collect();
            keep(
                candidates,
                &mut counts,
                &exclusions,
                &reviewed,
                &where_.candidates,
            );
        }
        report.claude_code = Some(counts);
    }

    if let Some(path) = &opts.claude_ai {
        let mut counts = SourceCounts::default();
        let json = read_export(path)?;
        let (candidates, parsed) = parse_conversations(&json);
        counts.read = parsed.conversations;
        bump(
            &mut counts.skipped,
            "unreadable conversations",
            parsed.skipped_conversations,
        );
        bump(
            &mut counts.skipped,
            "unreadable messages",
            parsed.skipped_messages,
        );
        let candidates = candidates.into_iter().map(Candidate::ClaudeAi).collect();
        keep(
            candidates,
            &mut counts,
            &exclusions,
            &reviewed,
            &where_.candidates,
        );
        report.claude_ai = Some(counts);
    }
    Ok(report)
}

pub fn format_report(report: &ExtractReport) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut section = |name: &str, unit: &str, counts: &Option<SourceCounts>| {
        let Some(c) = counts else { return };
        lines.push(format!(
            "{name}: {} {unit} read, {} candidate(s)",
            c.read, c.candidates
        ));
        for (kind, n) in &c.by_kind {
            lines.push(format!("  kind {kind}: {n}"));
        }
        lines.push(format!("  excluded: {}", c.excluded));
        lines.push(format!("  already reviewed: {}", c.already_reviewed));
        for (why, n) in &c.skipped {
            lines.push(format!("  skipped, {why}: {n}"));
        }
    };
    section("Claude Code", "session file(s)", &report.claude_code);
    section("claude.ai", "conversation(s)", &report.claude_ai);
    lines.join("\n")
}

fn parse_extract_args(argv: &[String]) -> Option<(Option<String>, Option<String>)> {
    let get = |flag: &str| {
        argv.iter()
            .position(|a| a == flag)
            .and_then(|i| argv.get(i + 1))
            .cloned()
    };
    let claude_code = get("--claude-code");
    let claude_ai = get("--claude-ai");
    if claude_code.is_none() && claude_ai.is_none() {
        return None;
    }
    Some((claude_code, claude_ai))
}

pub fn cli() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some((claude_code, claude_ai)) = parse_extract_args(&argv) else {
        eprintln!(
            "usage: corpus-extract [--claude-code <dir of .jsonl>] [--claude-ai <export.zip|conversations.json>]"
        );
        return 2;
    };
    for path in [&claude_code, &claude_ai].into_iter().flatten() {
        if !Path::new(path).exists() {
            eprintln!("{path} does not exist. Check the path, then run again.");
            return 2;
        }
    }
    let root = match corpus_root_default() {
        Ok(root) => root,
        Err(message) => {
            eprintln!("{message}");
            return 78;
        }
    };
    let report = match extract(&ExtractOptions {
        root: root.clone(),
        claude_code,
        claude_ai,
        exclusions: None,
    }) {
        Ok(report) => report,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    println!("{}", format_report(&report));
    println!(
        "\nCandidates are in {}. Review them: eval-corpus-review",
        dirs(&root).candidates.display()
    );
    0
}
