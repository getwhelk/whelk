use std::io::BufRead;
use std::path::Path;
use std::process::Command;

use regex::Regex;
use serde_json::json;

use crate::corpus::store::{
    corpus_root_default, dirs, excluded_by, load_exclusions, read_json_dir, remove_json,
    save_exclusions, write_json,
};
use crate::corpus::suggest::{default_chat_graders, suggest_chat, suggest_coding, suggest_flow};
use crate::corpus::types::{
    Candidate, ChatGrader, ChatItem, CodingItem, CorpusItem, Exclusions, FlowItem, CHAT_KINDS,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Choose,
    Kind,
    Topic,
    Checks,
    Done,
}

pub struct ReviewState {
    pub queue: Vec<Candidate>,
    pub index: usize,
    pub phase: Phase,
    pub draft: Option<CorpusItem>,
}

pub enum Effect {
    Approve(CorpusItem),
    Reject(String),
    Exclude { word: String, ids: Vec<String> },
    EditKind(Candidate),
}

pub struct ReviewContext {
    pub resolve_sha: Box<dyn Fn(&crate::corpus::types::WorkCandidate) -> String>,
}

pub struct StepResult {
    pub state: ReviewState,
    pub effects: Vec<Effect>,
    pub say: Vec<String>,
}

const PROMPT_PREVIEW: usize = 1500;

pub fn start_review(queue: Vec<Candidate>) -> ReviewState {
    let phase = if queue.is_empty() {
        Phase::Done
    } else {
        Phase::Choose
    };
    ReviewState {
        queue,
        index: 0,
        phase,
        draft: None,
    }
}

pub fn current(state: &ReviewState) -> Option<&Candidate> {
    state.queue.get(state.index)
}

fn advance(mut state: ReviewState) -> ReviewState {
    state.index += 1;
    state.phase = if state.index < state.queue.len() {
        Phase::Choose
    } else {
        Phase::Done
    };
    state.draft = None;
    state
}

fn kinds_for(candidate: &Candidate) -> Vec<String> {
    match candidate {
        Candidate::ClaudeCode(_) => vec!["coding".to_string(), "flow".to_string()],
        Candidate::ClaudeAi(_) => CHAT_KINDS.iter().map(|s| s.to_string()).collect(),
    }
}

fn draft_for(candidate: &Candidate, ctx: &ReviewContext) -> CorpusItem {
    match candidate {
        Candidate::ClaudeAi(c) => CorpusItem::Chat(suggest_chat(c)),
        Candidate::ClaudeCode(w) => {
            let sha = (ctx.resolve_sha)(w);
            if w.kind == "coding" {
                CorpusItem::Coding(suggest_coding(w, &sha))
            } else {
                CorpusItem::Flow(suggest_flow(w, &sha))
            }
        }
    }
}

fn result(state: ReviewState, effects: Vec<Effect>, say: Vec<String>) -> StepResult {
    StepResult {
        state,
        effects,
        say,
    }
}

fn choose(mut state: ReviewState, input: &str, ctx: &ReviewContext) -> StepResult {
    let Some(candidate) = state.queue.get(state.index) else {
        state.phase = Phase::Done;
        return result(state, vec![], vec![]);
    };
    match input {
        "a" | "approve" => {
            let draft = draft_for(candidate, ctx);
            state.phase = Phase::Checks;
            state.draft = Some(draft);
            result(state, vec![], vec![])
        }
        "r" | "reject" => {
            let id = candidate.id().to_string();
            result(advance(state), vec![Effect::Reject(id)], vec![])
        }
        "x" | "exclude" => {
            state.phase = Phase::Topic;
            result(state, vec![], vec![])
        }
        "k" | "kind" => {
            state.phase = Phase::Kind;
            result(state, vec![], vec![])
        }
        "n" | "next" => result(advance(state), vec![], vec![]),
        "q" | "quit" => {
            state.phase = Phase::Done;
            result(state, vec![], vec![])
        }
        _ => result(
            state,
            vec![],
            vec!["Type a (approve), r (reject), x (exclude a topic), k (edit the kind), n (next) or q (quit).".to_string()],
        ),
    }
}

fn edit_kind(mut state: ReviewState, input: &str) -> StepResult {
    let Some(candidate) = state.queue.get(state.index).cloned() else {
        state.phase = Phase::Done;
        return result(state, vec![], vec![]);
    };
    if input.is_empty() {
        state.phase = Phase::Choose;
        return result(state, vec![], vec![]);
    }
    let allowed = kinds_for(&candidate);
    if !allowed.iter().any(|k| k == input) {
        return result(
            state,
            vec![],
            vec![format!("The kind must be one of: {}.", allowed.join(", "))],
        );
    }
    let mut edited = candidate;
    edited.set_kind(input.to_string());
    state.queue[state.index] = edited.clone();
    state.phase = Phase::Choose;
    result(state, vec![Effect::EditKind(edited)], vec![])
}

