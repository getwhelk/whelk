use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(4);

fn models_url(base_url: &str) -> String {
    format!("{}/models", crate::address::chat_base(base_url))
}

pub fn fetch(base_url: &str, token: Option<&str>) -> Vec<String> {
    let url = models_url(base_url);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(PATIENCE))
        .timeout_global(Some(PATIENCE))
        .build()
        .into();
    let mut request = agent.get(&url);
    if let Some(token) = token.filter(|token| !token.is_empty()) {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let Ok(mut response) = request.call() else {
        return Vec::new();
    };
    if !response.status().is_success() {
        return Vec::new();
    }
    let Ok(body) = response.body_mut().read_to_string() else {
        return Vec::new();
    };
    parse(&body)
}

pub fn parse(body: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(data) = value.get("data").and_then(|data| data.as_array()) else {
        return Vec::new();
    };
    // A `whelk/<task>` route is a model to pick on a Whelk Server: choose it
    // and the server does the routing (RD-895).
    data.iter()
        .filter_map(|entry| entry.get("id").and_then(|id| id.as_str()))
        .filter(|id| !id.trim().is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whelk_route_is_a_model_to_pick() {
        let listed =
            parse(r#"{"data":[{"id":"whelk/code","whelk_exposure":"local"},{"id":"box/qwen3"}]}"#);
        assert_eq!(
            listed,
            vec!["whelk/code".to_string(), "box/qwen3".to_string()],
            "/model whelk/code hands the routing to the server (RD-895)"
        );
    }

    #[test]
    fn a_bare_address_is_asked_for_the_prefixed_listing() {
        assert_eq!(
            models_url("http://127.0.0.1:41235"),
            "http://127.0.0.1:41235/v1/models"
        );
        assert_eq!(
            models_url("http://127.0.0.1:1234"),
            "http://127.0.0.1:1234/v1/models"
        );
        assert_eq!(
            models_url("http://box:41235/"),
            "http://box:41235/v1/models"
        );
    }

    #[test]
    fn a_pasted_path_is_left_alone() {
        assert_eq!(
            models_url("http://box:1234/v1"),
            "http://box:1234/v1/models"
        );
        assert_eq!(
            models_url("http://box:11434/api"),
            "http://box:11434/api/models"
        );
    }

    #[test]
    fn the_documented_shape_yields_its_ids() {
        let body = r#"{"object":"list","data":[
            {"id":"qwen3-30b","object":"model"},
            {"id":"llama-3.3-70b","object":"model"}
        ]}"#;
        assert_eq!(parse(body), vec!["qwen3-30b", "llama-3.3-70b"]);
    }

    #[test]
    fn the_servers_order_is_kept() {
        let body = r#"{"data":[{"id":"zeta"},{"id":"alpha"},{"id":"mid"}]}"#;
        assert_eq!(parse(body), vec!["zeta", "alpha", "mid"]);
    }

    #[test]
    fn anything_else_is_no_list() {
        for body in [
            r#"{"error":{"message":"no"}}"#,
            r#"[{"id":"qwen3"}]"#,
            "<!doctype html><html></html>",
            "",
            "null",
        ] {
            assert!(parse(body).is_empty(), "parsed something from {body:?}");
        }
    }

    #[test]
    fn entries_without_a_usable_id_are_skipped() {
        let body = r#"{"data":[{"id":"good"},{"object":"model"},{"id":"  "},{"id":"also"}]}"#;
        assert_eq!(parse(body), vec!["good", "also"]);
    }
}
