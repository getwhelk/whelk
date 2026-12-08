use crate::session::TranscriptMsg;

pub const UNKNOWN_WINDOW: usize = 32_768;
const BYTES_PER_TOKEN: usize = 3;
const MESSAGE_OVERHEAD: usize = 8;
const KEEP_RECENT_RESULTS: usize = 4;
const CUT_RESULT_ABOVE: usize = 400;
const RENDERED_MESSAGE_BYTES: usize = 1_500;
pub const CONVENTIONS_CAP_BYTES: usize = 16 * 1024;
const SUMMARY_HEADING: &str =
    "Summary of earlier work in this session, written to fit the model's context window:";

pub fn estimate_tokens(text: &str) -> usize {
    text.len().div_ceil(BYTES_PER_TOKEN)
}

pub fn answer_reserve(window: usize) -> usize {
    (window / 8).clamp(1_024, 16_384)
}

pub fn conventions_share_bytes(window: usize) -> usize {
    (window / 8 * BYTES_PER_TOKEN).min(CONVENTIONS_CAP_BYTES)
}

pub fn message_tokens(message: &TranscriptMsg) -> usize {
    MESSAGE_OVERHEAD
        + estimate_tokens(&message.content)
        + message
            .tool_calls
            .iter()
            .map(|call| {
                MESSAGE_OVERHEAD + estimate_tokens(&call.name) + estimate_tokens(&call.arguments)
            })
            .sum::<usize>()
}

pub fn transcript_tokens(transcript: &[TranscriptMsg]) -> usize {
    transcript.iter().map(message_tokens).sum()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub window: usize,
    pub reserve: usize,
    pub fixed: usize,
}

impl Budget {
    pub fn new(window: usize, system: &str, tools: &serde_json::Value) -> Self {
        Budget {
            window,
            reserve: answer_reserve(window),
            fixed: estimate_tokens(system) + estimate_tokens(&tools.to_string()),
        }
    }

    pub fn transcript_limit(&self) -> usize {
        self.window.saturating_sub(self.reserve + self.fixed)
    }

    pub fn fits(&self, transcript: &[TranscriptMsg]) -> bool {
        transcript_tokens(transcript) <= self.transcript_limit()
    }

    pub fn target(self) -> Self {
        Budget {
            fixed: self.fixed + self.transcript_limit() / 2,
            ..self
        }
    }

    pub fn tightened(self, transcript: &[TranscriptMsg]) -> Self {
        let limit = self.transcript_limit().min(transcript_tokens(transcript)) * 3 / 5;
        Budget {
            fixed: self.window.saturating_sub(self.reserve + limit),
            ..self
        }
    }
}

pub fn fit_conventions(name: &str, content: &str, max_bytes: usize) -> String {
    let content = content.trim_end();
    if content.len() <= max_bytes {
        return format!("<file name=\"{name}\">\n{content}\n</file>");
    }
    let contents = table_of_contents(content, max_bytes / 3);
    let head = head_of(content, max_bytes.saturating_sub(contents.len()));
    format!(
        "<file name=\"{name}\" part=\"head\">\n{head}\n</file>\n\n\
         {name} is {} bytes. Each request carries only its start, above. Its headings and \
         their line numbers are below. When the task needs a section, read it with read_file \
         on the path {name}, with the line number as the offset.\n\n{contents}",
        content.len()
    )
}

fn head_of(content: &str, max_bytes: usize) -> &str {
    let mut end = 0;
    for line in content.split_inclusive('\n') {
        if end + line.len() > max_bytes {
            break;
        }
        end += line.len();
    }
    content[..end].trim_end()
}

fn table_of_contents(content: &str, max_bytes: usize) -> String {
    let mut contents = String::new();
    for (number, line) in content.lines().enumerate() {
        if !line.starts_with('#') {
            continue;
        }
        let entry = format!("{}: {line}\n", number + 1);
        if contents.len() + entry.len() > max_bytes {
            break;
        }
        contents.push_str(&entry);
    }
    contents.trim_end().to_string()
}

