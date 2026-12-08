use std::path::Path;

const FORBIDDEN: &[&str] = &[
    "prompt",
    "request_messages",
    "token",
    "api_key",
    "apikey",
    "secret",
    "password",
    "bearer",
    "arguments",
    "tool_result",
    ".text",
    "body",
    "content",
];

#[derive(Debug, PartialEq, Eq)]
pub struct Risk {
    pub expression: String,
    pub invocation: String,
}

pub fn content_risks(source: &str) -> Vec<Risk> {
    let mut risks = Vec::new();
    for invocation in invocations(source) {
        for expression in interpolations(&invocation) {
            let lowered = expression.to_ascii_lowercase();
            if lowered.ends_with(".len()") {
                continue;
            }
            if let Some(hit) = FORBIDDEN.iter().find(|f| lowered.contains(**f)) {
                risks.push(Risk {
                    expression: (*hit).to_string(),
                    invocation: invocation.clone(),
                });
            }
        }
    }
    risks
}

fn invocations(source: &str) -> Vec<String> {
    const MACROS: &[&str] = &["log_error!", "log_warn!", "log_info!", "log_debug!"];
    let mut found = Vec::new();
    for macro_name in MACROS {
        let mut from = 0;
        while let Some(at) = source[from..].find(macro_name) {
            let start = from + at;
            let open = start + macro_name.len();
            from = open;
            if !source[open..].starts_with('(') {
                continue;
            }
            let mut depth = 0usize;
            let mut end = None;
            for (offset, ch) in source[open..].char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(open + offset + 1);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(end) = end {
                found.push(source[start..end].to_string());
                from = end;
            }
        }
    }
    found
}

fn interpolations(invocation: &str) -> Vec<String> {
    let mut out = Vec::new();

    let bytes: Vec<char> = invocation.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '{' {
            if bytes.get(i + 1) == Some(&'{') {
                i += 2;
                continue;
            }
            if let Some(close) = bytes[i + 1..].iter().position(|c| *c == '}') {
                let inner: String = bytes[i + 1..i + 1 + close].iter().collect();
                let named = inner.split(':').next().unwrap_or("").trim().to_string();
                if !named.is_empty() {
                    out.push(named);
                }
                i = i + close + 2;
                continue;
            }
        }
        i += 1;
    }

    if let Some(quote) = invocation.find('"') {
        let mut escaped = false;
        let mut end = None;
        for (offset, ch) in invocation[quote + 1..].char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match ch {
                '\\' => escaped = true,
                '"' => {
                    end = Some(quote + 1 + offset);
                    break;
                }
                _ => {}
            }
        }
        if let Some(end) = end {
            let tail = invocation[end + 1..].trim_start_matches(',');
            let tail = tail.strip_suffix(')').unwrap_or(tail);
            for argument in tail.split(',') {
                let argument = argument.trim();
                if !argument.is_empty() {
                    out.push(argument.to_string());
                }
            }
        }
    }

    out
}

fn sources() -> Vec<(String, String)> {
    let mut files = Vec::new();
    collect(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src").as_path(),
        &mut files,
    );
    files
}

fn collect(dir: &Path, out: &mut Vec<(String, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            if let Ok(text) = std::fs::read_to_string(&path) {
                out.push((path.display().to_string(), text));
            }
        }
    }
}

#[test]
fn debug_redacts_content() {
    let mut findings = Vec::new();
    for (path, source) in sources() {
        for risk in content_risks(&source) {
            findings.push(format!(
                "{path}: a log line interpolates `{}`\n    {}",
                risk.expression,
                risk.invocation.replace('\n', " ")
            ));
        }
    }
    assert!(
        findings.is_empty(),
        "the log must carry shapes, not content. Log an id, a host, a size or a \
         status instead:\n{}",
        findings.join("\n")
    );
}

#[test]
fn the_check_catches_a_line_that_carries_content() {
    let inline = r#"crate::log_debug!("asked {}", session.system_prompt);"#;
    assert_eq!(content_risks(inline).len(), 1);

    let captured = r#"crate::log_debug!("sending {body} to the model");"#;
    assert!(!content_risks(captured).is_empty());

    let credential = r#"log_warn!("token {} rejected", config.token);"#;
    assert!(!content_risks(credential).is_empty());

    let nested = r#"log_debug!("{} tools", build_tools_json(&registry, prompt));"#;
    assert!(!content_risks(nested).is_empty());
}

#[test]
fn the_check_is_quiet_about_prose_and_about_shapes() {
    let prose =
        r#"log_warn!("using an insecure bearer token. Set WHELK_SERVER_TOKEN to a secret.");"#;
    assert!(content_risks(prose).is_empty());

    let shapes =
        r#"crate::log_debug!("turn start: session {}, model {}", session.id, session.model);"#;
    assert!(content_risks(shapes).is_empty());

    let size = r#"crate::log_debug!("request {} bytes", body.len());"#;
    assert!(content_risks(size).is_empty());

    let escaped = r#"log_info!("on http://{bind} (bearer auth on)");"#;
    assert!(content_risks(escaped).is_empty());
}