fn exclude_topic(mut state: ReviewState, input: &str) -> StepResult {
    let Some(candidate) = state.queue.get(state.index).cloned() else {
        state.phase = Phase::Done;
        return result(state, vec![], vec![]);
    };
    let word = input.trim().to_string();
    if word.is_empty() {
        state.phase = Phase::Choose;
        return result(state, vec![], vec![]);
    }
    let rule = Exclusions {
        words: vec![word.clone()],
        ..Default::default()
    };
    let mut matched_ids: Vec<String> = Vec::new();
    let mut kept_later: Vec<Candidate> = Vec::new();
    for c in state.queue.iter().skip(state.index + 1) {
        if excluded_by(c, &rule).is_some() {
            matched_ids.push(c.id().to_string());
        } else {
            kept_later.push(c.clone());
        }
    }
    let mut queue: Vec<Candidate> = state.queue[..=state.index].to_vec();
    queue.extend(kept_later);
    let mut ids = vec![candidate.id().to_string()];
    ids.extend(matched_ids);
    let count = ids.len();
    state.queue = queue;
    let say = vec![format!(
        "Excluded \"{word}\": {count} candidate(s) removed."
    )];
    result(advance(state), vec![Effect::Exclude { word, ids }], say)
}

fn sha_ok(sha: &str) -> bool {
    Regex::new(r"^[0-9a-f]{7,40}$").unwrap().is_match(sha)
}

fn missing(draft: &CorpusItem) -> Option<String> {
    match draft {
        CorpusItem::Chat(c) => {
            if c.graders.is_empty() {
                Some("Add at least one check, or type cancel.".to_string())
            } else {
                None
            }
        }
        CorpusItem::Coding(c) => missing_work(&c.repo, &c.sha),
        CorpusItem::Flow(f) => missing_work(&f.repo, &f.sha),
    }
}

fn missing_work(repo: &str, sha: &str) -> Option<String> {
    if repo.is_empty() {
        return Some("The item has no repository. Type repo <path>.".to_string());
    }
    if !sha_ok(sha) {
        return Some("The item has no base commit. Type sha <commit>.".to_string());
    }
    None
}

fn coding_line(draft: &CodingItem, line: &str) -> Result<CodingItem, String> {
    let mut next = draft.clone();
    if line == "parity" {
        next.parity = !next.parity;
    } else if line == "facts" {
        next.lint_facts = !next.lint_facts;
    } else if line == "clear" {
        next.checks.clear();
        next.criteria.clear();
    } else if let Some(cmd) = line.strip_prefix("$ ") {
        next.checks.push(cmd.trim().to_string());
    } else if let Some(crit) = line.strip_prefix("? ") {
        next.criteria.push(crit.trim().to_string());
    } else {
        return Err(
            "Type $ <command>, ? <criterion>, parity, facts, clear, sha <commit> or repo <path>."
                .to_string(),
        );
    }
    Ok(next)
}

fn flow_line(draft: &FlowItem, line: &str) -> Result<FlowItem, String> {
    let mut next = draft.clone();
    if line == "claims" {
        next.expect.claims = !next.expect.claims;
    } else if line == "relates" {
        next.expect.opens_change_with_relates = !next.expect.opens_change_with_relates;
    } else {
        return Err("Type claims, relates, sha <commit> or repo <path>.".to_string());
    }
    Ok(next)
}

