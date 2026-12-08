use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

pub const STALL_WINDOW: u32 = 3;

pub const TOOL_FAILURE_LIMIT: u32 = 3;

pub const NO_PROGRESS_LIMIT: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cutoff {
    Failing(String),
    NoProgress(String),
}

fn no_progress_applies(tool: &str) -> bool {
    let bare = tool.rsplit('.').next().unwrap_or(tool);
    matches!(bare, "grep" | "search")
}

pub fn strip_arg_values(output: &str, args: &str) -> String {
    let mut stripped = output.to_string();
    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(args) {
        let mut values: Vec<&str> = map
            .values()
            .filter_map(Value::as_str)
            .filter(|value| !value.is_empty())
            .collect();
        values.sort_by_key(|value| std::cmp::Reverse(value.len()));
        for value in values {
            stripped = stripped.replace(value, "");
        }
    }
    normalized(&stripped)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopExit {
    Done,
    BudgetExhausted,
    Killed,
    ErrorGrind,
    Stalled { iterations: u32 },
    Blocked { needed: String },
    TimedOut,
    SpendExhausted { spent_micros: u64, cap_micros: u64 },
}

impl LoopExit {
    pub fn reason(&self) -> &'static str {
        match self {
            LoopExit::Done => "done",
            LoopExit::BudgetExhausted => "budget_exhausted",
            LoopExit::Killed => "killed",
            LoopExit::ErrorGrind => "error_grind",
            LoopExit::Stalled { .. } => "stalled",
            LoopExit::Blocked { .. } => "blocked",
            LoopExit::TimedOut => "timed_out",
            LoopExit::SpendExhausted { .. } => "spend_exhausted",
        }
    }

    pub fn is_success(&self) -> bool {
        matches!(self, LoopExit::Done)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IterationSignature(u64);

impl IterationSignature {
    pub fn of<'a>(
        assistant_text: &str,
        tool_calls: impl IntoIterator<Item = (&'a str, &'a str)>,
        outputs: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        let mut hasher = DefaultHasher::new();
        normalized(assistant_text).hash(&mut hasher);
        for (name, arguments) in tool_calls {
            name.hash(&mut hasher);
            normalized(arguments).hash(&mut hasher);
        }
        for output in outputs {
            normalized(output).hash(&mut hasher);
        }
        IterationSignature(hasher.finish())
    }
}

fn normalized(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Continue,
    Recover,
    Stop(LoopExit),
}

#[derive(Debug, Default)]
pub struct StallDetector {
    last: Option<IterationSignature>,
    repeats: u32,
    iterations: u32,
    recovery_used: bool,
}

impl StallDetector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, signature: IterationSignature) -> Verdict {
        self.iterations += 1;
        if self.last == Some(signature) {
            self.repeats += 1;
        } else {
            self.last = Some(signature);
            self.repeats = 0;
            self.recovery_used = false;
            return Verdict::Continue;
        }

        if self.repeats + 1 < STALL_WINDOW {
            return Verdict::Continue;
        }
        if self.recovery_used {
            Verdict::Stop(LoopExit::Stalled {
                iterations: self.iterations,
            })
        } else {
            self.recovery_used = true;
            Verdict::Recover
        }
    }

    pub fn iterations(&self) -> u32 {
        self.iterations
    }

    pub fn stuck_for(&self) -> u32 {
        if self.repeats == 0 {
            0
        } else {
            self.repeats + 1
        }
    }
}

pub fn recovery_prompt() -> &'static str {
    "The last few iterations produced the same result, so this approach is not \
     working. Do not repeat it. Either take a different approach, or state \
     plainly that the task is complete, or state what is blocking you and stop."
}

#[derive(Debug, Default)]
pub struct CircuitBreakers {
    failures: HashMap<String, (String, u32)>,
    stalls: HashMap<String, (String, u32)>,
    open: Vec<String>,
}

