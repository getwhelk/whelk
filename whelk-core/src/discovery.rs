#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum LocalDialect {
    LmStudio,
    Ollama,
    MlxLm,
    Vllm,
    OpenWebUi,
    LlamaCpp,
}

#[uniffi::export]
pub fn dialect_wire(dialect: LocalDialect) -> String {
    dialect.wire().to_string()
}

#[uniffi::export]
pub fn dialect_identity_path(dialect: LocalDialect) -> Option<String> {
    dialect.identity_path().map(str::to_string)
}

impl LocalDialect {
    pub fn wire(self) -> &'static str {
        match self {
            LocalDialect::LmStudio => "lm_studio",
            LocalDialect::Ollama => "ollama",
            LocalDialect::MlxLm => "mlx_lm",
            LocalDialect::Vllm => "vllm",
            LocalDialect::OpenWebUi => "open_webui",
            LocalDialect::LlamaCpp => "llama_cpp",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            LocalDialect::LmStudio => "LM Studio",
            LocalDialect::Ollama => "Ollama",
            LocalDialect::MlxLm => "mlx-lm",
            LocalDialect::Vllm => "vLLM",
            LocalDialect::OpenWebUi => "Open WebUI",
            LocalDialect::LlamaCpp => "llama.cpp",
        }
    }

    pub fn api_prefix(self) -> &'static str {
        match self {
            LocalDialect::OpenWebUi => "api",
            _ => "v1",
        }
    }

    pub fn ports(self) -> &'static [u16] {
        match self {
            LocalDialect::LmStudio => &[1234],
            LocalDialect::Ollama => &[11434],
            LocalDialect::MlxLm => &[8081, 8080],
            LocalDialect::Vllm => &[8000],
            LocalDialect::OpenWebUi => &[3000],
            LocalDialect::LlamaCpp => &[8080],
        }
    }

    pub fn identity_path(self) -> Option<&'static str> {
        match self {
            LocalDialect::LlamaCpp => Some("props"),
            _ => None,
        }
    }

    pub fn all() -> &'static [LocalDialect] {
        &[
            LocalDialect::LmStudio,
            LocalDialect::Ollama,
            LocalDialect::MlxLm,
            LocalDialect::Vllm,
            LocalDialect::OpenWebUi,
            LocalDialect::LlamaCpp,
        ]
    }
}

pub const WHELK_SERVER_PORT: u16 = 41235;
pub const WHELK_SERVER_IDENTITY_PATH: &str = ".well-known/whelk";

#[uniffi::export]
pub fn whelk_server_port() -> u16 {
    WHELK_SERVER_PORT
}

#[uniffi::export]
pub fn whelk_server_identity_path() -> String {
    WHELK_SERVER_IDENTITY_PATH.to_string()
}

#[uniffi::export]
pub fn is_whelk_server_answer(body: String) -> bool {
    serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|value| {
            value
                .get("whelk")
                .and_then(|it| it.as_str())
                .map(str::to_string)
        })
        .is_some_and(|it| it == "server")
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PortProbe {
    pub port: u16,
    pub claimants: Vec<LocalDialect>,
    pub models_path: String,
}

#[uniffi::export]
pub fn port_probes() -> Vec<PortProbe> {
    let mut by_port: Vec<(u16, Vec<LocalDialect>)> = Vec::new();
    for dialect in LocalDialect::all() {
        for port in dialect.ports() {
            match by_port.iter_mut().find(|(known, _)| known == port) {
                Some((_, claimants)) => claimants.push(*dialect),
                None => by_port.push((*port, vec![*dialect])),
            }
        }
    }
    by_port.sort_by_key(|(port, _)| *port);
    by_port
        .into_iter()
        .map(|(port, claimants)| PortProbe {
            port,
            models_path: format!("{}/models", claimants[0].api_prefix()),
            claimants,
        })
        .collect()
}

pub fn port_claimants(port: u16) -> Vec<LocalDialect> {
    LocalDialect::all()
        .iter()
        .copied()
        .filter(|dialect| dialect.ports().contains(&port))
        .collect()
}

