use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::operate::{give_back_to_owner, owning_home};

const BACKUP_SUFFIX: &str = ".whelk-backup";
const ABSENT: &str = "__WHELK_ABSENT__\n";

#[derive(Clone, Copy)]
enum Format {
    CodexToml,
    OpenCodeJson,
    ClaudeJson,
}

struct Agent {
    label: &'static str,
    parts: &'static [&'static str],
    format: Format,
}

const AGENTS: [Agent; 3] = [
    Agent {
        label: "Codex",
        parts: &[".codex", "config.toml"],
        format: Format::CodexToml,
    },
    Agent {
        label: "OpenCode",
        parts: &[".config", "opencode", "opencode.json"],
        format: Format::OpenCodeJson,
    },
    Agent {
        label: "Claude Code",
        parts: &[".claude", "settings.json"],
        format: Format::ClaudeJson,
    },
];

pub fn connect(base: &str, model: &str, token: Option<&str>) -> Result<(), String> {
    let home = home_dir()?;
    for line in apply_connect(&home, base, model, token)? {
        println!("{line}");
    }
    Ok(())
}

pub fn revert() -> Result<(), String> {
    let home = home_dir()?;
    for line in apply_revert(&home)? {
        println!("{line}");
    }
    Ok(())
}

fn home_dir() -> Result<PathBuf, String> {
    owning_home().map(PathBuf::from).ok_or_else(|| {
        "HOME is not set, so this command cannot find the agent config files.".to_string()
    })
}

fn path_for(home: &Path, agent: &Agent) -> PathBuf {
    let mut path = home.to_path_buf();
    for part in agent.parts {
        path.push(part);
    }
    path
}

fn backup_path(path: &Path) -> PathBuf {
    let mut raw = path.as_os_str().to_os_string();
    raw.push(BACKUP_SUFFIX);
    PathBuf::from(raw)
}

fn openai_base(base: &str) -> String {
    let root = base.trim_end_matches('/');
    let root = root
        .strip_suffix("/v1")
        .unwrap_or(root)
        .trim_end_matches('/');
    format!("{root}/v1")
}

/// The base Claude Code sends to. Claude Code appends `/v1/messages`, so it
/// gets the server root without the `/v1` the OpenAI agents want.
fn anthropic_base(base: &str) -> String {
    let root = base.trim_end_matches('/');
    root.strip_suffix("/v1")
        .unwrap_or(root)
        .trim_end_matches('/')
        .to_string()
}

fn apply_connect(
    home: &Path,
    base: &str,
    model: &str,
    token: Option<&str>,
) -> Result<Vec<String>, String> {
    let openai = openai_base(base);
    let anthropic = anthropic_base(base);
    let mut lines = Vec::new();
    for agent in &AGENTS {
        let path = path_for(home, agent);
        let backup = backup_path(&path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|why| format!("could not make {}: {why}", parent.display()))?;
            give_back_to_owner(parent);
        }
        let pristine = ensure_backup(&path, &backup)?;
        let next = match agent.format {
            Format::CodexToml => codex_toml(&pristine, &openai, model),
            Format::OpenCodeJson => opencode_json(&pristine, &openai, model, token)?,
            Format::ClaudeJson => claude_json(&pristine, &anthropic, model, token)?,
        };
        std::fs::write(&path, next)
            .map_err(|why| format!("could not write {}: {why}", path.display()))?;
        give_back_to_owner(&path);
        give_back_to_owner(&backup);
        lines.push(format!(
            "{}: wrote {}, and saved a backup at {}.",
            agent.label,
            path.display(),
            backup.display()
        ));
    }
    lines.push(format!(
        "Codex and OpenCode now send to {openai}, and Claude Code sends to {anthropic}. \
         Run `whelk server revert-agent` to restore the old settings."
    ));
    Ok(lines)
}

fn apply_revert(home: &Path) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    for agent in &AGENTS {
        let path = path_for(home, agent);
        let backup = backup_path(&path);
        if !backup.exists() {
            lines.push(format!(
                "{}: no backup is here, so nothing changed.",
                agent.label
            ));
            continue;
        }
        let saved = std::fs::read_to_string(&backup)
            .map_err(|why| format!("could not read {}: {why}", backup.display()))?;
        if saved == ABSENT {
            if path.exists() {
                std::fs::remove_file(&path)
                    .map_err(|why| format!("could not remove {}: {why}", path.display()))?;
            }
            lines.push(format!(
                "{}: removed {} to restore the state before connect.",
                agent.label,
                path.display()
            ));
        } else {
            std::fs::write(&path, &saved)
                .map_err(|why| format!("could not write {}: {why}", path.display()))?;
            give_back_to_owner(&path);
            lines.push(format!(
                "{}: restored {} from its backup.",
                agent.label,
                path.display()
            ));
        }
        std::fs::remove_file(&backup)
            .map_err(|why| format!("could not remove {}: {why}", backup.display()))?;
    }
    Ok(lines)
}

