use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;

use super::args::plain_run;
use super::text::{plain, py_strip, read_text, split_lines};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "lint-voice";
const REQUEST: &str = "SFSpeechAudioBufferRecognitionRequest()";
const RUST_CLIENT_PREFIXES: [&str; 2] = ["linux/", "whelk-tui/"];

static NETWORK_RECOGNIZER: LazyLock<Regex> =
    LazyLock::new(|| plain(r"(?:^|[^A-Za-z])createSpeechRecognizer\s*\("));
static ON_DEVICE: LazyLock<Regex> =
    LazyLock::new(|| plain(r"requiresOnDeviceRecognition\s*=\s*true"));
static CLOUD_STT: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r"(?i)deepgram|assemblyai|speech\.googleapis\.com|cognitiveservices|api\.openai\.com/v1/audio|api\.anthropic\.com.*audio",
    )
});

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run(GATE, args) {
        return Outcome::usage(problem);
    }
    match scan(tree) {
        Ok(outcome) => outcome,
        Err(problem) => Outcome::refuse(vec![problem]),
    }
}

fn is_comment(line: &str) -> bool {
    line.trim_start_matches(super::text::is_py_space)
        .starts_with("//")
}

fn android_findings(source: &str) -> Vec<String> {
    split_lines(source)
        .into_iter()
        .filter(|line| NETWORK_RECOGNIZER.is_match(line) && !is_comment(line))
        .map(|line| py_strip(line).to_string())
        .collect()
}

fn apple_findings(source: &str) -> Vec<String> {
    let lines = split_lines(source);
    let mut findings = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if !line.contains(REQUEST) || is_comment(line) {
            continue;
        }
        let window = lines[index..lines.len().min(index + 12)].join("\n");
        if !ON_DEVICE.is_match(&window) {
            findings.push(py_strip(line).to_string());
        }
    }
    findings
}

fn rust_client_findings(source: &str) -> Vec<String> {
    split_lines(source)
        .into_iter()
        .filter(|line| CLOUD_STT.is_match(line) && !is_comment(line))
        .map(|line| py_strip(line).to_string())
        .collect()
}

fn sorted_tracked(tree: &Tree, suffix: &str) -> Result<Vec<String>, String> {
    let mut paths: Vec<PathBuf> = tree
        .tracked_with(suffix)?
        .into_iter()
        .map(PathBuf::from)
        .collect();
    paths.sort();
    Ok(paths
        .into_iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect())
}

fn scan(tree: &Tree) -> Result<Outcome, String> {
    let mut findings: Vec<(String, String)> = Vec::new();
    for relative in sorted_tracked(tree, ".kt")? {
        for line in android_findings(&read_text(&tree.path(&relative))?) {
            findings.push((relative.clone(), format!("network recognizer: {line}")));
        }
    }
    for relative in sorted_tracked(tree, ".swift")? {
        for line in apple_findings(&read_text(&tree.path(&relative))?) {
            findings.push((
                relative.clone(),
                format!("request may leave the device: {line}"),
            ));
        }
    }
    for relative in sorted_tracked(tree, ".rs")? {
        if !RUST_CLIENT_PREFIXES
            .iter()
            .any(|prefix| relative.starts_with(prefix))
        {
            continue;
        }
        for line in rust_client_findings(&read_text(&tree.path(&relative))?) {
            findings.push((
                relative.clone(),
                format!("cloud speech-to-text in a Rust client: {line}"),
            ));
        }
    }
    if findings.is_empty() {
        return Ok(Outcome::pass(vec![
            "Voice gate clean: recognition is on-device on every client.".to_string(),
        ]));
    }
    let mut lines = vec![
        "error: voice mode could send audio off the device.".to_string(),
        String::new(),
    ];
    lines.extend(
        findings
            .into_iter()
            .map(|(path, why)| format!("  {path}: {why}")),
    );
    lines.push(String::new());
    lines.push(
        "Android: use SpeechRecognizer.createOnDeviceSpeechRecognizer and refuse where it is unavailable."
            .to_string(),
    );
    lines.push("Apple: set requiresOnDeviceRecognition = true beside the request.".to_string());
    Ok(Outcome::refuse(lines))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_network_recognizer_is_a_finding() {
        assert!(
            !android_findings("val r = SpeechRecognizer.createSpeechRecognizer(context)")
                .is_empty()
        );
    }

    #[test]
    fn the_on_device_recognizer_is_not() {
        assert!(android_findings(
            "val r = SpeechRecognizer.createOnDeviceSpeechRecognizer(context)"
        )
        .is_empty());
    }

    #[test]
    fn a_comment_about_it_is_not_a_finding() {
        assert!(android_findings("// never createSpeechRecognizer(context)").is_empty());
    }

    #[test]
    fn a_bare_call_at_the_line_start_is_a_finding() {
        assert!(!android_findings("createSpeechRecognizer(context)").is_empty());
        assert!(android_findings("xcreateSpeechRecognizer(context)").is_empty());
    }

    #[test]
    fn a_request_that_never_says_on_device_is_a_finding() {
        assert!(
            !apple_findings("let request = SFSpeechAudioBufferRecognitionRequest()\n").is_empty()
        );
    }

    #[test]
    fn a_request_that_does_say_so_is_not() {
        assert!(apple_findings(
            "let request = SFSpeechAudioBufferRecognitionRequest()\n\
             request.shouldReportPartialResults = true\n\
             request.requiresOnDeviceRecognition = true\n"
        )
        .is_empty());
    }

    #[test]
    fn and_setting_it_to_false_is_still_a_finding() {
        assert!(!apple_findings(
            "let request = SFSpeechAudioBufferRecognitionRequest()\n\
             request.requiresOnDeviceRecognition = false\n"
        )
        .is_empty());
    }

    #[test]
    fn a_file_with_no_speech_in_it_is_clean() {
        assert!(apple_findings("let session = URLSession.shared\n").is_empty());
    }

    #[test]
    fn a_cloud_recognizer_in_a_rust_client_is_a_finding() {
        assert!(
            !rust_client_findings("let url = \"https://api.deepgram.com/v1/listen\";").is_empty()
        );
    }

    #[test]
    fn the_on_device_whisper_path_is_not_a_finding() {
        assert!(
            rust_client_findings("let text = whelk_speech::Transcriber::load(path)?;").is_empty()
        );
    }

    #[test]
    fn a_comment_naming_a_cloud_recognizer_is_not_a_finding() {
        assert!(rust_client_findings("// never post audio to deepgram").is_empty());
    }
}