impl CircuitBreakers {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, tool: &str, error: Option<&str>) -> bool {
        let Some(error) = error else {
            self.failures.remove(tool);
            return false;
        };
        self.stalls.remove(tool);
        let normalized_error = normalized(error);
        let entry = self
            .failures
            .entry(tool.to_string())
            .or_insert_with(|| (normalized_error.clone(), 0));
        if entry.0 == normalized_error {
            entry.1 += 1;
        } else {
            *entry = (normalized_error, 1);
        }
        if entry.1 >= TOOL_FAILURE_LIMIT && !self.open.iter().any(|t| t == tool) {
            self.open.push(tool.to_string());
            return true;
        }
        false
    }

    pub fn record_no_progress(&mut self, tool: &str, args: &str, output: &str) -> bool {
        if !no_progress_applies(tool) {
            return false;
        }
        let key = strip_arg_values(output, args);
        let entry = self
            .stalls
            .entry(tool.to_string())
            .or_insert_with(|| (key.clone(), 0));
        if entry.0 == key {
            entry.1 += 1;
        } else {
            *entry = (key, 1);
        }
        if entry.1 >= NO_PROGRESS_LIMIT && !self.open.iter().any(|t| t == tool) {
            self.open.push(tool.to_string());
            return true;
        }
        false
    }

    pub fn is_open(&self, tool: &str) -> bool {
        self.open.iter().any(|t| t == tool)
    }

    pub fn tripped(&self) -> &[String] {
        &self.open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signature(text: &str) -> IterationSignature {
        IterationSignature::of(text, [], [])
    }

    #[test]
    fn a_loop_that_moves_is_never_stalled() {
        let mut detector = StallDetector::new();
        for i in 0..10 {
            assert_eq!(
                detector.record(signature(&format!("step {i}"))),
                Verdict::Continue
            );
        }
        assert_eq!(detector.stuck_for(), 0);
    }

    #[test]
    fn three_identical_iterations_earn_one_recovery_turn() {
        let mut detector = StallDetector::new();
        assert_eq!(detector.record(signature("same")), Verdict::Continue);
        assert_eq!(detector.record(signature("same")), Verdict::Continue);
        assert_eq!(detector.record(signature("same")), Verdict::Recover);
    }

    #[test]
    fn a_recovery_that_changes_nothing_stops_the_loop() {
        let mut detector = StallDetector::new();
        for _ in 0..3 {
            let _ = detector.record(signature("same"));
        }
        assert!(matches!(
            detector.record(signature("same")),
            Verdict::Stop(LoopExit::Stalled { .. })
        ));
    }

    #[test]
    fn a_recovery_that_works_re_arms_the_recovery() {
        let mut detector = StallDetector::new();
        for _ in 0..3 {
            let _ = detector.record(signature("same"));
        }
        assert_eq!(detector.record(signature("different")), Verdict::Continue);
        for _ in 0..2 {
            let _ = detector.record(signature("stuck again"));
        }
        assert_eq!(detector.record(signature("stuck again")), Verdict::Recover);
    }

    #[test]
    fn whitespace_reformatting_is_not_progress() {
        let mut detector = StallDetector::new();
        let _ = detector.record(signature("read the file"));
        let _ = detector.record(signature("read   the\nfile"));
        assert_eq!(
            detector.record(signature("read the  file")),
            Verdict::Recover
        );
    }

    #[test]
    fn identical_calls_with_different_output_are_progress() {
        let first = IterationSignature::of("", [("bash", "{\"cmd\":\"make\"}")], ["3 errors"]);
        let second = IterationSignature::of("", [("bash", "{\"cmd\":\"make\"}")], ["1 error"]);
        assert_ne!(first, second);
    }

    #[test]
    fn different_calls_with_identical_output_are_not() {
        let first = IterationSignature::of("", [("read", "{\"p\":\"a\"}")], [""]);
        let second = IterationSignature::of("", [("read", "{\"p\":\"b\"}")], [""]);
        assert_ne!(first, second);
        let repeat = IterationSignature::of("", [("read", "{\"p\":\"a\"}")], [""]);
        assert_eq!(first, repeat);
    }

    #[test]
    fn a_tool_failing_the_same_way_is_cut_off() {
        let mut breakers = CircuitBreakers::new();
        assert!(!breakers.record("bash", Some("permission denied")));
        assert!(!breakers.record("bash", Some("permission denied")));
        assert!(breakers.record("bash", Some("permission denied")));
        assert!(breakers.is_open("bash"));
        assert_eq!(breakers.tripped(), ["bash"]);
    }

    #[test]
    fn the_breaker_trips_once_not_on_every_later_call() {
        let mut breakers = CircuitBreakers::new();
        for _ in 0..3 {
            let _ = breakers.record("bash", Some("nope"));
        }
        assert!(!breakers.record("bash", Some("nope")));
    }

    #[test]
    fn a_success_clears_the_count() {
        let mut breakers = CircuitBreakers::new();
        let _ = breakers.record("bash", Some("nope"));
        let _ = breakers.record("bash", Some("nope"));
        let _ = breakers.record("bash", None);
        assert!(!breakers.record("bash", Some("nope")));
        assert!(!breakers.is_open("bash"));
    }

    #[test]
    fn a_different_failure_is_new_information() {
        let mut breakers = CircuitBreakers::new();
        let _ = breakers.record("bash", Some("no such file"));
        let _ = breakers.record("bash", Some("no such file"));
        assert!(!breakers.record("bash", Some("permission denied")));
        assert!(!breakers.is_open("bash"));
    }

    #[test]
    fn breakers_are_per_tool() {
        let mut breakers = CircuitBreakers::new();
        for _ in 0..3 {
            let _ = breakers.record("bash", Some("nope"));
        }
        assert!(breakers.is_open("bash"));
        assert!(!breakers.is_open("read"));
    }

    #[test]
    fn strip_arg_values_removes_the_echoed_query() {
        let a = strip_arg_values(
            "No matches for \"iPhone 15 Pro Max\".",
            r#"{"query":"iPhone 15 Pro Max"}"#,
        );
        let b = strip_arg_values(
            "No matches for \"iPhone Duo\".",
            r#"{"query":"iPhone Duo"}"#,
        );
        assert_eq!(a, b, "removing the query leaves the same no-match shape");
        assert!(a.contains("No matches for"), "{a}");
    }

    #[test]
    fn a_no_match_loop_with_reworded_queries_is_cut_off() {
        let mut breakers = CircuitBreakers::new();
        let queries = ["iPhone 15 Pro Max", "iPhone Duo RAM", "iPhone 15 Pro"];
        let mut tripped = false;
        for query in queries {
            let args = format!(r#"{{"query":"{query}"}}"#);
            let output = format!("No matches for {query:?}.");
            tripped = breakers.record_no_progress("grep", &args, &output);
        }
        assert!(
            tripped,
            "three no-match greps with only the query varying must cut the tool off"
        );
        assert!(breakers.is_open("grep"));
    }

    #[test]
    fn a_grep_that_keeps_finding_things_is_not_cut_off() {
        let mut breakers = CircuitBreakers::new();
        let hits = [
            ("fn", "src/a.rs:1: fn a"),
            ("struct", "src/b.rs:2: struct B"),
            ("impl", "src/c.rs:3: impl C"),
            ("mod", "src/d.rs:4: mod d"),
        ];
        for (query, hit) in hits {
            let args = format!(r#"{{"query":"{query}"}}"#);
            assert!(!breakers.record_no_progress("grep", &args, hit));
        }
        assert!(
            !breakers.is_open("grep"),
            "a grep whose result changes each time is making progress"
        );
    }

    #[test]
    fn a_grep_that_finds_something_re_arms_the_no_progress_run() {
        let mut breakers = CircuitBreakers::new();
        let _ = breakers.record_no_progress("grep", r#"{"query":"a"}"#, "No matches for \"a\".");
        let _ = breakers.record_no_progress("grep", r#"{"query":"b"}"#, "No matches for \"b\".");
        let _ = breakers.record_no_progress("grep", r#"{"query":"fn"}"#, "src/a.rs:1: fn main");
        let _ = breakers.record_no_progress("grep", r#"{"query":"c"}"#, "No matches for \"c\".");
        assert!(
            !breakers.record_no_progress("grep", r#"{"query":"d"}"#, "No matches for \"d\"."),
            "a real match resets the run, so two later no-matches are not yet a stall"
        );
        assert!(!breakers.is_open("grep"));
    }

    #[test]
    fn a_failure_resets_the_no_progress_run() {
        let mut breakers = CircuitBreakers::new();
        let _ = breakers.record_no_progress("grep", r#"{"query":"x"}"#, "No matches for \"x\".");
        let _ = breakers.record_no_progress("grep", r#"{"query":"y"}"#, "No matches for \"y\".");
        let _ = breakers.record("grep", Some("the workspace is unreadable"));
        let _ = breakers.record_no_progress("grep", r#"{"query":"z"}"#, "No matches for \"z\".");
        assert!(
            !breakers.record_no_progress("grep", r#"{"query":"w"}"#, "No matches for \"w\"."),
            "a failure in between resets the no-progress run"
        );
        assert!(!breakers.is_open("grep"));
    }

    #[test]
    fn a_mutation_or_shell_tool_with_a_constant_envelope_is_not_cut_off() {
        let mut breakers = CircuitBreakers::new();
        for path in ["src/a.rs", "src/b.rs", "src/c.rs", "src/d.rs"] {
            let args = format!(r#"{{"path":"{path}","content":"x"}}"#);
            let output = format!("Edited {path}.");
            assert!(!breakers.record_no_progress("edit_file", &args, &output));
        }
        assert!(
            !breakers.is_open("edit_file"),
            "editing different files is progress, not a stall"
        );

        for _ in 0..4 {
            assert!(!breakers.record_no_progress(
                "bash",
                r#"{"command":"mkdir x"}"#,
                "Exit code: 0\n(no output)"
            ));
        }
        assert!(
            !breakers.is_open("bash"),
            "a silent successful command is not a no-progress stall"
        );
    }

    #[test]
    fn a_connector_web_search_that_finds_nothing_is_cut_off() {
        let mut breakers = CircuitBreakers::new();
        let mut tripped = false;
        for query in ["iPhone Duo", "iPhone 15 RAM", "iPhone 15 Pro memory"] {
            let args = format!(r#"{{"query":"{query}"}}"#);
            let output = format!("No results for {query:?}.");
            tripped = breakers.record_no_progress("web_search.search", &args, &output);
        }
        assert!(
            tripped,
            "a connector search returning nothing repeatedly is a no-progress stall"
        );
        assert!(breakers.is_open("web_search.search"));
    }

    #[test]
    fn exit_reasons_are_stable_strings() {
        assert_eq!(LoopExit::Done.reason(), "done");
        assert_eq!(LoopExit::Stalled { iterations: 4 }.reason(), "stalled");
        assert_eq!(
            LoopExit::Blocked {
                needed: "bash".into()
            }
            .reason(),
            "blocked"
        );
        assert_eq!(LoopExit::TimedOut.reason(), "timed_out");
        assert!(LoopExit::Done.is_success());
        assert!(!LoopExit::Stalled { iterations: 4 }.is_success());
    }

    #[test]
    fn stuck_for_reports_the_run_not_the_pair_count() {
        let mut detector = StallDetector::new();
        let _ = detector.record(signature("a"));
        assert_eq!(detector.stuck_for(), 0);
        let _ = detector.record(signature("a"));
        assert_eq!(detector.stuck_for(), 2);
    }
}

#[cfg(test)]
mod stuck_session_shapes {
    use super::*;

    #[test]
    fn read_decide_read_again() {
        let mut detector = StallDetector::new();
        let mut verdicts = Vec::new();
        for _ in 0..4 {
            let signature = IterationSignature::of(
                "Let me look at the file again.",
                [("read", r#"{"path":"src/main.rs"}"#)],
                ["fn main() {}"],
            );
            verdicts.push(detector.record(signature));
        }
        assert_eq!(verdicts[0], Verdict::Continue);
        assert_eq!(verdicts[1], Verdict::Continue);
        assert_eq!(verdicts[2], Verdict::Recover);
        assert!(matches!(
            verdicts[3],
            Verdict::Stop(LoopExit::Stalled { .. })
        ));
    }

    #[test]
    fn a_build_failing_differently_each_time_is_progress() {
        let mut detector = StallDetector::new();
        for errors in ["5 errors", "3 errors", "1 error"] {
            let signature =
                IterationSignature::of("Fixing.", [("bash", r#"{"cmd":"make"}"#)], [errors]);
            assert_eq!(detector.record(signature), Verdict::Continue);
        }
    }

    #[test]
    fn an_alternating_loop_is_not_caught_by_consecutive_runs() {
        let mut detector = StallDetector::new();
        for i in 0..6 {
            let signature =
                IterationSignature::of(if i % 2 == 0 { "state a" } else { "state b" }, [], []);
            assert_eq!(detector.record(signature), Verdict::Continue);
        }
    }

    #[test]
    fn a_broken_tool_does_not_end_the_loop() {
        let mut breakers = CircuitBreakers::new();
        for _ in 0..3 {
            let _ = breakers.record("web_fetch", Some("error: connection refused"));
        }
        assert!(breakers.is_open("web_fetch"));
        assert!(!breakers.is_open("bash"));
        assert!(!breakers.is_open("read"));
    }
}

#[cfg(test)]
mod spend_exit_tests {
    use super::*;

    #[test]
    fn spend_has_its_own_reason_and_does_not_disturb_the_iteration_one() {
        let spend = LoopExit::SpendExhausted {
            spent_micros: 1_500_000,
            cap_micros: 1_000_000,
        };
        assert_eq!(spend.reason(), "spend_exhausted");
        assert_eq!(LoopExit::BudgetExhausted.reason(), "budget_exhausted");
        assert_ne!(spend.reason(), LoopExit::BudgetExhausted.reason());
    }

    #[test]
    fn a_loop_that_ran_out_of_money_did_not_succeed() {
        assert!(!LoopExit::SpendExhausted {
            spent_micros: 1,
            cap_micros: 0,
        }
        .is_success());
        assert!(LoopExit::Done.is_success());
    }

    #[test]
    fn the_exit_carries_what_was_spent_and_what_was_allowed() {
        let exit = LoopExit::SpendExhausted {
            spent_micros: 2_400_000,
            cap_micros: 2_000_000,
        };
        match exit {
            LoopExit::SpendExhausted {
                spent_micros,
                cap_micros,
            } => {
                assert_eq!(spent_micros, 2_400_000);
                assert_eq!(cap_micros, 2_000_000);
            }
            other => panic!("wrong variant: {other:?}"),
        }
    }
}