fn ensure_backup(path: &Path, backup: &Path) -> Result<String, String> {
    if !backup.exists() {
        if path.exists() {
            let bytes = std::fs::read_to_string(path)
                .map_err(|why| format!("could not read {}: {why}", path.display()))?;
            std::fs::write(backup, &bytes)
                .map_err(|why| format!("could not write {}: {why}", backup.display()))?;
        } else {
            std::fs::write(backup, ABSENT)
                .map_err(|why| format!("could not write {}: {why}", backup.display()))?;
        }
    }
    let saved = std::fs::read_to_string(backup)
        .map_err(|why| format!("could not read {}: {why}", backup.display()))?;
    if saved == ABSENT {
        Ok(String::new())
    } else {
        Ok(saved)
    }
}

fn parse_object(original: &str, file: &str) -> Result<Value, String> {
    if original.trim().is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let value: Value = serde_json::from_str(original)
        .map_err(|why| format!("{file} is not valid JSON, so it was left as it is: {why}"))?;
    if value.is_object() {
        Ok(value)
    } else {
        Err(format!("{file} must hold a JSON object."))
    }
}

fn opencode_json(
    original: &str,
    openai: &str,
    model: &str,
    token: Option<&str>,
) -> Result<String, String> {
    let mut value = parse_object(original, "~/.config/opencode/opencode.json")?;
    let object = value
        .as_object_mut()
        .expect("parse_object returns an object");
    object
        .entry("$schema")
        .or_insert_with(|| Value::String("https://opencode.ai/config.json".to_string()));
    let mut options = Map::new();
    options.insert("baseURL".to_string(), Value::String(openai.to_string()));
    if let Some(token) = token {
        options.insert("apiKey".to_string(), Value::String(token.to_string()));
    }
    let mut models = Map::new();
    models.insert(model.to_string(), Value::Object(Map::new()));
    let mut whelk = Map::new();
    whelk.insert(
        "npm".to_string(),
        Value::String("@ai-sdk/openai-compatible".to_string()),
    );
    whelk.insert(
        "name".to_string(),
        Value::String("Whelk Server".to_string()),
    );
    whelk.insert("options".to_string(), Value::Object(options));
    whelk.insert("models".to_string(), Value::Object(models));
    let provider = object
        .entry("provider")
        .or_insert_with(|| Value::Object(Map::new()));
    let provider = provider
        .as_object_mut()
        .ok_or("the provider field in opencode.json must be a JSON object.")?;
    provider.insert("whelk".to_string(), Value::Object(whelk));
    object.insert("model".to_string(), Value::String(format!("whelk/{model}")));
    let mut out = serde_json::to_string_pretty(&value)
        .map_err(|why| format!("could not serialize opencode.json: {why}"))?;
    out.push('\n');
    Ok(out)
}

fn claude_json(
    original: &str,
    anthropic: &str,
    model: &str,
    token: Option<&str>,
) -> Result<String, String> {
    let mut value = parse_object(original, "~/.claude/settings.json")?;
    let object = value
        .as_object_mut()
        .expect("parse_object returns an object");
    let env = object
        .entry("env")
        .or_insert_with(|| Value::Object(Map::new()));
    let env = env
        .as_object_mut()
        .ok_or("the env field in settings.json must be a JSON object.")?;
    env.insert(
        "ANTHROPIC_BASE_URL".to_string(),
        Value::String(anthropic.to_string()),
    );
    env.insert(
        "ANTHROPIC_MODEL".to_string(),
        Value::String(model.to_string()),
    );
    // Claude Code runs background turns against a small, fast model. Point it
    // at the same model, so it never tries to reach a model this server has no
    // route for.
    env.insert(
        "ANTHROPIC_SMALL_FAST_MODEL".to_string(),
        Value::String(model.to_string()),
    );
    match token {
        Some(token) => {
            env.insert(
                "ANTHROPIC_AUTH_TOKEN".to_string(),
                Value::String(token.to_string()),
            );
        }
        None => {
            env.remove("ANTHROPIC_AUTH_TOKEN");
        }
    }
    let mut out = serde_json::to_string_pretty(&value)
        .map_err(|why| format!("could not serialize settings.json: {why}"))?;
    out.push('\n');
    Ok(out)
}