pub fn kept_head(transcript: &[TranscriptMsg], budget: &Budget) -> usize {
    if let Some(summary) = transcript.iter().position(is_summary) {
        return summary;
    }
    let mut used = 0;
    let mut head = 0;
    for (index, message) in transcript.iter().enumerate() {
        used += message_tokens(message);
        if used > budget.transcript_limit() / 4 {
            break;
        }
        let ends_a_round = matches!(message.role.as_str(), "tool" | "assistant")
            && transcript
                .get(index + 1)
                .is_some_and(|next| next.role != "tool");
        if ends_a_round {
            head = index + 1;
        }
    }
    head
}

pub fn prepare(
    transcript: &mut [TranscriptMsg],
    target: &Budget,
    head: usize,
) -> Option<Compaction> {
    cut_old_tool_results(transcript, target, head);
    if target.fits(transcript) {
        return None;
    }
    plan_compaction(transcript, target, head)
}

pub fn finish(transcript: &mut [TranscriptMsg], budget: &Budget, head: usize) {
    let target = budget.target();
    cut_every_tool_result(transcript, &target, head);
    if !budget.fits(transcript) {
        cut_every_tool_result(transcript, &target, 0);
    }
}

pub fn cut_old_tool_results(
    transcript: &mut [TranscriptMsg],
    budget: &Budget,
    from: usize,
) -> bool {
    let results: Vec<usize> = transcript
        .iter()
        .enumerate()
        .skip(from)
        .filter(|(_, message)| message.role == "tool")
        .map(|(index, _)| index)
        .collect();
    let older = results.len().saturating_sub(KEEP_RECENT_RESULTS);
    let mut changed = false;
    for &index in &results[..older] {
        if budget.fits(transcript) {
            break;
        }
        changed |= cut_result(&mut transcript[index]);
    }
    changed
}

pub fn cut_every_tool_result(
    transcript: &mut [TranscriptMsg],
    budget: &Budget,
    from: usize,
) -> bool {
    let mut changed = false;
    for index in from..transcript.len() {
        if budget.fits(transcript) {
            break;
        }
        if transcript[index].role == "tool" {
            changed |= cut_result(&mut transcript[index]);
        }
    }
    changed
}

fn cut_result(message: &mut TranscriptMsg) -> bool {
    if message.content.len() <= CUT_RESULT_ABOVE || message.content.contains("[cut to fit") {
        return false;
    }
    let first = message.content.lines().next().unwrap_or_default();
    let first = &first[..floor_char_boundary(first, 200)];
    message.content = format!(
        "{first}\n[cut to fit the context window: this result was {} bytes. Run the tool again to see it.]",
        message.content.len()
    );
    true
}

fn floor_char_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compaction {
    pub head: usize,
    pub anchor: Option<usize>,
    pub keep_from: usize,
}

impl Compaction {
    pub fn summarized(&self, transcript: &[TranscriptMsg]) -> Vec<TranscriptMsg> {
        (self.head..self.keep_from)
            .filter(|index| Some(*index) != self.anchor)
            .map(|index| transcript[index].clone())
            .collect()
    }
}

pub fn plan_compaction(
    transcript: &[TranscriptMsg],
    budget: &Budget,
    head: usize,
) -> Option<Compaction> {
    let newest_ask = transcript
        .iter()
        .rposition(|message| message.role == "user")?;
    let anchor = (newest_ask >= head).then_some(newest_ask);
    let floor = anchor.map_or(head, |anchor| anchor + 1);
    let room = budget
        .transcript_limit()
        .saturating_sub(transcript_tokens(&transcript[..head]))
        / 2;
    let mut kept = 0;
    let mut keep_from = transcript.len();
    while keep_from > floor {
        let next = message_tokens(&transcript[keep_from - 1]);
        if kept + next > room {
            break;
        }
        kept += next;
        keep_from -= 1;
    }
    while keep_from < transcript.len() && transcript[keep_from].role != "assistant" {
        keep_from += 1;
    }
    let plan = Compaction {
        head,
        anchor,
        keep_from,
    };
    let summarized = plan.summarized(transcript);
    let only_a_summary = summarized.iter().all(is_summary);
    (!only_a_summary).then_some(plan)
}

pub fn is_summary(message: &TranscriptMsg) -> bool {
    message.role == "system" && message.content.starts_with(SUMMARY_HEADING)
}

