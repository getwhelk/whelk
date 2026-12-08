use std::time::Duration;

use whelk_core::discovery::{
    candidate_name, is_whelk_server_answer, port_probes, resolve, WHELK_SERVER_IDENTITY_PATH,
    WHELK_SERVER_PORT,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub name: String,
    pub base_url: String,
    pub kind: String,
}

const PATIENCE: Duration = Duration::from_millis(1500);

pub type Probe<'a> = &'a dyn Fn(&str) -> bool;
pub type Identity<'a> = &'a dyn Fn(&str) -> Option<String>;

pub fn sweep(host: &str, probe: Probe, identity: Identity) -> Vec<Candidate> {
    let mut found = Vec::new();
    let hub = format!("http://{host}:{WHELK_SERVER_PORT}");
    if identity(&format!("{hub}/{WHELK_SERVER_IDENTITY_PATH}")).is_some_and(is_whelk_server_answer)
    {
        found.push(Candidate {
            name: format!("Whelk Server ({host}:{WHELK_SERVER_PORT})"),
            base_url: hub,
            kind: crate::setup::KIND_WHELK_HUB.to_string(),
        });
    }
    for port in port_probes() {
        let base = format!("http://{host}:{}", port.port);

        if !probe(&format!("{base}/{}", port.models_path)) {
            continue;
        }

        let mut answered = Vec::new();
        if port.claimants.len() > 1 {
            for claimant in &port.claimants {
                let Some(path) = claimant.identity_path() else {
                    continue;
                };
                if probe(&format!("{base}/{path}")) {
                    answered.push(*claimant);
                }
            }
        }

        let Some(dialect) = resolve(&port.claimants, &answered) else {
            continue;
        };
        found.push(Candidate {
            name: candidate_name(dialect, host, port.port),
            base_url: base,
            kind: dialect.wire().to_string(),
        });
    }
    found
}

pub fn http_probe(url: &str) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(PATIENCE))
        .timeout_global(Some(PATIENCE))
        .build()
        .into();
    // Anything that answers HTTP is reachable: a server that 404s at its
    // root and serves /app is still there.
    agent.get(url).call().is_ok()
}

pub fn http_identity(url: &str) -> Option<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(PATIENCE))
        .timeout_global(Some(PATIENCE))
        .http_status_as_error(false)
        .build()
        .into();
    let mut answer = agent.get(url).call().ok()?;
    answer.body_mut().read_to_string().ok()
}

pub const THIS_MACHINE: &str = "127.0.0.1";

const LAN_PATIENCE: Duration = Duration::from_millis(700);

pub fn local_ipv4() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:80").ok()?;
    match socket.local_addr().ok()? {
        std::net::SocketAddr::V4(addr)
            if !addr.ip().is_loopback() && !addr.ip().is_unspecified() =>
        {
            Some(addr.ip().to_string())
        }
        _ => None,
    }
}

fn whelk_server_at(host: &str) -> Option<Candidate> {
    let hub = format!("http://{host}:{WHELK_SERVER_PORT}");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(LAN_PATIENCE))
        .timeout_global(Some(LAN_PATIENCE))
        .http_status_as_error(false)
        .build()
        .into();
    let body = agent
        .get(&format!("{hub}/{WHELK_SERVER_IDENTITY_PATH}"))
        .call()
        .ok()?
        .body_mut()
        .read_to_string()
        .ok()?;
    is_whelk_server_answer(body).then(|| Candidate {
        name: format!("Whelk Server ({host}:{WHELK_SERVER_PORT})"),
        base_url: hub,
        kind: crate::setup::KIND_WHELK_HUB.to_string(),
    })
}