fn chat_line(draft: &ChatItem, line: &str) -> Result<ChatItem, String> {
    let mut next = draft.clone();
    if line == "clear" {
        next.graders.clear();
        return Ok(next);
    }
    if let Some(answer) = line.strip_prefix("= ") {
        next.graders.push(ChatGrader::Exact {
            answer: answer.trim().to_string(),
        });
        return Ok(next);
    }
    if let Some(crit) = line.strip_prefix("? ") {
        next.graders.push(ChatGrader::Judged {
            criterion: crit.trim().to_string(),
        });
        return Ok(next);
    }
    if let Some(pattern) = line.strip_prefix("~ ") {
        let pattern = pattern.trim().to_string();
        if Regex::new(&format!("(?i){pattern}")).is_err() {
            return Err(format!(
                "\"{pattern}\" is not a valid regular expression. Type it again."
            ));
        }
        next.graders.push(ChatGrader::Regex {
            pattern,
            flags: Some("i".to_string()),
        });
        return Ok(next);
    }
    if line == "kept" {
        return if next
            .messages
            .get(next.score_turn)
            .map(|m| m.role == "assistant")
            .unwrap_or(false)
        {
            next.graders.push(ChatGrader::CompareKept);
            Ok(next)
        } else {
            Err("The scored turn has no kept answer to compare with.".to_string())
        };
    }
    if let Some(caps) = Regex::new(r"^turn (\d+)$").unwrap().captures(line) {
        let score_turn: usize = caps[1].parse().unwrap_or(0);
        if score_turn < 1 || score_turn > next.messages.len() {
            return Err(format!(
                "The turn must be from 1 to {}.",
                next.messages.len()
            ));
        }
        if next
            .messages
            .get(score_turn)
            .map(|m| m.role == "user")
            .unwrap_or(false)
        {
            return Err(
                "The scored turn must be a reply, so pick an assistant turn or the end."
                    .to_string(),
            );
        }
        next.score_turn = score_turn;
        next.graders = default_chat_graders(&next.kind, &next.messages, score_turn);
        return Ok(next);
    }
    Err("Type = <answer>, ~ <regex>, ? <criterion>, kept, turn <n>, clear or cancel.".to_string())
}

fn checks(mut state: ReviewState, input: &str) -> StepResult {
    let Some(draft) = state.draft.clone() else {
        state.phase = Phase::Choose;
        return result(state, vec![], vec![]);
    };
    let line = input.trim();
    if line == "cancel" {
        state.phase = Phase::Choose;
        state.draft = None;
        return result(state, vec![], vec![]);
    }
    if line.is_empty() || line == "." {
        if let Some(problem) = missing(&draft) {
            return result(state, vec![], vec![problem]);
        }
        let id = draft.id().to_string();
        return result(
            advance(state),
            vec![Effect::Approve(draft)],
            vec![format!("Approved {id}.")],
        );
    }
    if !matches!(draft, CorpusItem::Chat(_)) {
        if let Some(caps) = Regex::new(r"^sha ([0-9a-f]{7,40})$")
            .unwrap()
            .captures(line)
        {
            let sha = caps[1].to_string();
            let updated = match draft {
                CorpusItem::Coding(mut c) => {
                    c.sha = sha;
                    CorpusItem::Coding(c)
                }
                CorpusItem::Flow(mut f) => {
                    f.sha = sha;
                    CorpusItem::Flow(f)
                }
                other => other,
            };
            state.draft = Some(updated);
            return result(state, vec![], vec![]);
        }
        if let Some(repo) = line.strip_prefix("repo ") {
            let repo = repo.trim().to_string();
            let updated = match draft {
                CorpusItem::Coding(mut c) => {
                    c.repo = repo;
                    CorpusItem::Coding(c)
                }
                CorpusItem::Flow(mut f) => {
                    f.repo = repo;
                    CorpusItem::Flow(f)
                }
                other => other,
            };
            state.draft = Some(updated);
            return result(state, vec![], vec![]);
        }
    }
    let next: Result<CorpusItem, String> = match &draft {
        CorpusItem::Coding(c) => coding_line(c, line).map(CorpusItem::Coding),
        CorpusItem::Flow(f) => flow_line(f, line).map(CorpusItem::Flow),
        CorpusItem::Chat(c) => chat_line(c, line).map(CorpusItem::Chat),
    };
    match next {
        Ok(item) => {
            state.draft = Some(item);
            result(state, vec![], vec![])
        }
        Err(message) => result(state, vec![], vec![message]),
    }
}

pub fn review_step(state: ReviewState, input: &str, ctx: &ReviewContext) -> StepResult {
    let line = input.trim().to_string();
    match state.phase {
        Phase::Choose => choose(state, &line.to_lowercase(), ctx),
        Phase::Kind => edit_kind(state, &line.to_lowercase()),
        Phase::Topic => exclude_topic(state, &line),
        Phase::Checks => checks(state, input),
        Phase::Done => result(state, vec![], vec![]),
    }
}

