use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::rules::RuleVerdict;

pub const DEFAULT_TIMEOUT_MS: u64 = 5_000;

pub const MAX_REASON_BYTES: usize = 500;

pub const MAX_TIMEOUT_MS: u64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookEvent {
    PreToolCall,
    PostToolCall,
}

impl HookEvent {
    pub fn wire(&self) -> &'static str {
        match self {
            HookEvent::PreToolCall => "pre_tool_call",
            HookEvent::PostToolCall => "post_tool_call",
        }
    }

    pub fn can_block(&self) -> bool {
        matches!(self, HookEvent::PreToolCall)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct HookSpec {
    pub id: String,
    pub event: HookEvent,
    #[serde(default = "star")]
    pub matcher: String,
    pub command: Vec<String>,
    #[serde(default = "default_timeout")]
    pub timeout_ms: u64,
}

fn star() -> String {
    "*".to_string()
}

fn default_timeout() -> u64 {
    DEFAULT_TIMEOUT_MS
}

impl HookSpec {
    pub fn timeout(&self) -> Duration {
        Duration::from_millis(self.timeout_ms.clamp(1, MAX_TIMEOUT_MS))
    }

    fn matches(&self, tool: &str) -> bool {
        match self.matcher.strip_suffix('*') {
            Some("") => true,
            Some(prefix) => tool.starts_with(prefix),
            None => self.matcher == tool,
        }
    }

    fn fault(&self) -> Option<String> {
        if self.id.trim().is_empty() {
            return Some("a hook has no id, so nothing could name it in a refusal".to_string());
        }
        let Some(program) = self.command.first() else {
            return Some(format!("hook {} has an empty command", self.id));
        };
        let Ok(meta) = std::fs::metadata(program) else {
            return Some(format!(
                "hook {}'s program {program} does not exist. \
                 Give the full path to the program, or remove the hook.",
                self.id
            ));
        };
        if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
            return Some(format!(
                "hook {}'s program {program} is not an executable file. \
                 Check the path, and that the program is executable.",
                self.id
            ));
        }
        None
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct HookSet {
    #[serde(default)]
    pub hooks: Vec<HookSpec>,
}

impl HookSet {
    pub fn from_json(raw: &str) -> Result<HookSet, serde_json::Error> {
        serde_json::from_str(raw)
    }

    pub fn from_env() -> Result<HookSet, String> {
        let Some(path) = std::env::var("WHELK_HOOKS_PATH")
            .ok()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
        else {
            return Ok(HookSet::default());
        };
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read WHELK_HOOKS_PATH {path}: {e}"))?;
        let set = HookSet::from_json(&raw).map_err(|e| format!("cannot parse {path}: {e}"))?;
        match set.faults().first() {
            Some(fault) => Err(format!("{path}: {fault}")),
            None => Ok(set),
        }
    }

    pub fn faults(&self) -> Vec<String> {
        let mut faults = Vec::new();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for hook in &self.hooks {
            if !seen.insert(hook.id.as_str()) {
                faults.push(format!(
                    "two hooks share the id {}, so a refusal could not say which one",
                    hook.id
                ));
            }
            if let Some(fault) = hook.fault() {
                faults.push(fault);
            }
        }
        faults
    }

    pub fn matching(&self, event: HookEvent, tool: &str) -> Vec<&HookSpec> {
        self.hooks
            .iter()
            .filter(|h| h.event == event)
            .filter(|h| h.matches(tool))
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.hooks.is_empty()
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct HookPayload<'a> {
    pub event: &'a str,
    pub session_id: &'a str,
    pub workspace: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arguments: Option<&'a Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookOutcome {
    pub exit_code: Option<i32>,
    pub stderr: String,
    pub timed_out: bool,
}

impl HookOutcome {
    pub fn verdict(&self, hook: &HookSpec) -> RuleVerdict {
        if !hook.event.can_block() {
            return RuleVerdict::Allow;
        }
        if self.timed_out {
            return RuleVerdict::Block {
                rule: hook.id.clone(),
                why: format!(
                    "The hook did not answer within {}ms, and a check that cannot answer \
                     does not allow. Raise its timeout_ms, or fix the hook.",
                    hook.timeout().as_millis()
                ),
            };
        }
        match self.exit_code {
            Some(0) => RuleVerdict::Allow,
            Some(2) => RuleVerdict::Block {
                rule: hook.id.clone(),
                why: self.reason("The hook refused this call."),
            },
            other => RuleVerdict::Block {
                rule: hook.id.clone(),
                why: format!(
                    "The hook failed with {}, and a check that cannot answer does not allow. {}",
                    match other {
                        Some(code) => format!("exit code {code}"),
                        None => "no exit code".to_string(),
                    },
                    self.reason("Fix the hook, or remove it.")
                ),
            },
        }
    }

    fn reason(&self, fallback: &str) -> String {
        let said = self.stderr.trim();
        if said.is_empty() {
            return fallback.to_string();
        }
        let joined = said.lines().take(4).collect::<Vec<_>>().join(" ");
        if joined.len() <= MAX_REASON_BYTES {
            return joined;
        }
        let mut end = MAX_REASON_BYTES;
        while end > 0 && !joined.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}...", &joined[..end])
    }
}

pub async fn run(hook: &HookSpec, payload: &HookPayload<'_>) -> HookOutcome {
    use tokio::io::AsyncWriteExt;

    let body = match serde_json::to_string(payload) {
        Ok(body) => body,
        Err(e) => {
            return HookOutcome {
                exit_code: None,
                stderr: format!("the server could not describe this call: {e}"),
                timed_out: false,
            }
        }
    };

    let mut command =
        tokio::process::Command::from(whelk_connectors::child_env::command(&hook.command[0]));
    command
        .args(&hook.command[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            return HookOutcome {
                exit_code: None,
                stderr: format!("could not run {}: {e}", hook.command[0]),
                timed_out: false,
            }
        }
    };

    let stdin = child.stdin.take();
    let feed = async move {
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(body.as_bytes()).await;
            let _ = stdin.write_all(b"\n").await;
            let _ = stdin.shutdown().await;
        }
    };

    let both = async {
        let (_, out) = tokio::join!(feed, child.wait_with_output());
        out
    };

    match tokio::time::timeout(hook.timeout(), both).await {
        Ok(Ok(out)) => HookOutcome {
            exit_code: out.status.code(),
            stderr: String::from_utf8_lossy(&out.stderr).to_string(),
            timed_out: false,
        },
        Ok(Err(e)) => HookOutcome {
            exit_code: None,
            stderr: format!("could not wait for {}: {e}", hook.id),
            timed_out: false,
        },
        Err(_) => HookOutcome {
            exit_code: None,
            stderr: String::new(),
            timed_out: true,
        },
    }
}

pub async fn judge(
    set: &HookSet,
    event: HookEvent,
    tool: &str,
    payload: &HookPayload<'_>,
) -> (RuleVerdict, Vec<String>) {
    let mut verdict = RuleVerdict::Allow;
    let mut ran = Vec::new();
    for hook in set.matching(event, tool) {
        let outcome = run(hook, payload).await;
        ran.push(hook.id.clone());
        let this = outcome.verdict(hook);
        if let RuleVerdict::Block { .. } = this {
            return (this, ran);
        }
        if matches!(verdict, RuleVerdict::Allow) {
            verdict = this;
        }
    }
    (verdict, ran)
}

#[cfg(test)]
mod matcher_tests {
    use super::*;

    fn hook(matcher: &str) -> HookSpec {
        HookSpec {
            id: "H".to_string(),
            event: HookEvent::PreToolCall,
            matcher: matcher.to_string(),
            command: vec!["/bin/true".to_string()],
            timeout_ms: DEFAULT_TIMEOUT_MS,
        }
    }

    #[test]
    fn a_star_matches_every_tool() {
        assert!(hook("*").matches("bash"));
        assert!(hook("*").matches("github.create_issue"));
    }

    #[test]
    fn a_bare_name_matches_only_itself() {
        assert!(hook("bash").matches("bash"));
        assert!(!hook("bash").matches("bash_history"));
        assert!(!hook("bash").matches("github.bash"));
    }

    #[test]
    fn a_trailing_star_matches_a_connectors_tools() {
        assert!(hook("github.*").matches("github.create_issue"));
        assert!(!hook("github.*").matches("gitlab.create_issue"));
    }

    #[test]
    fn a_declared_timeout_is_capped() {
        let mut spec = hook("*");
        spec.timeout_ms = 60 * 60 * 1000;
        assert_eq!(spec.timeout(), Duration::from_millis(MAX_TIMEOUT_MS));
        spec.timeout_ms = 250;
        assert_eq!(spec.timeout(), Duration::from_millis(250));
        spec.timeout_ms = 0;
        assert_eq!(spec.timeout(), Duration::from_millis(1));
    }

    #[test]
    fn only_a_pre_action_hook_can_block() {
        assert!(HookEvent::PreToolCall.can_block());
        assert!(!HookEvent::PostToolCall.can_block());
    }

    #[test]
    fn an_event_nothing_runs_is_not_accepted() {
        for unwired in ["session_start", "session_end", "before_everything"] {
            assert!(
                HookSet::from_json(&format!(
                    r#"{{"hooks":[{{"id":"a","event":"{unwired}","command":["/bin/true"]}}]}}"#
                ))
                .is_err(),
                "{unwired} parses, so an operator can configure a hook that never runs"
            );
        }
    }
}

#[cfg(test)]
mod outcome_tests {
    use super::*;

    fn hook(event: HookEvent) -> HookSpec {
        HookSpec {
            id: "scan".to_string(),
            event,
            matcher: "*".to_string(),
            command: vec!["/bin/true".to_string()],
            timeout_ms: 500,
        }
    }

    fn outcome(code: Option<i32>, stderr: &str, timed_out: bool) -> HookOutcome {
        HookOutcome {
            exit_code: code,
            stderr: stderr.to_string(),
            timed_out,
        }
    }

    #[test]
    fn zero_allows() {
        let verdict = outcome(Some(0), "", false).verdict(&hook(HookEvent::PreToolCall));
        assert_eq!(verdict, RuleVerdict::Allow);
    }

    #[test]
    fn two_blocks_and_the_hook_supplies_the_sentence() {
        let verdict = outcome(Some(2), "secret in the payload\n", false)
            .verdict(&hook(HookEvent::PreToolCall));
        assert!(!verdict.permits_dispatch());
        assert_eq!(verdict.rule(), Some("scan"));
        assert_eq!(verdict.why(), "secret in the payload");
    }

    #[test]
    fn a_broken_hook_blocks_rather_than_allowing() {
        for (code, note) in [
            (Some(1), "a plain failure"),
            (Some(127), "not found"),
            (None, "signalled"),
        ] {
            let verdict = outcome(code, "", false).verdict(&hook(HookEvent::PreToolCall));
            assert!(!verdict.permits_dispatch(), "{note}");
            assert!(
                verdict.why().contains("failed"),
                "{note}: {}",
                verdict.why()
            );
        }
    }

    #[test]
    fn a_timeout_blocks_and_names_the_budget() {
        let verdict = outcome(None, "", true).verdict(&hook(HookEvent::PreToolCall));
        assert!(!verdict.permits_dispatch());
        assert!(verdict.why().contains("500ms"), "{}", verdict.why());
    }

    #[test]
    fn a_silent_refusal_still_says_something() {
        let verdict = outcome(Some(2), "   \n ", false).verdict(&hook(HookEvent::PreToolCall));
        assert_eq!(verdict.why(), "The hook refused this call.");
    }

    #[test]
    fn a_hook_that_says_too_much_is_cut() {
        let noisy = outcome(Some(2), &"x".repeat(50_000), false);
        let why = noisy
            .verdict(&hook(HookEvent::PreToolCall))
            .why()
            .to_string();
        assert!(why.len() <= MAX_REASON_BYTES + 3, "{} bytes", why.len());
        assert!(why.ends_with("..."), "the cut is not visible to a reader");
    }

    #[test]
    fn the_cut_lands_on_a_character_boundary() {
        let noisy = outcome(Some(2), &"é".repeat(50_000), false);
        let why = noisy
            .verdict(&hook(HookEvent::PreToolCall))
            .why()
            .to_string();
        assert!(why.len() <= MAX_REASON_BYTES + 3);
    }

    #[test]
    fn a_post_action_hook_never_blocks() {
        for code in [Some(0), Some(1), Some(2), None] {
            let verdict = outcome(code, "no", false).verdict(&hook(HookEvent::PostToolCall));
            assert_eq!(verdict, RuleVerdict::Allow, "{code:?}");
        }
        assert_eq!(
            outcome(None, "", true).verdict(&hook(HookEvent::PostToolCall)),
            RuleVerdict::Allow
        );
    }
}

#[cfg(test)]
mod hook_set_tests {
    use super::*;

    #[test]
    fn a_set_reads_its_defaults() {
        let set = HookSet::from_json(
            r#"{"hooks":[{"id":"a","event":"pre_tool_call","command":["/bin/true"]}]}"#,
        )
        .expect("valid");
        assert_eq!(set.hooks[0].matcher, "*");
        assert_eq!(set.hooks[0].timeout_ms, DEFAULT_TIMEOUT_MS);
    }

    #[test]
    fn an_unknown_event_is_an_error_rather_than_a_hook_that_never_runs() {
        assert!(HookSet::from_json(
            r#"{"hooks":[{"id":"a","event":"before_everything","command":["/bin/true"]}]}"#
        )
        .is_err());
    }

    #[test]
    fn a_program_that_does_not_exist_is_a_fault() {
        let set = HookSet::from_json(
            r#"{"hooks":[{"id":"a","event":"pre_tool_call","command":["/nope/scan"]}]}"#,
        )
        .expect("valid json");
        let faults = set.faults();
        assert_eq!(faults.len(), 1);
        assert!(faults[0].contains("/nope/scan"), "{}", faults[0]);
        assert!(faults[0].contains("full path"), "{}", faults[0]);
    }

    #[test]
    fn a_program_that_is_not_executable_is_a_fault() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join("whelk-hook-not-executable.sh");
        std::fs::write(&path, "#!/bin/sh\nexit 0\n").expect("write");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");

        let set = HookSet::from_json(&format!(
            r#"{{"hooks":[{{"id":"a","event":"pre_tool_call","command":["{}"]}}]}}"#,
            path.display()
        ))
        .expect("valid json");
        let faults = set.faults();
        assert_eq!(faults.len(), 1, "a 0644 program passed startup");
        assert!(
            faults[0].contains("not an executable file"),
            "{}",
            faults[0]
        );

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        assert!(set.faults().is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_directory_is_not_a_program() {
        let set = HookSet::from_json(
            r#"{"hooks":[{"id":"a","event":"pre_tool_call","command":["/tmp"]}]}"#,
        )
        .expect("valid json");
        assert!(set.faults()[0].contains("not an executable file"));
    }

    #[test]
    fn an_empty_command_is_a_fault_rather_than_a_panic() {
        let set =
            HookSet::from_json(r#"{"hooks":[{"id":"a","event":"post_tool_call","command":[]}]}"#)
                .expect("valid json");
        assert_eq!(set.faults().len(), 1);
    }

    #[test]
    fn a_duplicate_id_is_a_fault() {
        let set = HookSet::from_json(
            r#"{"hooks":[
                {"id":"a","event":"pre_tool_call","command":["/bin/true"]},
                {"id":"a","event":"post_tool_call","command":["/bin/true"]}
            ]}"#,
        )
        .expect("valid json");
        assert!(set.faults().iter().any(|f| f.contains("share the id")));
    }

    #[test]
    fn matching_picks_the_event_and_the_tool() {
        let set = HookSet::from_json(
            r#"{"hooks":[
                {"id":"pre-all","event":"pre_tool_call","matcher":"*","command":["/bin/true"]},
                {"id":"pre-bash","event":"pre_tool_call","matcher":"bash","command":["/bin/true"]},
                {"id":"post","event":"post_tool_call","matcher":"*","command":["/bin/true"]}
            ]}"#,
        )
        .expect("valid");
        let ids: Vec<_> = set
            .matching(HookEvent::PreToolCall, "bash")
            .iter()
            .map(|h| h.id.as_str())
            .collect();
        assert_eq!(ids, vec!["pre-all", "pre-bash"]);

        let ids: Vec<_> = set
            .matching(HookEvent::PreToolCall, "read_file")
            .iter()
            .map(|h| h.id.as_str())
            .collect();
        assert_eq!(ids, vec!["pre-all"]);
    }
}