pub fn resolve(claimants: &[LocalDialect], answered: &[LocalDialect]) -> Option<LocalDialect> {
    let first = *claimants.first()?;
    if claimants.len() == 1 {
        return Some(first);
    }
    for claimant in claimants {
        if claimant.identity_path().is_some() && answered.contains(claimant) {
            return Some(*claimant);
        }
    }
    Some(
        claimants
            .iter()
            .copied()
            .find(|claimant| claimant.identity_path().is_none())
            .unwrap_or(first),
    )
}

#[uniffi::export]
pub fn resolve_local_dialect(
    claimants: Vec<LocalDialect>,
    answered: Vec<LocalDialect>,
) -> Option<LocalDialect> {
    resolve(&claimants, &answered)
}

#[uniffi::export]
pub fn candidate_name(dialect: LocalDialect, host: &str, port: u16) -> String {
    format!("{} ({}:{})", dialect.display_name(), host, port)
}

#[uniffi::export]
pub fn subnet_hosts(local_ip: String) -> Vec<String> {
    let Ok(ip) = local_ip.trim().parse::<std::net::Ipv4Addr>() else {
        return Vec::new();
    };
    let octets = ip.octets();
    if octets[0] == 127 {
        return Vec::new();
    }
    (1u16..=254)
        .map(|host| host as u8)
        .filter(|host| *host != octets[3])
        .map(|host| format!("{}.{}.{}.{}", octets[0], octets[1], octets[2], host))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whelk_server_has_a_port_no_model_server_claims() {
        assert!(
            port_probes().iter().all(|probe| probe.port != WHELK_SERVER_PORT),
            "a model server on the Whelk Server's port would be told apart by /app, but none claims it"
        );
        assert_eq!(whelk_server_port(), 41235);
        assert_eq!(whelk_server_identity_path(), ".well-known/whelk");
    }

    #[test]
    fn only_the_discovery_record_names_a_whelk_server() {
        assert!(is_whelk_server_answer(
            r#"{"whelk":"server","discovery":1,"auth":{"scheme":"bearer"}}"#.into()
        ));
        assert!(!is_whelk_server_answer(
            r#"{"error":"unauthorized"}"#.into()
        ));
        assert!(!is_whelk_server_answer("<html>a proxy page</html>".into()));
        assert!(!is_whelk_server_answer(String::new()));
    }

    #[test]
    fn a_port_is_probed_once() {
        let probes = port_probes();
        let mut ports: Vec<u16> = probes.iter().map(|probe| probe.port).collect();
        let count = ports.len();
        ports.sort_unstable();
        ports.dedup();
        assert_eq!(ports.len(), count, "a port appears twice in the probe set");
    }

    #[test]
    fn a_port_names_every_dialect_that_claims_it() {
        assert_eq!(port_claimants(11434), vec![LocalDialect::Ollama]);
        assert_eq!(port_claimants(1234), vec![LocalDialect::LmStudio]);
        assert_eq!(port_claimants(8081), vec![LocalDialect::MlxLm]);
        assert_eq!(
            port_claimants(8080),
            vec![LocalDialect::MlxLm, LocalDialect::LlamaCpp]
        );
        assert_eq!(port_claimants(443), vec![]);
    }

    #[test]
    fn eight_thousand_and_eighty_has_two_claimants() {
        let probes = port_probes();
        let contested = probes
            .iter()
            .find(|probe| probe.port == 8080)
            .expect("8080 is probed");
        assert_eq!(contested.claimants.len(), 2);
        assert!(contested.claimants.contains(&LocalDialect::MlxLm));
        assert!(contested.claimants.contains(&LocalDialect::LlamaCpp));
    }

    #[test]
    fn mlx_lm_is_found_on_both_its_ports() {
        let probes = port_probes();
        for port in [8080, 8081] {
            let probe = probes
                .iter()
                .find(|probe| probe.port == port)
                .unwrap_or_else(|| panic!("{port} is probed"));
            assert!(probe.claimants.contains(&LocalDialect::MlxLm));
        }
    }

    #[test]
    fn open_web_ui_is_probed_under_its_own_prefix() {
        let probes = port_probes();
        let open_web_ui = probes
            .iter()
            .find(|probe| probe.claimants.contains(&LocalDialect::OpenWebUi))
            .expect("Open WebUI is probed");
        assert_eq!(open_web_ui.models_path, "api/models");

        let lm_studio = probes
            .iter()
            .find(|probe| probe.claimants.contains(&LocalDialect::LmStudio))
            .expect("LM Studio is probed");
        assert_eq!(lm_studio.models_path, "v1/models");
    }

    #[test]
    fn a_contested_ports_claimants_share_a_prefix() {
        for probe in port_probes() {
            let prefixes: Vec<&str> = probe
                .claimants
                .iter()
                .map(|claimant| claimant.api_prefix())
                .collect();
            assert!(
                prefixes.windows(2).all(|pair| pair[0] == pair[1]),
                "port {} has claimants with different API prefixes: {:?}",
                probe.port,
                probe.claimants
            );
        }
    }

    #[test]
    fn an_uncontested_port_needs_no_question() {
        assert_eq!(
            resolve(&[LocalDialect::LmStudio], &[]),
            Some(LocalDialect::LmStudio)
        );
    }

    #[test]
    fn the_identity_route_decides_a_contested_port() {
        let claimants = [LocalDialect::MlxLm, LocalDialect::LlamaCpp];
        assert_eq!(
            resolve(&claimants, &[LocalDialect::LlamaCpp]),
            Some(LocalDialect::LlamaCpp)
        );
    }

    #[test]
    fn silence_names_the_flavor_with_no_route() {
        let claimants = [LocalDialect::LlamaCpp, LocalDialect::MlxLm];
        assert_eq!(resolve(&claimants, &[]), Some(LocalDialect::MlxLm));
    }

    #[test]
    fn an_answer_without_a_route_is_not_an_identity() {
        let claimants = [LocalDialect::MlxLm, LocalDialect::LlamaCpp];
        assert_eq!(
            resolve(&claimants, &claimants),
            Some(LocalDialect::LlamaCpp),
            "the flavor with an identity route wins when both are reported"
        );
    }

    #[test]
    fn nothing_claiming_a_port_names_nobody() {
        assert_eq!(resolve(&[], &[]), None);
    }

    #[test]
    fn unsloth_is_not_guessed_at() {
        assert!(
            !LocalDialect::all()
                .iter()
                .any(|dialect| dialect.wire() == "unsloth"),
            "Unsloth has no fixed port, so there is nothing to probe for"
        );
    }

    #[test]
    fn the_spellings_are_the_persisted_ones() {
        assert_eq!(LocalDialect::LmStudio.wire(), "lm_studio");
        assert_eq!(LocalDialect::MlxLm.wire(), "mlx_lm");
        assert_eq!(LocalDialect::OpenWebUi.wire(), "open_webui");
        assert_eq!(LocalDialect::LlamaCpp.wire(), "llama_cpp");
        assert_eq!(LocalDialect::Ollama.wire(), "ollama");
        assert_eq!(LocalDialect::Vllm.wire(), "vllm");
    }

    #[test]
    fn a_candidate_names_its_host_and_port() {
        assert_eq!(
            candidate_name(LocalDialect::Ollama, "127.0.0.1", 11434),
            "Ollama (127.0.0.1:11434)"
        );
    }

    #[test]
    fn a_subnet_sweep_skips_the_device_and_the_edges() {
        let hosts = subnet_hosts("192.168.1.42".into());
        assert_eq!(hosts.len(), 253);
        assert_eq!(hosts.first().unwrap(), "192.168.1.1");
        assert!(hosts.contains(&"192.168.1.254".to_string()));
        assert!(!hosts.contains(&"192.168.1.42".to_string()));
        assert!(!hosts.contains(&"192.168.1.0".to_string()));
        assert!(!hosts.contains(&"192.168.1.255".to_string()));
    }

    #[test]
    fn loopback_and_junk_sweep_nothing() {
        assert!(subnet_hosts("127.0.0.1".into()).is_empty());
        assert!(subnet_hosts("not-an-ip".into()).is_empty());
        assert!(subnet_hosts(String::new()).is_empty());
    }
}