fn describe_draft(draft: &CorpusItem) -> Vec<String> {
    match draft {
        CorpusItem::Coding(c) => {
            let mut lines = vec![format!(
                "repo {} at {}",
                if c.repo.is_empty() { "(none)" } else { &c.repo },
                if c.sha.is_empty() {
                    "(no commit)"
                } else {
                    &c.sha
                }
            )];
            lines.extend(c.checks.iter().map(|x| format!("  $ {x}")));
            lines.extend(c.criteria.iter().map(|x| format!("  ? {x}")));
            lines.push(format!(
                "  parity {}, lint-facts {}",
                if c.parity { "on" } else { "off" },
                if c.lint_facts { "on" } else { "off" }
            ));
            lines
        }
        CorpusItem::Flow(f) => vec![
            format!(
                "repo {} at {}",
                if f.repo.is_empty() { "(none)" } else { &f.repo },
                if f.sha.is_empty() {
                    "(no commit)"
                } else {
                    &f.sha
                }
            ),
            format!(
                "  claims {}, relates {}, never closes, never sets done",
                if f.expect.claims { "on" } else { "off" },
                if f.expect.opens_change_with_relates {
                    "on"
                } else {
                    "off"
                }
            ),
        ],
        CorpusItem::Chat(c) => {
            let mut lines = vec![format!(
                "scored turn {} of {}",
                c.score_turn,
                c.messages.len()
            )];
            for g in &c.graders {
                lines.push(match g {
                    ChatGrader::Exact { answer } => format!("  = {answer}"),
                    ChatGrader::Regex { pattern, .. } => format!("  ~ {pattern}"),
                    ChatGrader::Judged { criterion } => format!("  ? {criterion}"),
                    ChatGrader::CompareKept => "  kept (compare with the kept answer)".to_string(),
                });
            }
            lines
        }
    }
}

