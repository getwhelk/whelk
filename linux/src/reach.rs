use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reached {
    Hub {
        name: String,
        version: String,
        models: usize,
    },
    Server {
        models: usize,
    },
}

pub fn sentence(reached: &Reached) -> String {
    match reached {
        Reached::Hub {
            name,
            version,
            models,
        } => {
            let shown = if name == "whelk-hub" {
                "Whelk Server"
            } else {
                name.as_str()
            };
            let who = format!("Reached {shown} {version}").trim().to_string();
            if *models == 0 {
                who
            } else {
                format!("{who}. {models} models.")
            }
        }
        Reached::Server { models } => format!("Reached the server. {models} models."),
    }
}

pub fn unreadable(typed: &str, placeholder: &str) -> String {
    if typed.trim().is_empty() {
        format!("Enter the address first, like {placeholder}.")
    } else {
        format!("That address can't be read. It needs a host and a port, like {placeholder}.")
    }
}

pub fn no_answer() -> &'static str {
    "No answer. Check the address and that the server is running."
}

pub fn test_hub(base_url: &str, token: Option<&str>) -> Option<Reached> {
    let body = get(&format!("{}/app", base_url.trim_end_matches('/')), token)?;
    let value = serde_json::from_str::<serde_json::Value>(&body).ok()?;
    let name = value
        .get("name")
        .and_then(|name| name.as_str())
        .unwrap_or_default()
        .to_string();
    let version = value
        .get("version")
        .and_then(|version| version.as_str())
        .unwrap_or_default()
        .to_string();
    Some(Reached::Hub {
        name,
        version,
        models: crate::models::fetch(base_url, token).len(),
    })
}

pub fn test_server(base_url: &str, token: Option<&str>) -> Option<Reached> {
    let models = crate::models::fetch(base_url, token);
    if models.is_empty() {
        return None;
    }
    Some(Reached::Server {
        models: models.len(),
    })
}

fn get(url: &str, token: Option<&str>) -> Option<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(PATIENCE))
        .timeout_global(Some(PATIENCE))
        .build()
        .into();
    let mut request = agent.get(url);
    if let Some(token) = token.filter(|token| !token.is_empty()) {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    let mut response = request.call().ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.body_mut().read_to_string().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hub_that_routes_nowhere_still_reads_as_reached() {
        assert_eq!(
            sentence(&Reached::Hub {
                name: "whelk-hub".into(),
                version: "1.0.0".into(),
                models: 0,
            }),
            "Reached Whelk Server 1.0.0"
        );
        assert_eq!(
            sentence(&Reached::Hub {
                name: "whelk-hub".into(),
                version: "1.0.0".into(),
                models: 4,
            }),
            "Reached Whelk Server 1.0.0. 4 models."
        );
    }

    #[test]
    fn a_nameless_hub_gets_a_sentence_rather_than_a_gap() {
        assert_eq!(
            sentence(&Reached::Hub {
                name: String::new(),
                version: String::new(),
                models: 0,
            }),
            "Reached"
        );
    }

    #[test]
    fn a_server_reports_its_count() {
        assert_eq!(
            sentence(&Reached::Server { models: 12 }),
            "Reached the server. 12 models."
        );
    }

    #[test]
    fn an_empty_field_and_a_wrong_one_say_different_things() {
        assert_eq!(
            unreadable("   ", "mac-studio.local:41235"),
            "Enter the address first, like mac-studio.local:41235."
        );
        assert_eq!(
            unreadable("nonsense", "mac-studio.local:41235"),
            "That address can't be read. It needs a host and a port, like mac-studio.local:41235."
        );
    }
}
