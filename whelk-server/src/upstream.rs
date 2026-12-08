use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exposure {
    Local,
    Cloud,
}

impl Exposure {
    pub fn wire(self) -> &'static str {
        match self {
            Exposure::Local => "local",
            Exposure::Cloud => "cloud",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "local" => Exposure::Local,
            _ => Exposure::Cloud,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Upstream {
    pub name: String,
    pub base_url: String,
    pub exposure: Exposure,
    pub api_key: Option<String>,
}

impl Upstream {
    pub fn is_tls(&self) -> bool {
        self.base_url.starts_with("https://")
    }

    pub fn default_port(&self) -> u16 {
        if self.is_tls() {
            443
        } else {
            80
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct UpstreamRegistry {
    upstreams: Vec<Upstream>,
}

impl UpstreamRegistry {
    pub fn from_env() -> Self {
        let names: Vec<String> = std::env::var("WHELK_UPSTREAMS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();

        let mut upstreams = Vec::new();
        for name in names {
            if name.eq_ignore_ascii_case(crate::route_table::VIRTUAL_PREFIX) {
                crate::log_warn!(
                    "upstream {name:?} is skipped: that name is reserved for the per-task virtual models (whelk/general, whelk/code, whelk/research). Give this upstream another name."
                );
                continue;
            }
            let key = name.to_ascii_uppercase().replace('-', "_");
            let Ok(base_url) = std::env::var(format!("WHELK_UPSTREAM_{key}_URL")) else {
                crate::log_warn!(
                    "upstream {name:?} is named in WHELK_UPSTREAMS but has no WHELK_UPSTREAM_{key}_URL, so it is skipped. Set that variable to the OpenAI-compatible base such as http://127.0.0.1:1234/v1."
                );
                continue;
            };
            let base_url = base_url.trim().trim_end_matches('/').to_string();
            if base_url.is_empty() {
                crate::log_warn!(
                    "upstream {name:?} has an empty WHELK_UPSTREAM_{key}_URL, so it is skipped."
                );
                continue;
            }
            let exposure = std::env::var(format!("WHELK_UPSTREAM_{key}_EXPOSURE"))
                .map(|raw| Exposure::parse(&raw))
                .unwrap_or_else(|_| default_exposure(&base_url));
            let api_key = std::env::var(format!("WHELK_UPSTREAM_{key}_KEY"))
                .ok()
                .map(|k| k.trim().to_string())
                .filter(|k| !k.is_empty());

            upstreams.push(Upstream {
                name,
                base_url,
                exposure,
                api_key,
            });
        }

        UpstreamRegistry { upstreams }
    }

    pub fn of(upstreams: Vec<Upstream>) -> Self {
        UpstreamRegistry { upstreams }
    }

    pub fn push(&mut self, upstream: Upstream) {
        self.upstreams.push(upstream);
    }

    pub fn is_empty(&self) -> bool {
        self.upstreams.is_empty()
    }

    pub fn secret_env_names() -> Vec<String> {
        std::env::var("WHELK_UPSTREAMS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|name| {
                format!(
                    "WHELK_UPSTREAM_{}_KEY",
                    name.to_ascii_uppercase().replace('-', "_")
                )
            })
            .collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Upstream> {
        self.upstreams.iter()
    }

    pub fn configured_window(name: &str) -> Option<usize> {
        let key = name.to_ascii_uppercase().replace('-', "_");
        std::env::var(format!("WHELK_UPSTREAM_{key}_CONTEXT"))
            .ok()?
            .trim()
            .parse()
            .ok()
    }

    pub fn by_name(&self, name: &str) -> Option<&Upstream> {
        self.upstreams.iter().find(|u| u.name == name)
    }

    pub fn name_for_endpoint(&self, endpoint: &str) -> Option<&str> {
        let endpoint = endpoint.trim_end_matches('/');
        self.upstreams
            .iter()
            .find(|u| u.base_url.trim_end_matches('/') == endpoint)
            .map(|u| u.name.as_str())
    }

    pub fn resolve<'a>(
        &'a self,
        model: &str,
        catalog: &BTreeMap<String, Vec<String>>,
    ) -> Option<(&'a Upstream, String)> {
        if let Some((name, rest)) = model.split_once('/') {
            if let Some(upstream) = self.by_name(name) {
                if !rest.is_empty() {
                    return Some((upstream, rest.to_string()));
                }
            }
        }

        for upstream in &self.upstreams {
            if let Some(models) = catalog.get(&upstream.name) {
                if models.iter().any(|m| m == model) {
                    return Some((upstream, model.to_string()));
                }
            }
        }

        self.upstreams
            .first()
            .map(|upstream| (upstream, model.to_string()))
    }
}

pub(crate) fn default_exposure(base_url: &str) -> Exposure {
    match whelk_core::exposure::endpoint_is_cloud(base_url.to_string()) {
        true => Exposure::Cloud,
        false => Exposure::Local,
    }
}

fn port_claimants(base_url: &str) -> Vec<whelk_core::discovery::LocalDialect> {
    base_url
        .parse::<hyper::Uri>()
        .ok()
        .and_then(|uri| uri.port_u16())
        .map(whelk_core::discovery::port_claimants)
        .unwrap_or_default()
}

pub fn fit_to_dialect(base_url: &str, body: &mut serde_json::Value) {
    let claimants = port_claimants(base_url);
    if claimants.is_empty() {
        return;
    }
    let usage_accepted = claimants
        .iter()
        .all(|dialect| whelk_core::engine_hints::sends_stream_options(dialect.wire()));
    if !usage_accepted {
        if let Some(fields) = body.as_object_mut() {
            fields.remove("stream_options");
        }
    }
    if let [dialect] = claimants.as_slice() {
        whelk_core::engine_hints::apply_request_extras(dialect.wire(), body);
    }
}

pub fn without_thinking(base_url: &str, body: &mut serde_json::Value) {
    let [dialect] = port_claimants(base_url)[..] else {
        return;
    };
    let Some(fields) = body.as_object_mut() else {
        return;
    };
    match dialect.wire() {
        "ollama" => fields.insert("think".into(), serde_json::json!(false)),
        "vllm" | "llama_cpp" | "mlx_lm" | "lm_studio" => fields.insert(
            "chat_template_kwargs".into(),
            serde_json::json!({ "enable_thinking": false }),
        ),
        _ => None,
    };
}

pub fn thinks_in_tool_rounds(setting: Option<&str>) -> bool {
    setting.is_some_and(|value| value.trim().eq_ignore_ascii_case("on"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_round_without_thinking_asks_each_engine_in_its_own_words() {
        let fitted = |url: &str| {
            let mut body = serde_json::json!({ "model": "qwen3" });
            without_thinking(url, &mut body);
            body
        };
        assert_eq!(fitted("http://127.0.0.1:11434/v1")["think"], false);
        let template = serde_json::json!({ "enable_thinking": false });
        assert_eq!(
            fitted("http://127.0.0.1:8000/v1")["chat_template_kwargs"],
            template
        );
        assert_eq!(
            fitted("http://127.0.0.1:1234/v1")["chat_template_kwargs"],
            template
        );
        assert_eq!(
            fitted("https://api.example.com/v1"),
            serde_json::json!({ "model": "qwen3" })
        );
        assert!(!thinks_in_tool_rounds(None));
        assert!(thinks_in_tool_rounds(Some("on")));
        assert!(thinks_in_tool_rounds(Some(" ON ")));
        assert!(!thinks_in_tool_rounds(Some(" OFF ")));
    }

    #[test]
    fn fitting_to_a_dialect_keeps_the_reasoning_effort_field() {
        let mut body = serde_json::json!({ "model": "gpt-oss", "reasoning_effort": "high" });
        fit_to_dialect("http://127.0.0.1:1234/v1", &mut body);
        assert_eq!(body["reasoning_effort"], "high");
    }

    fn upstream(name: &str, url: &str) -> Upstream {
        Upstream {
            name: name.to_string(),
            base_url: url.to_string(),
            exposure: Exposure::Local,
            api_key: None,
        }
    }

    fn registry(upstreams: Vec<Upstream>) -> UpstreamRegistry {
        UpstreamRegistry { upstreams }
    }

    #[test]
    fn an_endpoint_maps_back_to_its_upstream_name_ignoring_a_trailing_slash() {
        let reg = registry(vec![
            upstream("lmstudio", "http://127.0.0.1:1234/v1"),
            upstream("workstation", "http://workstation:8000/v1"),
        ]);
        assert_eq!(
            reg.name_for_endpoint("http://127.0.0.1:1234/v1"),
            Some("lmstudio")
        );
        assert_eq!(
            reg.name_for_endpoint("http://127.0.0.1:1234/v1/"),
            Some("lmstudio")
        );
        assert_eq!(
            reg.name_for_endpoint("http://workstation:8000/v1"),
            Some("workstation")
        );
        assert_eq!(reg.name_for_endpoint("http://elsewhere:9000/v1"), None);
    }

    fn fitted(url: &str) -> serde_json::Value {
        let mut body = serde_json::json!({
            "model": "qwen3",
            "stream": true,
            "stream_options": { "include_usage": true },
        });
        fit_to_dialect(url, &mut body);
        body
    }

    #[test]
    fn lm_studio_gets_the_usage_option_and_no_extra_field() {
        assert_eq!(
            fitted("http://127.0.0.1:1234/v1"),
            serde_json::json!({
                "model": "qwen3",
                "stream": true,
                "stream_options": { "include_usage": true },
            })
        );
    }

    #[test]
    fn vllm_gets_the_usage_option_and_no_extra_field() {
        assert_eq!(
            fitted("http://gpu-box:8000/v1"),
            serde_json::json!({
                "model": "qwen3",
                "stream": true,
                "stream_options": { "include_usage": true },
            })
        );
    }

    #[test]
    fn ollama_gets_no_usage_option_and_keeps_its_model_loaded() {
        assert_eq!(
            fitted("http://gpu-box:11434/v1"),
            serde_json::json!({ "model": "qwen3", "stream": true, "keep_alive": "30m" })
        );
    }

    #[test]
    fn llama_server_gets_no_usage_option() {
        assert_eq!(
            fitted("http://127.0.0.1:8080/v1"),
            serde_json::json!({ "model": "qwen3", "stream": true }),
            "8080 is also the mlx-lm port, so only the rule both engines share applies"
        );
    }

    #[test]
    fn an_upstream_on_an_unknown_port_keeps_the_standard_request() {
        for url in [
            "https://api.example.com/v1",
            "http://127.0.0.1:41235/v1",
            "not a url",
        ] {
            assert_eq!(
                fitted(url),
                serde_json::json!({
                    "model": "qwen3",
                    "stream": true,
                    "stream_options": { "include_usage": true },
                }),
                "{url}"
            );
        }
    }

    #[test]
    fn a_qualified_model_names_its_upstream() {
        let reg = registry(vec![
            upstream("lmstudio", "http://127.0.0.1:1234/v1"),
            upstream("workstation", "http://ws:8000/v1"),
        ]);
        let catalog = BTreeMap::new();
        let (up, model) = reg.resolve("workstation/qwen3", &catalog).unwrap();
        assert_eq!(up.name, "workstation");
        assert_eq!(model, "qwen3");
    }

    #[test]
    fn a_bare_model_containing_a_slash_is_not_read_as_a_qualifier() {
        let reg = registry(vec![upstream("lmstudio", "http://127.0.0.1:1234/v1")]);
        let mut catalog = BTreeMap::new();
        catalog.insert(
            "lmstudio".to_string(),
            vec!["meta-llama/Llama-3-8B".to_string()],
        );

        let (up, model) = reg.resolve("meta-llama/Llama-3-8B", &catalog).unwrap();
        assert_eq!(up.name, "lmstudio");
        assert_eq!(
            model, "meta-llama/Llama-3-8B",
            "the whole id is the model; nothing was stripped"
        );
    }

    #[test]
    fn a_bare_model_resolves_in_declaration_order() {
        let reg = registry(vec![
            upstream("first", "http://a:1/v1"),
            upstream("second", "http://b:1/v1"),
        ]);
        let mut catalog = BTreeMap::new();
        catalog.insert("second".to_string(), vec!["shared".to_string()]);
        catalog.insert("first".to_string(), vec!["shared".to_string()]);

        let (up, _) = reg.resolve("shared", &catalog).unwrap();
        assert_eq!(
            up.name, "first",
            "declaration order decides, not the map's iteration order"
        );
    }

    #[test]
    fn an_unlisted_model_still_reaches_the_first_upstream() {
        let reg = registry(vec![upstream("only", "http://a:1/v1")]);
        let (up, model) = reg.resolve("something-new", &BTreeMap::new()).unwrap();
        assert_eq!(up.name, "only");
        assert_eq!(model, "something-new");
    }

    #[test]
    fn a_lan_or_tailscale_host_is_local_and_a_public_one_is_cloud() {
        for url in [
            "http://studio.local:1234/v1",
            "http://lmstudio.lan:1234/v1",
            "http://100.101.102.103:1234/v1",
            "http://127.0.0.1:1234/v1",
        ] {
            assert_eq!(default_exposure(url), Exposure::Local, "{url}");
        }
        for url in [
            "https://api.openai.com/v1",
            "https://api.anthropic.com/v1",
            "http://100.200.0.1:1234/v1",
        ] {
            assert_eq!(default_exposure(url), Exposure::Cloud, "{url}");
        }
    }

    #[test]
    fn an_empty_registry_resolves_nothing() {
        assert!(registry(vec![]).resolve("any", &BTreeMap::new()).is_none());
    }

    #[test]
    fn a_private_address_defaults_to_local_and_anything_else_to_cloud() {
        assert_eq!(
            default_exposure("http://127.0.0.1:1234/v1"),
            Exposure::Local
        );
        assert_eq!(
            default_exposure("http://localhost:1234/v1"),
            Exposure::Local
        );
        assert_eq!(default_exposure("http://10.0.0.4:8000/v1"), Exposure::Local);
        assert_eq!(
            default_exposure("http://192.168.1.9:8000/v1"),
            Exposure::Local
        );
        assert_eq!(
            default_exposure("http://172.16.0.1:8000/v1"),
            Exposure::Local
        );

        assert_eq!(
            default_exposure("https://api.openai.com/v1"),
            Exposure::Cloud
        );
        assert_eq!(
            default_exposure("http://172.32.0.1:8000/v1"),
            Exposure::Cloud
        );
    }

    #[test]
    fn an_unreadable_exposure_reads_as_cloud() {
        assert_eq!(Exposure::parse("clod"), Exposure::Cloud);
        assert_eq!(Exposure::parse(""), Exposure::Cloud);
        assert_eq!(Exposure::parse(" LOCAL "), Exposure::Local);
    }

    #[test]
    fn the_scheme_decides_whether_an_upstream_is_dialed_over_tls() {
        assert!(upstream("cloud", "https://api.openai.com/v1").is_tls());
        assert!(!upstream("local", "http://127.0.0.1:1234/v1").is_tls());
    }
}

#[cfg(test)]
mod port_tests {
    use super::*;

    #[test]
    fn a_tls_upstream_defaults_to_443_and_a_plaintext_one_to_80() {
        let cloud = Upstream {
            name: "cloud".into(),
            base_url: "https://api.openai.com/v1".into(),
            exposure: Exposure::Cloud,
            api_key: None,
        };
        let local = Upstream {
            name: "local".into(),
            base_url: "http://127.0.0.1:1234/v1".into(),
            exposure: Exposure::Local,
            api_key: None,
        };
        assert_eq!(cloud.default_port(), 443);
        assert_eq!(local.default_port(), 80);
    }
}