fn codex_toml(original: &str, openai: &str, model: &str) -> String {
    let (preamble, rest) = split_top_level(original);
    let cleaned: Vec<&str> = preamble
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !(trimmed.starts_with("model =")
                || trimmed.starts_with("model=")
                || trimmed.starts_with("model_provider =")
                || trimmed.starts_with("model_provider="))
        })
        .collect();
    let rest = drop_provider_table(&rest);

    let mut out = String::new();
    out.push_str(&format!("model = \"{model}\"\n"));
    out.push_str("model_provider = \"whelk\"\n");
    let cleaned = cleaned.join("\n");
    let cleaned = cleaned.trim();
    if !cleaned.is_empty() {
        out.push('\n');
        out.push_str(cleaned);
        out.push('\n');
    }
    let rest = rest.trim();
    if !rest.is_empty() {
        out.push('\n');
        out.push_str(rest);
        out.push('\n');
    }
    out.push_str("\n[model_providers.whelk]\n");
    out.push_str("name = \"Whelk Server\"\n");
    out.push_str(&format!("base_url = \"{openai}\"\n"));
    out.push_str("wire_api = \"chat\"\n");
    out.push_str("env_key = \"WHELK_API_KEY\"\n");
    out
}

fn split_top_level(text: &str) -> (String, String) {
    let lines: Vec<&str> = text.lines().collect();
    match lines
        .iter()
        .position(|line| line.trim_start().starts_with('['))
    {
        Some(index) => (lines[..index].join("\n"), lines[index..].join("\n")),
        None => (text.to_string(), String::new()),
    }
}

