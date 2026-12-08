use serde_json::{Map, Value};

pub const OLLAMA_KEEP_ALIVE: &str = "30m";

pub fn sends_stream_options(dialect: &str) -> bool {
    matches!(dialect, "lm_studio" | "vllm")
}

pub fn request_extras(dialect: &str) -> Map<String, Value> {
    let mut extras = Map::new();
    match dialect {
        "ollama" => {
            extras.insert(
                "keep_alive".to_string(),
                Value::String(OLLAMA_KEEP_ALIVE.to_string()),
            );
        }
        "llama_cpp" => {
            extras.insert("cache_prompt".to_string(), Value::Bool(true));
        }
        _ => {}
    }
    extras
}

pub fn apply_request_extras(dialect: &str, body: &mut Value) {
    let Some(object) = body.as_object_mut() else {
        return;
    };
    for (key, value) in request_extras(dialect) {
        object.entry(key).or_insert(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dialect_request_extras(dialect: String) -> String {
        Value::Object(request_extras(&dialect)).to_string()
    }

    #[test]
    fn ollama_keeps_the_model_loaded_between_turns() {
        assert_eq!(
            dialect_request_extras("ollama".into()),
            r#"{"keep_alive":"30m"}"#
        );
    }

    #[test]
    fn llama_cpp_reuses_the_cached_prompt() {
        assert_eq!(
            dialect_request_extras("llama_cpp".into()),
            r#"{"cache_prompt":true}"#
        );
    }

    #[test]
    fn every_other_dialect_gets_no_extra_field() {
        for dialect in [
            "lm_studio",
            "mlx_lm",
            "vllm",
            "open_webui",
            "unsloth",
            "generic",
            "",
        ] {
            assert_eq!(dialect_request_extras(dialect.into()), "{}", "{dialect}");
        }
    }

    #[test]
    fn only_lm_studio_and_vllm_are_asked_for_stream_usage() {
        for dialect in ["lm_studio", "vllm"] {
            assert!(sends_stream_options(dialect), "{dialect}");
        }
        for dialect in [
            "ollama",
            "mlx_lm",
            "llama_cpp",
            "open_webui",
            "unsloth",
            "generic",
            "",
        ] {
            assert!(!sends_stream_options(dialect), "{dialect}");
        }
    }

    #[test]
    fn an_extra_never_overwrites_a_field_the_body_already_sets() {
        let mut body = json!({ "model": "m", "keep_alive": "5m" });
        apply_request_extras("ollama", &mut body);
        assert_eq!(body, json!({ "model": "m", "keep_alive": "5m" }));

        let mut body = json!({ "model": "m" });
        apply_request_extras("ollama", &mut body);
        assert_eq!(body, json!({ "model": "m", "keep_alive": "30m" }));
    }
}