#[cfg(test)]
mod running_tests {
    use super::*;

    fn payload() -> HookPayload<'static> {
        HookPayload {
            event: "pre_tool_call",
            session_id: "ses_1",
            workspace: "/tmp/w",
            tool: Some("bash"),
            arguments: None,
            result: None,
        }
    }

    fn shell_hook(id: &str, script: &str, timeout_ms: u64) -> HookSpec {
        HookSpec {
            id: id.to_string(),
            event: HookEvent::PreToolCall,
            matcher: "*".to_string(),
            command: vec!["/bin/sh".to_string(), "-c".to_string(), script.to_string()],
            timeout_ms,
        }
    }

    #[tokio::test]
    async fn a_hook_that_exits_zero_allows() {
        let outcome = run(&shell_hook("ok", "exit 0", 2_000), &payload()).await;
        assert_eq!(outcome.exit_code, Some(0));
        assert!(!outcome.timed_out);
    }

    #[tokio::test]
    async fn a_hook_reads_the_payload_on_stdin() {
        let hook = shell_hook(
            "read",
            "grep -q '\"tool\":\"bash\"' && exit 2 || exit 0",
            2_000,
        );
        let outcome = run(&hook, &payload()).await;
        assert_eq!(
            outcome.exit_code,
            Some(2),
            "the hook did not see the tool name in its payload"
        );
    }

    #[tokio::test]
    async fn a_hung_hook_is_killed_at_its_budget() {
        let started = std::time::Instant::now();
        let outcome = run(&shell_hook("slow", "exec sleep 30", 200), &payload()).await;
        assert!(
            outcome.timed_out,
            "the hook was waited on rather than killed"
        );
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "took {:?}, so the budget did not bound it",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn a_hook_that_never_reads_stdin_still_allows() {
        let outcome = run(&shell_hook("deaf", "exit 0", 2_000), &payload()).await;
        assert_eq!(
            outcome.verdict(&shell_hook("deaf", "", 2_000)),
            RuleVerdict::Allow
        );
        assert!(!outcome.timed_out);
    }

    #[tokio::test]
    async fn a_payload_cannot_reach_a_shell() {
        let marker = std::env::temp_dir().join("whelk-hook-injection-probe");
        let _ = std::fs::remove_file(&marker);
        let args = serde_json::json!({
            "command": format!("x\"; touch {} ; echo \"", marker.display())
        });
        let hook = shell_hook("echo", "cat > /dev/null; exit 0", 2_000);
        let payload = HookPayload {
            event: "pre_tool_call",
            session_id: "ses_1",
            workspace: "/tmp/w",
            tool: Some("bash"),
            arguments: Some(&args),
            result: None,
        };
        let outcome = run(&hook, &payload).await;
        assert_eq!(outcome.exit_code, Some(0));
        assert!(
            !marker.exists(),
            "an argument in the payload ran as a command"
        );
    }

    #[tokio::test]
    async fn a_payload_larger_than_a_pipe_buffer_is_not_a_deadlock() {
        let big = "x".repeat(256 * 1024);
        let args = serde_json::json!({ "content": big });
        let payload = HookPayload {
            event: "pre_tool_call",
            session_id: "ses_1",
            workspace: "/tmp/w",
            tool: Some("write_file"),
            arguments: Some(&args),
            result: None,
        };
        let hook = shell_hook("echo", "cat", 4_000);
        let outcome = run(&hook, &payload).await;
        assert!(
            !outcome.timed_out,
            "the hook was killed for being fed more than a pipe buffer"
        );
        assert_eq!(outcome.exit_code, Some(0));
    }

    #[tokio::test]
    async fn a_pass_stops_at_the_first_refusal() {
        let set = HookSet {
            hooks: vec![
                shell_hook("first", "exit 2", 2_000),
                shell_hook("second", "exit 0", 2_000),
            ],
        };
        let (verdict, ran) = judge(&set, HookEvent::PreToolCall, "bash", &payload()).await;
        assert!(!verdict.permits_dispatch());
        assert_eq!(verdict.rule(), Some("first"));
        assert_eq!(ran, vec!["first"], "the second hook ran anyway");
    }

    #[tokio::test]
    async fn a_pass_with_nothing_to_run_allows_and_says_so() {
        let set = HookSet::default();
        let (verdict, ran) = judge(&set, HookEvent::PreToolCall, "bash", &payload()).await;
        assert_eq!(verdict, RuleVerdict::Allow);
        assert!(ran.is_empty());
    }
}