fn drop_provider_table(text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut skipping = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            skipping = trimmed == "[model_providers.whelk]";
        }
        if !skipping {
            out.push(line);
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(tag: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "whelk-agent-{tag}-{}-{:p}",
            std::process::id(),
            &tag
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("a temp home");
        base
    }

    #[test]
    fn the_openai_base_always_ends_in_one_v1() {
        assert_eq!(
            openai_base("http://127.0.0.1:41235"),
            "http://127.0.0.1:41235/v1"
        );
        assert_eq!(
            openai_base("http://127.0.0.1:41235/"),
            "http://127.0.0.1:41235/v1"
        );
        assert_eq!(
            openai_base("http://127.0.0.1:41235/v1"),
            "http://127.0.0.1:41235/v1"
        );
    }

    #[test]
    fn codex_keeps_other_tables_and_drops_the_old_top_level_model() {
        let original =
            "model = \"gpt-5\"\nmodel_reasoning_effort = \"high\"\n\n[tools]\nweb_search = true\n";
        let out = codex_toml(original, "http://127.0.0.1:41235/v1", "qwen3");
        assert!(out.starts_with("model = \"qwen3\"\nmodel_provider = \"whelk\"\n"));
        assert_eq!(out.matches("model = ").count(), 1);
        assert!(out.contains("model_reasoning_effort = \"high\""));
        assert!(out.contains("[tools]\nweb_search = true"));
        assert!(out.contains("[model_providers.whelk]"));
        assert!(out.contains("base_url = \"http://127.0.0.1:41235/v1\""));
        assert!(out.contains("name = \"Whelk Server\""));
    }

    #[test]
    fn codex_replaces_an_old_whelk_provider_rather_than_stacking_it() {
        let once = codex_toml("", "http://127.0.0.1:41235/v1", "qwen3");
        let twice = codex_toml(&once, "http://127.0.0.1:41235/v1", "qwen3");
        assert_eq!(once.matches("[model_providers.whelk]").count(), 1);
        assert_eq!(twice.matches("[model_providers.whelk]").count(), 1);
    }

    #[test]
    fn opencode_refuses_a_file_that_is_not_json_rather_than_clobbering_it() {
        assert!(opencode_json("not json", "http://127.0.0.1:41235/v1", "qwen3", None).is_err());
    }

    #[test]
    fn connect_points_claude_code_at_the_server_and_keeps_other_settings() {
        let home = temp_home("claude-connected");
        let claude = home.join(".claude").join("settings.json");
        std::fs::create_dir_all(claude.parent().unwrap()).unwrap();
        std::fs::write(&claude, "{\"env\": {\"FOO\": \"bar\"}}").unwrap();

        apply_connect(
            &home,
            "http://127.0.0.1:41235",
            "local/qwen3",
            Some("secret"),
        )
        .unwrap();
        let value: Value =
            serde_json::from_str(&std::fs::read_to_string(&claude).unwrap()).unwrap();
        assert_eq!(value["env"]["ANTHROPIC_BASE_URL"], "http://127.0.0.1:41235");
        assert_eq!(value["env"]["ANTHROPIC_MODEL"], "local/qwen3");
        assert_eq!(value["env"]["ANTHROPIC_SMALL_FAST_MODEL"], "local/qwen3");
        assert_eq!(value["env"]["ANTHROPIC_AUTH_TOKEN"], "secret");
        assert_eq!(value["env"]["FOO"], "bar", "other settings are kept");
        assert!(backup_path(&claude).exists());

        apply_revert(&home).unwrap();
        assert_eq!(
            std::fs::read_to_string(&claude).unwrap(),
            "{\"env\": {\"FOO\": \"bar\"}}"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_anthropic_base_drops_the_v1_the_openai_agents_want() {
        assert_eq!(
            anthropic_base("http://127.0.0.1:41235/v1"),
            "http://127.0.0.1:41235"
        );
        assert_eq!(
            anthropic_base("http://127.0.0.1:41235/"),
            "http://127.0.0.1:41235"
        );
        assert_eq!(
            anthropic_base("http://127.0.0.1:41235"),
            "http://127.0.0.1:41235"
        );
    }

    #[test]
    fn claude_json_omits_a_missing_token() {
        let out = claude_json("", "http://127.0.0.1:41235", "local/qwen3", None).unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(value["env"]["ANTHROPIC_BASE_URL"], "http://127.0.0.1:41235");
        assert!(
            value["env"].get("ANTHROPIC_AUTH_TOKEN").is_none(),
            "no token means no auth token in the config"
        );
    }

    #[test]
    fn opencode_sets_the_provider_and_the_model() {
        let out = opencode_json("", "http://127.0.0.1:41235/v1", "qwen3", None).unwrap();
        let value: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(value["model"], "whelk/qwen3");
        assert_eq!(
            value["provider"]["whelk"]["options"]["baseURL"],
            "http://127.0.0.1:41235/v1"
        );
        assert_eq!(value["provider"]["whelk"]["name"], "Whelk Server");
        assert!(value["provider"]["whelk"]["models"]["qwen3"].is_object());
    }

    #[test]
    fn connect_then_revert_restores_an_existing_file_byte_for_byte() {
        let home = temp_home("roundtrip");
        let codex = path_for(&home, &AGENTS[0]);
        std::fs::create_dir_all(codex.parent().unwrap()).unwrap();
        let original = "model = \"gpt-5\"\n\n[tools]\nweb_search = true\n";
        std::fs::write(&codex, original).unwrap();

        apply_connect(&home, "http://127.0.0.1:41235", "qwen3", None).unwrap();
        let written = std::fs::read_to_string(&codex).unwrap();
        assert!(written.contains("model_provider = \"whelk\""));
        assert!(backup_path(&codex).exists());

        apply_revert(&home).unwrap();
        assert_eq!(std::fs::read_to_string(&codex).unwrap(), original);
        assert!(!backup_path(&codex).exists());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn connect_then_revert_removes_a_file_that_was_absent() {
        let home = temp_home("absent");
        let opencode = path_for(&home, &AGENTS[1]);

        apply_connect(&home, "http://127.0.0.1:41235/v1", "qwen3", None).unwrap();
        assert!(opencode.exists());
        assert!(backup_path(&opencode).exists());

        apply_revert(&home).unwrap();
        assert!(!opencode.exists());
        assert!(!backup_path(&opencode).exists());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_second_connect_is_the_same_as_the_first() {
        let home = temp_home("idempotent");
        let opencode = path_for(&home, &AGENTS[1]);
        std::fs::create_dir_all(opencode.parent().unwrap()).unwrap();
        std::fs::write(&opencode, "{\"theme\": \"dark\"}").unwrap();

        apply_connect(&home, "http://127.0.0.1:41235", "qwen3", None).unwrap();
        let first = std::fs::read_to_string(&opencode).unwrap();
        apply_connect(&home, "http://127.0.0.1:41235", "qwen3", None).unwrap();
        let second = std::fs::read_to_string(&opencode).unwrap();
        assert_eq!(first, second);

        apply_revert(&home).unwrap();
        assert_eq!(
            std::fs::read_to_string(&opencode).unwrap(),
            "{\"theme\": \"dark\"}"
        );
        let _ = std::fs::remove_dir_all(&home);
    }
}
