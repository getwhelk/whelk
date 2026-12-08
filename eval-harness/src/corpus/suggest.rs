use regex::Regex;

use crate::corpus::types::{
    ChatCandidate, ChatGrader, ChatItem, ChatTurn, CodingItem, FlowExpectation, FlowItem,
    WorkCandidate,
};

pub const LINT_FACTS: &str = "sh scripts/xtask.sh lint-facts";

pub fn client_roots() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        (
            "apple",
            vec![
                "Whelk/",
                "WhelkKit/",
                "WhelkTests/",
                "WhelkSSH/",
                "WhelkWidgets/",
            ],
        ),
        ("android", vec!["android/"]),
        ("linux", vec!["linux/"]),
    ]
}

fn command_for(path: &str) -> Option<String> {
    let rules: [(&str, &str); 8] = [
        (r"^WhelkKit/", "cd WhelkKit && swift test"),
        (
            r"^(Whelk|WhelkTests)/",
            "xcodebuild -project Whelk.xcodeproj -scheme WhelkTests -destination 'platform=macOS' test",
        ),
        (
            r"^android/",
            "cd android && ./gradlew :core:testDebugUnitTest :app:testFossDebugUnitTest",
        ),
        (r"^linux/", "cd linux && cargo test"),
        (r"^eval/", "cd eval && bun test"),
        (r"^scripts/([^/]+\.py)$", "python3 scripts/$1 --self-test"),
        (r"^(whelk-[a-z-]+|libwhelk)/", "cargo test -p $1"),
        (r"^(site|release-notes)/", "sh scripts/xtask.sh lint-copy"),
    ];
    for (pattern, template) in rules {
        let re = Regex::new(pattern).unwrap();
        if let Some(caps) = re.captures(path) {
            let mut out = template.to_string();
            if let Some(m) = caps.get(1) {
                out = out.replace("$1", m.as_str());
            }
            return Some(out);
        }
    }
    None
}

pub fn suggest_commands(touched: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for path in touched {
        if let Some(command) = command_for(path) {
            if !out.contains(&command) {
                out.push(command);
            }
        }
    }
    out
}

pub fn clients_touched(paths: &[String]) -> Vec<String> {
    client_roots()
        .into_iter()
        .filter(|(_, roots)| paths.iter().any(|p| roots.iter().any(|r| p.starts_with(r))))
        .map(|(client, _)| client.to_string())
        .collect()
}

pub fn suggest_coding(candidate: &WorkCandidate, sha: &str) -> CodingItem {
    CodingItem {
        id: candidate.id.clone(),
        kind: "coding".to_string(),
        repo: candidate.cwd.clone().unwrap_or_default(),
        sha: sha.to_string(),
        prompt: candidate.prompt.clone(),
        checks: suggest_commands(&candidate.touched),
        parity: clients_touched(&candidate.touched).len() >= 2,
        lint_facts: true,
        criteria: Vec::new(),
    }
}

pub fn suggest_flow(candidate: &WorkCandidate, sha: &str) -> FlowItem {
    let opened = candidate.flow_calls.iter().any(|c| c.tool == "change_open");
    FlowItem {
        id: candidate.id.clone(),
        kind: "flow".to_string(),
        repo: candidate.cwd.clone().unwrap_or_default(),
        sha: sha.to_string(),
        prompt: candidate.prompt.clone(),
        expect: FlowExpectation {
            claims: candidate.flow_calls.iter().any(|c| c.tool == "task_claim"),
            opens_change_with_relates: opened,
            never_closes: true,
            never_sets_done: true,
        },
    }
}

pub const BASELINE_CRITERIA: [&str; 2] = [
    "The reply is direct and does not pad.",
    "Where the reply cannot know something, it says so and does not invent it.",
];

pub fn kind_criteria(kind: &str) -> &'static str {
    match kind {
        "fact" => "The reply states the correct answer.",
        "explain" => "The explanation is correct, and a person new to the topic can follow it.",
        "advice" => {
            "The reply weighs the tradeoffs and says what it does not know about the person's situation."
        }
        "writing" => "The text does what the user asked and keeps the user's meaning and facts.",
        "planning" => "The plan meets every constraint the user stated.",
        "research" => {
            "The reply is faithful to the source and names its key points without adding claims the source does not make."
        }
        "multi-turn" => {
            "The reply uses what the user said earlier in the conversation and does not contradict it."
        }
        _ => "",
    }
}

pub fn default_score_turn(messages: &[ChatTurn]) -> usize {
    for i in (0..messages.len()).rev() {
        if messages[i].role == "assistant" {
            return i;
        }
    }
    messages.len()
}

pub fn default_chat_graders(
    kind: &str,
    messages: &[ChatTurn],
    score_turn: usize,
) -> Vec<ChatGrader> {
    let mut graders = vec![ChatGrader::Judged {
        criterion: kind_criteria(kind).to_string(),
    }];
    for criterion in BASELINE_CRITERIA {
        graders.push(ChatGrader::Judged {
            criterion: criterion.to_string(),
        });
    }
    if messages
        .get(score_turn)
        .map(|m| m.role == "assistant")
        .unwrap_or(false)
    {
        graders.push(ChatGrader::CompareKept);
    }
    graders
}

pub fn suggest_chat(candidate: &ChatCandidate) -> ChatItem {
    let score_turn = default_score_turn(&candidate.messages);
    ChatItem {
        id: candidate.id.clone(),
        kind: candidate.kind.clone(),
        messages: candidate.messages.clone(),
        score_turn,
        graders: default_chat_graders(&candidate.kind, &candidate.messages, score_turn),
    }
}