pub fn apply_compaction(
    transcript: &[TranscriptMsg],
    plan: &Compaction,
    summary: &str,
) -> Vec<TranscriptMsg> {
    let mut compacted = transcript[..plan.head].to_vec();
    compacted.push(TranscriptMsg {
        role: "system".to_string(),
        content: format!("{SUMMARY_HEADING}\n{}", summary.trim()),
        tool_calls: Vec::new(),
        tool_call_id: None,
        images: Vec::new(),
    });
    compacted.extend(plan.anchor.map(|anchor| transcript[anchor].clone()));
    compacted.extend(transcript[plan.keep_from..].iter().cloned());
    compacted
}

pub fn render_for_summary(messages: &[TranscriptMsg], max_bytes: usize) -> String {
    let mut lines: Vec<String> = messages.iter().map(render_message).collect();
    while lines.len() > 1 && lines.iter().map(String::len).sum::<usize>() > max_bytes {
        lines.remove(1);
    }
    lines.join("\n\n")
}

fn render_message(message: &TranscriptMsg) -> String {
    let content = &message.content[..floor_char_boundary(&message.content, RENDERED_MESSAGE_BYTES)];
    let calls: Vec<String> = message
        .tool_calls
        .iter()
        .map(|call| {
            let arguments =
                &call.arguments[..floor_char_boundary(&call.arguments, RENDERED_MESSAGE_BYTES / 3)];
            format!("[called {} {arguments}]", call.name)
        })
        .collect();
    format!("{}: {content} {}", message.role, calls.join(" "))
        .trim_end()
        .to_string()
}

pub fn mechanical_summary(messages: &[TranscriptMsg]) -> String {
    let mut tools: Vec<String> = Vec::new();
    let mut paths: Vec<String> = Vec::new();
    for call in messages.iter().flat_map(|message| &message.tool_calls) {
        if !tools.contains(&call.name) {
            tools.push(call.name.clone());
        }
        let arguments: serde_json::Value =
            serde_json::from_str(&call.arguments).unwrap_or_default();
        if let Some(path) = arguments["path"].as_str() {
            if !paths.iter().any(|seen| seen == path) {
                paths.push(path.to_string());
            }
        }
    }
    format!(
        "{} earlier messages were removed. The tools used were: {}. The files named were: {}.",
        messages.len(),
        if tools.is_empty() {
            "none".to_string()
        } else {
            tools.join(", ")
        },
        if paths.is_empty() {
            "none".to_string()
        } else {
            paths.join(", ")
        },
    )
}

pub const SUMMARY_INSTRUCTIONS: &str = "Summarize the work below for the agent that continues it. \
Keep the task, each decision and its reason, every file path read or changed, each command run \
and its outcome, and the problems still open. Write plain text, at most 600 words.";

pub fn is_overflow(body: &str) -> bool {
    let body = body.to_ascii_lowercase();
    [
        "context length",
        "context window",
        "context_length",
        "maximum context",
        "n_ctx",
        "too many tokens",
        "exceeds the context",
        "prompt is too long",
    ]
    .iter()
    .any(|sign| body.contains(sign))
}

