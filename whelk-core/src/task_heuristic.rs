use crate::routing::RouterTask;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TaskConfidence {
    High,
    Low,
}

impl TaskConfidence {
    pub fn wire(self) -> &'static str {
        match self {
            TaskConfidence::High => "high",
            TaskConfidence::Low => "low",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct TaskClassification {
    pub task: RouterTask,
    pub confidence: TaskConfidence,
}

const RESEARCH_WORDS: &[&str] = &[
    "research",
    "cite",
    "citation",
    "sources",
    "source",
    "literature",
];

const RESEARCH_PHRASES: &[&str] = &[
    "http://",
    "https://",
    "look up",
    "search for",
    "find sources",
    "what's new",
    "latest news",
    "compare and contrast",
    "survey of",
    "what is the evidence",
    "pros and cons of",
    "history of",
    "state of the art",
];

const CODE_WORDS: &[&str] = &[
    "refactor",
    "stacktrace",
    "traceback",
    "compile",
    "compiler",
    "segfault",
    "exception",
    "regex",
    "function",
    "sql",
    "swiftui",
    "swift",
    "kotlin",
    "rust",
    "typescript",
    "javascript",
    "python",
    "golang",
    "gradle",
    "xcode",
    "git",
    "npm",
    "cargo",
];

const CODE_PHRASES: &[&str] = &[
    "stack trace",
    "null pointer",
    "runtime error",
    "unit test",
    "bug in",
    "error:",
    "func ",
    "def ",
    "class ",
    "import ",
    ".swift",
    ".py",
    ".ts",
    ".tsx",
    ".rs",
    ".go",
    ".js",
    ".java",
    ".cpp",
];

const CHARS_PER_TOKEN: usize = 4;
const SHORT_DRAFT_TOKENS: usize = 3;

#[uniffi::export]
pub fn classify_task(text: String) -> TaskClassification {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();

    if text.contains("```") || is_diff(&text) {
        return classified(RouterTask::Code, TaskConfidence::High);
    }
    if hits(&lower, &words, RESEARCH_WORDS, RESEARCH_PHRASES) > 0 {
        return classified(RouterTask::Research, TaskConfidence::High);
    }
    let code_hits = hits(&lower, &words, CODE_WORDS, CODE_PHRASES);
    if code_hits > 0 {
        let confidence = if code_hits >= 2 {
            TaskConfidence::High
        } else {
            TaskConfidence::Low
        };
        return classified(RouterTask::Code, confidence);
    }
    let confidence = if estimate_tokens(text.trim()) < SHORT_DRAFT_TOKENS {
        TaskConfidence::Low
    } else {
        TaskConfidence::High
    };
    classified(RouterTask::General, confidence)
}

#[uniffi::export]
pub fn task_confidence_key(confidence: TaskConfidence) -> String {
    confidence.wire().to_string()
}

fn classified(task: RouterTask, confidence: TaskConfidence) -> TaskClassification {
    TaskClassification { task, confidence }
}

fn is_diff(text: &str) -> bool {
    text.contains("diff --git") || text.lines().any(|line| line.starts_with("@@ -"))
}

fn hits(lower: &str, words: &[&str], lexicon: &[&str], phrases: &[&str]) -> usize {
    let word_hits = lexicon.iter().filter(|term| words.contains(term)).count();
    let phrase_hits = phrases.iter().filter(|term| lower.contains(*term)).count();
    word_hits + phrase_hits
}

fn estimate_tokens(text: &str) -> usize {
    match text.chars().count() {
        0 => 0,
        count => (count / CHARS_PER_TOKEN).max(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(text: &str) -> RouterTask {
        classify_task(text.to_string()).task
    }

    #[test]
    fn a_fence_beats_a_research_word() {
        assert_eq!(
            task("research this bug\n```python\nassert 1 == 2\n```"),
            RouterTask::Code
        );
    }

    #[test]
    fn a_word_inside_another_word_is_not_a_signal() {
        assert_eq!(task("I'm so excited about dinner!"), RouterTask::General);
        assert_eq!(task("tell me about human resources"), RouterTask::General);
        assert_eq!(task("I trust my digit sense"), RouterTask::General);
    }

    #[test]
    fn a_greeting_is_general_with_low_confidence() {
        assert_eq!(
            classify_task("hi".into()),
            classified(RouterTask::General, TaskConfidence::Low)
        );
    }

    #[test]
    fn one_code_word_is_code_with_low_confidence() {
        assert_eq!(
            classify_task("can you refactor my essay outline".into()),
            classified(RouterTask::Code, TaskConfidence::Low)
        );
    }

    #[test]
    fn the_token_estimate_is_never_zero_for_text() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("a"), 1);
        assert_eq!(estimate_tokens(&"word ".repeat(100)), 125);
    }
}