pub fn sweep_lan() -> Vec<Candidate> {
    let Some(local) = local_ipv4() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for batch in whelk_core::discovery::subnet_hosts(local).chunks(32) {
        let handles: Vec<_> = batch
            .iter()
            .map(|host| {
                let host = host.clone();
                std::thread::spawn(move || whelk_server_at(&host))
            })
            .collect();
        for handle in handles {
            if let Ok(Some(candidate)) = handle.join() {
                found.push(candidate);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn recording(answers: &[&str]) -> (impl Fn(&str) -> bool, &'static RefCell<Vec<String>>) {
        let asked: &RefCell<Vec<String>> = Box::leak(Box::new(RefCell::new(Vec::new())));
        let owned: Vec<String> = answers.iter().map(|url| (*url).to_string()).collect();
        let probe = move |url: &str| {
            asked.borrow_mut().push(url.to_string());
            owned.iter().any(|known| known == url)
        };
        (probe, asked)
    }

    const DISCOVERY: &str = r#"{"whelk":"server","discovery":1}"#;

    fn identity_answering(body: Option<&'static str>) -> impl Fn(&str) -> Option<String> {
        move |_url: &str| body.map(str::to_string)
    }

    fn silent(_url: &str) -> Option<String> {
        None
    }

    #[test]
    fn a_whelk_server_is_found_by_its_discovery_record_and_offered_first() {
        let (probe, _) = recording(&["http://127.0.0.1:1234/v1/models"]);
        let found = sweep(THIS_MACHINE, &probe, &identity_answering(Some(DISCOVERY)));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].kind, crate::setup::KIND_WHELK_HUB);
        assert_eq!(found[0].base_url, "http://127.0.0.1:41235");
        assert_eq!(found[0].name, "Whelk Server (127.0.0.1:41235)");
        assert_eq!(found[1].kind, "lm_studio");
    }

    #[test]
    fn another_server_on_the_whelk_port_is_not_a_whelk_server() {
        let (probe, _) = recording(&[]);
        for answer in [
            Some("<html>nginx</html>"),
            Some(r#"{"error":"unauthorized"}"#),
        ] {
            assert!(
                sweep(THIS_MACHINE, &probe, &identity_answering(answer)).is_empty(),
                "{answer:?} was taken for a Whelk Server"
            );
        }
    }

    #[test]
    fn the_identity_route_is_the_well_known_one() {
        let asked: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let identity = |url: &str| {
            asked.borrow_mut().push(url.to_string());
            None
        };
        let (probe, _) = recording(&[]);
        sweep(THIS_MACHINE, &probe, &identity);
        assert_eq!(
            asked.borrow().as_slice(),
            ["http://127.0.0.1:41235/.well-known/whelk"]
        );
    }

    #[test]
    fn a_quiet_machine_offers_nothing() {
        let (probe, _) = recording(&[]);
        assert!(sweep(THIS_MACHINE, &probe, &silent).is_empty());
    }

    #[test]
    fn a_listening_server_is_offered() {
        let (probe, _) = recording(&["http://127.0.0.1:1234/v1/models"]);
        let found = sweep(THIS_MACHINE, &probe, &silent);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, "lm_studio");
        assert_eq!(found[0].base_url, "http://127.0.0.1:1234");
        assert_eq!(found[0].name, "LM Studio (127.0.0.1:1234)");
    }

    #[test]
    fn the_offered_url_is_a_base() {
        let (probe, _) = recording(&["http://127.0.0.1:3000/api/models"]);
        let found = sweep(THIS_MACHINE, &probe, &silent);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, "open_webui");
        assert!(
            !found[0].base_url.contains("/api"),
            "the API prefix reached the stored base URL: {}",
            found[0].base_url
        );
    }

    #[test]
    fn a_dead_port_is_asked_once() {
        let (probe, asked) = recording(&[]);
        sweep(THIS_MACHINE, &probe, &silent);
        let contested: Vec<String> = asked
            .borrow()
            .iter()
            .filter(|url| url.contains(":8080"))
            .cloned()
            .collect();
        assert_eq!(
            contested.len(),
            1,
            "8080 was asked more than once with nothing there: {contested:?}"
        );
        assert!(contested[0].ends_with("/models"));
    }

    #[test]
    fn llama_cpp_is_named_by_its_own_route() {
        let (probe, _) = recording(&[
            "http://127.0.0.1:8080/v1/models",
            "http://127.0.0.1:8080/props",
        ]);
        let found = sweep(THIS_MACHINE, &probe, &silent);
        let contested: Vec<&Candidate> = found
            .iter()
            .filter(|candidate| candidate.base_url.ends_with(":8080"))
            .collect();
        assert_eq!(contested.len(), 1, "one server, one candidate");
        assert_eq!(contested[0].kind, "llama_cpp");
    }

    #[test]
    fn silence_on_the_contested_port_names_mlx_lm() {
        let (probe, _) = recording(&["http://127.0.0.1:8080/v1/models"]);
        let found = sweep(THIS_MACHINE, &probe, &silent);
        let contested: Vec<&Candidate> = found
            .iter()
            .filter(|candidate| candidate.base_url.ends_with(":8080"))
            .collect();
        assert_eq!(contested.len(), 1);
        assert_eq!(contested[0].kind, "mlx_lm");
    }

    #[test]
    fn a_candidate_carries_the_flavor_its_url_does_not() {
        let (probe, _) = recording(&["http://127.0.0.1:3000/api/models"]);
        let found = sweep(THIS_MACHINE, &probe, &silent);
        assert_eq!(found.len(), 1);

        assert_eq!(found[0].base_url, "http://127.0.0.1:3000");
        assert_eq!(found[0].kind, "open_webui");
        assert_ne!(
            found[0].kind, "generic",
            "a caller storing this kind would post every turn to a path Open WebUI does not serve"
        );
    }

    #[test]
    fn a_named_host_is_swept_the_same_way() {
        let (probe, _) = recording(&["http://gpu-box:11434/v1/models"]);
        let found = sweep("gpu-box", &probe, &silent);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, "ollama");
        assert_eq!(found[0].name, "Ollama (gpu-box:11434)");
    }

    #[test]
    fn two_servers_are_two_candidates() {
        let (probe, _) = recording(&[
            "http://127.0.0.1:1234/v1/models",
            "http://127.0.0.1:11434/v1/models",
        ]);
        let found = sweep(THIS_MACHINE, &probe, &silent);
        assert_eq!(found.len(), 2);
        let kinds: Vec<&str> = found.iter().map(|found| found.kind.as_str()).collect();
        assert!(kinds.contains(&"lm_studio"));
        assert!(kinds.contains(&"ollama"));
    }

    #[test]
    fn the_default_host_is_this_machine() {
        assert_eq!(THIS_MACHINE, "127.0.0.1");
    }
}