pub fn window_from(answer: &serde_json::Value) -> Option<usize> {
    [
        &answer["context_length"],
        &answer["loaded_context_length"],
        &answer["default_generation_settings"]["n_ctx"],
    ]
    .into_iter()
    .find_map(|value| value.as_u64())
    .filter(|window| *window >= 1_024)
    .map(|window| window as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::ToolCall;

    fn message(role: &str, content: &str) -> TranscriptMsg {
        TranscriptMsg {
            role: role.to_string(),
            content: content.to_string(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            images: Vec::new(),
        }
    }

    fn call(path: &str) -> TranscriptMsg {
        TranscriptMsg {
            role: "assistant".to_string(),
            content: String::new(),
            tool_calls: vec![ToolCall {
                id: format!("call_{path}"),
                name: "read_file".to_string(),
                arguments: format!("{{\"path\":\"{path}\"}}"),
            }],
            tool_call_id: None,
            images: Vec::new(),
        }
    }

    fn result(bytes: usize) -> TranscriptMsg {
        TranscriptMsg {
            role: "tool".to_string(),
            content: format!("first line\n{}", "x".repeat(bytes)),
            tool_calls: Vec::new(),
            tool_call_id: Some("call".to_string()),
            images: Vec::new(),
        }
    }

    fn long_turn(rounds: usize, bytes: usize) -> Vec<TranscriptMsg> {
        let mut transcript = vec![message("user", "fix the build")];
        for round in 0..rounds {
            transcript.push(call(&format!("src/file{round}.rs")));
            transcript.push(result(bytes));
        }
        transcript
    }

    fn budget(window: usize) -> Budget {
        Budget {
            window,
            reserve: answer_reserve(window),
            fixed: 1_000,
        }
    }

    #[test]
    fn the_answer_reserve_is_an_eighth_of_the_window_within_bounds() {
        assert_eq!(answer_reserve(131_072), 16_384);
        assert_eq!(answer_reserve(32_768), 4_096);
        assert_eq!(answer_reserve(4_096), 1_024);
    }

    #[test]
    fn small_conventions_are_inlined_whole() {
        let fitted = fit_conventions("CLAUDE.md", "# Rules\nBe brief.\n", 1_000);
        assert_eq!(
            fitted,
            "<file name=\"CLAUDE.md\">\n# Rules\nBe brief.\n</file>"
        );
    }

    #[test]
    fn large_conventions_send_the_head_and_the_headings() {
        let mut content = String::from("# Project\nintro line\n");
        for section in 0..200 {
            content.push_str(&format!("## Section {section}\n{}\n", "body ".repeat(40)));
        }

        let fitted = fit_conventions("CLAUDE.md", &content, 3_000);

        assert!(fitted.len() < 3_600, "fitted to {} bytes", fitted.len());
        assert!(
            fitted.starts_with("<file name=\"CLAUDE.md\" part=\"head\">\n# Project\nintro line")
        );
        assert!(fitted.contains("read it with read_file on the path CLAUDE.md"));
        assert!(fitted.contains(": ## Section 0"));
    }

    fn instructions_of(bytes: usize) -> String {
        let mut content = String::from("# Project\n");
        let mut section = 0;
        while content.len() < bytes {
            content.push_str(&format!("## Section {section}\n{}\n", "rule ".repeat(30)));
            section += 1;
        }
        content
    }

    #[test]
    fn the_inlined_instructions_stop_at_the_cap_on_a_large_window() {
        let share = conventions_share_bytes(262_144);
        assert_eq!(share, CONVENTIONS_CAP_BYTES);
        assert_eq!(conventions_share_bytes(32_768), 12_288);

        let fitted = fit_conventions("CLAUDE.md", &instructions_of(199_451), share);

        assert!(
            fitted.len() <= CONVENTIONS_CAP_BYTES + 512,
            "inlined {} bytes",
            fitted.len()
        );
    }

    #[test]
    fn the_agent_reads_each_section_past_the_cap_with_read_file() {
        let root = std::env::temp_dir().join(format!("whelk-context-cap-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let content = instructions_of(199_451);
        std::fs::write(root.join("CLAUDE.md"), &content).unwrap();

        let fitted = fit_conventions("CLAUDE.md", &content, CONVENTIONS_CAP_BYTES);
        let pointers: Vec<(usize, &str)> = fitted
            .lines()
            .filter_map(|line| line.split_once(": ## "))
            .filter_map(|(number, heading)| Some((number.parse().ok()?, heading)))
            .collect();
        let mut read = Vec::new();
        let mut offset = 1;
        loop {
            let window = whelk_tools::execute(
                whelk_tools::ReadFile::NAME,
                &serde_json::json!({ "path": "CLAUDE.md", "offset": offset }),
                &root,
            )
            .unwrap();
            let next = window
                .split_once("Read the next range with offset ")
                .and_then(|(_, rest)| rest.split('.').next()?.parse().ok());
            read.push(window);
            match next {
                Some(next) => offset = next,
                None => break,
            }
        }
        let section = whelk_tools::execute(
            whelk_tools::ReadFile::NAME,
            &serde_json::json!({ "path": "CLAUDE.md", "offset": pointers.last().unwrap().0, "limit": 1 }),
            &root,
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);

        assert!(pointers.len() > 10);
        assert!(section.contains(&format!("## {}", pointers.last().unwrap().1)));
        let whole = read.join("\n");
        let last_heading = content
            .lines()
            .rev()
            .find(|line| line.starts_with("## "))
            .unwrap();
        assert!(
            whole.contains(last_heading),
            "read_file reached the end of the file"
        );
    }

    #[test]
    fn older_tool_results_are_cut_first_and_recent_ones_kept() {
        let mut transcript = long_turn(10, 6_000);
        let budget = budget(16_000);

        assert!(cut_old_tool_results(&mut transcript, &budget, 0));

        assert!(transcript[2]
            .content
            .contains("[cut to fit the context window"));
        assert!(transcript[2].content.starts_with("first line\n"));
        assert!(
            transcript[20].content.len() > 6_000,
            "the newest result is whole"
        );
        assert!(budget.fits(&transcript));
    }

    #[test]
    fn a_compaction_keeps_the_task_and_the_latest_rounds() {
        let transcript = long_turn(60, 3_000);
        let budget = budget(32_768);

        let plan = plan_compaction(&transcript, &budget, 0).expect("a plan");
        let compacted = apply_compaction(&transcript, &plan, "Read sixty files.");

        assert_eq!(plan.anchor, Some(0));
        assert!(is_summary(&compacted[0]));
        assert!(compacted[0].content.contains("Read sixty files."));
        assert_eq!(compacted[1].content, "fix the build");
        assert_eq!(
            compacted[2].role, "assistant",
            "a kept span starts at a call, never at its result"
        );
        assert_eq!(
            compacted.last().map(|m| m.content.clone()),
            transcript.last().map(|m| m.content.clone())
        );
        assert!(budget.fits(&compacted));
    }

    #[test]
    fn earlier_turns_are_summarized_ahead_of_the_newest_request() {
        let mut transcript = long_turn(4, 100);
        transcript.push(message("assistant", "Done."));
        transcript.push(message("user", "now run the tests"));
        let budget = Budget {
            window: 2_000,
            reserve: 1_024,
            fixed: 0,
        };

        let plan = plan_compaction(&transcript, &budget, 0).expect("a plan");
        let compacted = apply_compaction(&transcript, &plan, "Fixed the build.");

        assert_eq!(plan.summarized(&transcript).len(), 10);
        assert_eq!(compacted.len(), 2);
        assert!(compacted[0].content.contains("Fixed the build."));
        assert_eq!(compacted[1].content, "now run the tests");
    }

    #[test]
    fn a_compaction_inside_a_turn_also_summarizes_the_turns_before_it() {
        let mut transcript = vec![
            message("user", "set up the repo"),
            message("assistant", "Set up."),
        ];
        transcript.extend(long_turn(60, 3_000));
        let budget = budget(32_768);

        let plan = plan_compaction(&transcript, &budget, 0).expect("a plan");
        let summarized = plan.summarized(&transcript);

        assert_eq!(plan.anchor, Some(2));
        assert_eq!(summarized[0].content, "set up the repo");
        assert_eq!(summarized[1].content, "Set up.");
        let compacted = apply_compaction(&transcript, &plan, "Set up, then read files.");
        assert_eq!(compacted[1].content, "fix the build");
    }

    #[test]
    fn a_transcript_holding_only_a_summary_and_the_tail_is_not_compacted_again() {
        let transcript = vec![
            message("system", &format!("{SUMMARY_HEADING}\nearlier")),
            message("user", "go"),
        ];
        let budget = Budget {
            window: 1_100,
            reserve: 1_024,
            fixed: 0,
        };

        assert_eq!(plan_compaction(&transcript, &budget, 0), None);
    }

    #[test]
    fn a_tightened_budget_is_under_the_transcript_it_failed_with() {
        let transcript = long_turn(3, 3_000);
        let budget = budget(131_072);

        let tightened = budget.tightened(&transcript);

        assert!(budget.fits(&transcript));
        assert!(!tightened.fits(&transcript));
    }

    #[test]
    fn a_compaction_cuts_to_the_target_so_the_next_rounds_need_none() {
        let mut transcript = long_turn(16, 6_000);
        let budget = budget(32_768);
        assert!(!budget.fits(&transcript));

        cut_old_tool_results(&mut transcript, &budget.target(), 0);

        assert!(budget.target().fits(&transcript));
        for round in 0..2 {
            transcript.push(call(&format!("src/next{round}.rs")));
            transcript.push(result(6_000));
            assert!(
                budget.fits(&transcript),
                "round {round} after the cut needs no compaction"
            );
        }
    }

    #[test]
    fn the_kept_head_ends_after_a_whole_round_within_a_quarter_of_the_limit() {
        let transcript = long_turn(20, 6_000);
        let budget = budget(32_768);
        let head = kept_head(&transcript, &budget);
        assert_eq!(
            head % 2,
            1,
            "the head ends after a result, never inside a round"
        );
        assert!(head >= 3);
        assert!(transcript_tokens(&transcript[..head]) <= budget.transcript_limit() / 4);
        assert!(transcript_tokens(&transcript[..head + 2]) > budget.transcript_limit() / 4);
    }

    #[test]
    fn after_a_compaction_the_head_is_everything_before_the_summary() {
        let transcript = long_turn(20, 6_000);
        let budget = budget(32_768);
        let head = kept_head(&transcript, &budget);
        let plan = plan_compaction(&transcript, &budget.target(), head).expect("a plan");
        let compacted = apply_compaction(&transcript, &plan, "Read files.");
        let wire = |messages: &[TranscriptMsg]| -> Vec<String> {
            messages
                .iter()
                .map(|m| format!("{}{}{:?}", m.role, m.content, m.tool_call_id))
                .collect()
        };
        assert_eq!(wire(&compacted[..head]), wire(&transcript[..head]));
        assert!(is_summary(&compacted[head]));
        assert_eq!(kept_head(&compacted, &budget), head);
    }

    #[test]
    fn results_in_the_head_stay_whole_unless_the_window_forces_a_cut() {
        let mut transcript = long_turn(20, 6_000);
        let budget = budget(32_768);
        let head = kept_head(&transcript, &budget);
        cut_old_tool_results(&mut transcript, &budget.target(), head);
        finish(&mut transcript, &budget, head);
        assert!(transcript[..head]
            .iter()
            .all(|m| !m.content.contains("[cut to fit")));
        assert!(budget.fits(&transcript));

        let mut transcript = long_turn(20, 6_000);
        let forced = budget.tightened(&transcript[..head + 2]);
        finish(&mut transcript, &forced, head);
        assert!(transcript[2].content.contains("[cut to fit"));
    }

    #[test]
    fn a_compaction_aims_at_half_the_limit() {
        let budget = budget(131_072);
        let target = budget.target();
        assert_eq!(
            target.transcript_limit(),
            budget.transcript_limit() - budget.transcript_limit() / 2
        );
    }

    #[test]
    fn the_mechanical_summary_names_the_tools_and_files() {
        let summary = mechanical_summary(&long_turn(2, 10));
        assert!(summary.contains("read_file"));
        assert!(summary.contains("src/file0.rs, src/file1.rs"));
    }

    #[test]
    fn an_overflow_answer_is_recognized() {
        assert!(is_overflow(
            "{\"error\":\"The number of tokens to keep from the initial prompt is greater than the context length\"}"
        ));
        assert!(is_overflow(
            "request (140000 tokens) exceeds the available context size, n_ctx 131072"
        ));
        assert!(!is_overflow("{\"error\":\"model not found\"}"));
    }

    #[test]
    fn the_window_is_read_from_each_server_shape() {
        assert_eq!(
            window_from(&serde_json::json!({"context_length": 200000})),
            Some(200_000)
        );
        assert_eq!(
            window_from(
                &serde_json::json!({"max_context_length": 262144, "loaded_context_length": 131072})
            ),
            Some(131_072)
        );
        assert_eq!(
            window_from(&serde_json::json!({"default_generation_settings": {"n_ctx": 8192}})),
            Some(8_192)
        );
        assert_eq!(window_from(&serde_json::json!({"id": "m"})), None);
    }
}