pub fn render(state: &ReviewState) -> String {
    let Some(candidate) = current(state) else {
        return "No more candidates.".to_string();
    };
    if state.phase == Phase::Done {
        return "No more candidates.".to_string();
    }
    if state.phase == Phase::Kind {
        return format!(
            "Kind ({}), or Enter to go back:",
            kinds_for(candidate).join(", ")
        );
    }
    if state.phase == Phase::Topic {
        return "A word or phrase to exclude from the corpus, or Enter to go back:".to_string();
    }
    if state.phase == Phase::Checks {
        if let Some(draft) = &state.draft {
            let mut lines = vec!["Checks:".to_string()];
            lines.extend(describe_draft(draft));
            lines.push("Add a line, or press Enter to approve, or type cancel.".to_string());
            return lines.join("\n");
        }
    }
    let mut header = vec![
        format!(
            "[{}/{}] {}",
            state.index + 1,
            state.queue.len(),
            candidate.id()
        ),
        format!(
            "kind {}, {} chars, {} turn(s), {}",
            candidate.kind(),
            candidate.chars(),
            candidate.turns(),
            candidate.when().unwrap_or("no time")
        ),
    ];
    match candidate {
        Candidate::ClaudeCode(w) => {
            header.push(format!(
                "cwd {}, branch {}",
                w.cwd.as_deref().unwrap_or("?"),
                w.git_branch.as_deref().unwrap_or("?")
            ));
            header.push(format!(
                "touched {} file(s): {}",
                w.touched.len(),
                w.touched
                    .iter()
                    .take(6)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            header.push(format!(
                "commits {}, board calls {}",
                w.commits.len(),
                w.flow_calls.len()
            ));
        }
        Candidate::ClaudeAi(c) => {
            header.push(format!(
                "{} message(s), kept answer {}",
                c.messages.len(),
                if c.kept_answer { "yes" } else { "no" }
            ));
        }
    }
    let prompt = candidate.prompt();
    let prompt = if prompt.chars().count() > PROMPT_PREVIEW {
        let shown: String = prompt.chars().take(PROMPT_PREVIEW).collect();
        format!(
            "{shown}\n[{} more chars]",
            prompt.chars().count() - PROMPT_PREVIEW
        )
    } else {
        prompt.to_string()
    };
    let mut lines = header;
    lines.push(String::new());
    lines.push(prompt);
    lines.push(String::new());
    lines.push(
        "a approve, r reject, x exclude a topic, k edit the kind, n next, q quit".to_string(),
    );
    lines.join("\n")
}

pub struct BulkApproval {
    pub items: Vec<CorpusItem>,
    pub skipped: std::collections::BTreeMap<String, usize>,
}

pub fn approve_all(queue: &[Candidate], ctx: &ReviewContext) -> BulkApproval {
    let mut items = Vec::new();
    let mut skipped = std::collections::BTreeMap::new();
    for candidate in queue {
        let draft = draft_for(candidate, ctx);
        match missing(&draft) {
            Some(why) => *skipped.entry(why).or_insert(0) += 1,
            None => items.push(draft),
        }
    }
    BulkApproval { items, skipped }
}

pub fn git_resolve_sha(candidate: &crate::corpus::types::WorkCandidate) -> String {
    let Some(cwd) = &candidate.cwd else {
        return String::new();
    };
    if !Path::new(cwd).exists() {
        return String::new();
    }
    let mut args = vec![
        "-C".to_string(),
        cwd.clone(),
        "rev-list".to_string(),
        "-1".to_string(),
        "--first-parent".to_string(),
    ];
    if let Some(when) = &candidate.when {
        args.push(format!("--before={when}"));
    }
    args.push("HEAD".to_string());
    match Command::new("git").args(&args).output() {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        _ => String::new(),
    }
}

fn apply(root: &Path, effect: &Effect) {
    let where_ = dirs(root);
    match effect {
        Effect::Approve(item) => {
            if let Ok(value) = serde_json::to_value(item) {
                let _ = write_json(&where_.approved, item.id(), &value);
            }
            remove_json(&where_.candidates, item.id());
        }
        Effect::Reject(id) => {
            let _ = write_json(
                &where_.rejected,
                id,
                &json!({ "id": id, "reason": "rejected" }),
            );
            remove_json(&where_.candidates, id);
        }
        Effect::Exclude { word, ids } => {
            let mut exclusions = load_exclusions(&where_.exclude);
            if !exclusions.words.contains(word) {
                exclusions.words.push(word.clone());
            }
            let _ = save_exclusions(&where_.exclude, &exclusions);
            for id in ids {
                let _ = write_json(
                    &where_.rejected,
                    id,
                    &json!({ "id": id, "reason": "excluded" }),
                );
                remove_json(&where_.candidates, id);
            }
        }
        Effect::EditKind(candidate) => {
            if let Ok(value) = serde_json::to_value(candidate) {
                let _ = write_json(&where_.candidates, candidate.id(), &value);
            }
        }
    }
}

pub fn cli() -> i32 {
    let root = match corpus_root_default() {
        Ok(root) => root,
        Err(message) => {
            eprintln!("{message}");
            return 78;
        }
    };
    let queue: Vec<Candidate> = read_json_dir(&dirs(&root).candidates);
    let ctx = ReviewContext {
        resolve_sha: Box::new(git_resolve_sha),
    };
    if std::env::args().any(|a| a == "--approve-all") {
        let bulk = approve_all(&queue, &ctx);
        for item in &bulk.items {
            apply(&root, &Effect::Approve(item.clone()));
        }
        println!(
            "Approved {} of {} candidate(s) with the suggested checks.",
            bulk.items.len(),
            queue.len()
        );
        for (why, n) in &bulk.skipped {
            println!("  left for review, {n}: {why}");
        }
        return 0;
    }
    let mut state = start_review(queue);
    println!(
        "{} candidate(s) to review in {}.\n",
        state.queue.len(),
        dirs(&root).candidates.display()
    );
    println!("{}", render(&state));
    if state.phase == Phase::Done {
        return 0;
    }
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let step = review_step(state, &line, &ctx);
        for effect in &step.effects {
            apply(&root, effect);
        }
        for sentence in &step.say {
            println!("{sentence}");
        }
        state = step.state;
        println!("\n{}", render(&state));
        if state.phase == Phase::Done {
            break;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::types::{ChatCandidate, ChatTurn};

    fn chat_candidate() -> Candidate {
        Candidate::ClaudeAi(ChatCandidate {
            id: "ai-1".into(),
            kind: "fact".into(),
            title: "t".into(),
            prompt: "What is the capital of Japan?".into(),
            when: None,
            chars: 10,
            turns: 1,
            conversation_id: "ai-1".into(),
            messages: vec![
                ChatTurn {
                    role: "user".into(),
                    text: "What is the capital of Japan?".into(),
                },
                ChatTurn {
                    role: "assistant".into(),
                    text: "Tokyo.".into(),
                },
            ],
            kept_answer: true,
        })
    }

    fn ctx() -> ReviewContext {
        ReviewContext {
            resolve_sha: Box::new(|_| "deadbeef".to_string()),
        }
    }

    #[test]
    fn approve_a_chat_item_emits_an_approve_effect() {
        let state = start_review(vec![chat_candidate()]);
        let step = review_step(state, "a", &ctx());
        assert_eq!(step.state.phase as i32, Phase::Checks as i32);
        let step2 = review_step(step.state, "", &ctx());
        assert!(matches!(step2.effects.first(), Some(Effect::Approve(_))));
    }

    #[test]
    fn an_unknown_choice_says_the_help_line() {
        let state = start_review(vec![chat_candidate()]);
        let step = review_step(state, "z", &ctx());
        assert!(step.say.first().unwrap().contains("approve"));
    }
}
