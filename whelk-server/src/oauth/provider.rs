#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConfig {
    pub connector_id: String,
    pub authorize_url: String,
    pub token_url: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub scopes: Vec<String>,
    /// The string that joins the scopes in the authorize URL. It is a space for
    /// an RFC 6749 provider and a comma for Slack, which refuses space-joined
    /// scopes.
    pub scope_delimiter: String,
    pub revocation: Option<Revocation>,
    pub extra_authorize_params: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revocation {
    pub url: String,
    pub style: RevocationStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevocationStyle {
    Rfc7009,
    JsonBasicAuth,
}

impl ProviderConfig {
    pub fn from_parts(
        connector_id: &str,
        client_id: Option<String>,
        client_secret: Option<String>,
    ) -> Option<Self> {
        let endpoints = known_endpoints(connector_id)?;
        let client_id = client_id.filter(|s| !s.is_empty())?;
        let revocation = endpoints.revocation.map(|(url, style)| Revocation {
            url: url.replace("{client_id}", &client_id),
            style,
        });
        Some(ProviderConfig {
            connector_id: connector_id.to_string(),
            authorize_url: endpoints.authorize.to_string(),
            token_url: endpoints.token.to_string(),
            client_id,
            client_secret: client_secret.filter(|s| !s.is_empty()),
            scopes: endpoints.scopes.iter().map(|s| s.to_string()).collect(),
            scope_delimiter: endpoints.scope_delimiter.to_string(),
            revocation,
            extra_authorize_params: endpoints
                .extra_authorize_params
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        })
    }
}

pub fn is_known(connector_id: &str) -> bool {
    known_endpoints(connector_id).is_some()
}

const DEFAULT_CALLBACK_TIMEOUT_SECS: u64 = 300;

#[derive(Debug, Clone, Default)]
pub struct OAuthConfig {
    providers: std::collections::HashMap<String, (String, Option<String>)>,
    redirect_ports: std::collections::HashMap<String, u16>,
    callback_timeout: Option<std::time::Duration>,
}

pub fn secret_env_names() -> Vec<String> {
    let mut names = vec![
        "WHELK_SERVER_TOKEN".to_string(),
        "WHELK_DAEMON_TOKEN".to_string(),
        "WHELK_PUSH_RELAY_TOKEN".to_string(),
        "WHELK_GOOGLE_PICKER_API_KEY".to_string(),
        "WHELK_SERVER_BRAIN_TOKEN".to_string(),
        "WHELK_SERVER_CLOUDFLARE_TOKEN".to_string(),
    ];
    for connector_id in known_oauth_connectors() {
        names.push(format!(
            "WHELK_OAUTH_{}_CLIENT_SECRET",
            connector_id.to_uppercase()
        ));
    }
    names
}

impl OAuthConfig {
    pub fn from_env() -> Self {
        let mut config = Self::default();
        for connector_id in known_oauth_connectors() {
            let upper = connector_id.to_uppercase();
            let Ok(client_id) = std::env::var(format!("WHELK_OAUTH_{upper}_CLIENT_ID")) else {
                continue;
            };
            let client_secret = std::env::var(format!("WHELK_OAUTH_{upper}_CLIENT_SECRET")).ok();
            config
                .providers
                .insert(connector_id.to_string(), (client_id, client_secret));
        }
        config
    }

    pub fn provider(&self, connector_id: &str) -> Option<ProviderConfig> {
        let (client_id, client_secret) = self.providers.get(connector_id)?;
        ProviderConfig::from_parts(connector_id, Some(client_id.clone()), client_secret.clone())
    }

    pub fn callback_timeout(&self) -> std::time::Duration {
        self.callback_timeout.unwrap_or_else(|| {
            let secs = std::env::var("WHELK_OAUTH_CALLBACK_TIMEOUT_SECS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(DEFAULT_CALLBACK_TIMEOUT_SECS);
            std::time::Duration::from_secs(secs)
        })
    }

    pub fn redirect_port(&self, connector_id: &str) -> Option<u16> {
        if let Some(port) = self.redirect_ports.get(connector_id) {
            return Some(*port);
        }
        std::env::var(format!(
            "WHELK_OAUTH_{}_REDIRECT_PORT",
            connector_id.to_uppercase()
        ))
        .ok()
        .and_then(|s| s.parse().ok())
    }

    pub fn with_provider(
        mut self,
        connector_id: impl Into<String>,
        client_id: impl Into<String>,
        client_secret: Option<String>,
    ) -> Self {
        self.providers
            .insert(connector_id.into(), (client_id.into(), client_secret));
        self
    }

    pub fn with_callback_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.callback_timeout = Some(timeout);
        self
    }

    pub fn with_redirect_port(mut self, connector_id: impl Into<String>, port: u16) -> Self {
        self.redirect_ports.insert(connector_id.into(), port);
        self
    }
}

#[derive(Clone, Copy)]
struct Endpoints {
    authorize: &'static str,
    token: &'static str,
    scopes: &'static [&'static str],
    scope_delimiter: &'static str,
    revocation: Option<(&'static str, RevocationStyle)>,
    extra_authorize_params: &'static [(&'static str, &'static str)],
}

const PROVIDERS: &[(&str, Endpoints)] = &[
    (
        "notion",
        Endpoints {
            authorize: "https://api.notion.com/v1/oauth/authorize",
            token: "https://api.notion.com/v1/oauth/token",
            scopes: &["read_content"],
            scope_delimiter: " ",
            revocation: Some((
                "https://api.notion.com/v1/oauth/revoke",
                RevocationStyle::JsonBasicAuth,
            )),
            extra_authorize_params: &[],
        },
    ),
    (
        "slack",
        Endpoints {
            authorize: "https://slack.com/oauth/v2/authorize",
            token: "https://slack.com/api/oauth.v2.access",
            scopes: &[
                "channels:read",
                "groups:read",
                "channels:history",
                "groups:history",
                "chat:write",
            ],
            scope_delimiter: ",",
            revocation: None,
            extra_authorize_params: &[],
        },
    ),
    (
        "teams",
        Endpoints {
            authorize: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scopes: &[
                "offline_access",
                "User.Read",
                "Team.ReadBasic.All",
                "Channel.ReadBasic.All",
                "ChannelMessage.Read.All",
                "ChannelMessage.Send",
                "Chat.ReadWrite",
            ],
            scope_delimiter: " ",
            revocation: None,
            extra_authorize_params: &[],
        },
    ),
    (
        "outlook",
        Endpoints {
            authorize: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scopes: &[
                "offline_access",
                "User.Read",
                "Mail.Read",
                "Mail.Send",
                "Calendars.ReadWrite",
            ],
            scope_delimiter: " ",
            revocation: None,
            extra_authorize_params: &[],
        },
    ),
    (
        "sharepoint",
        Endpoints {
            authorize: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scopes: &[
                "offline_access",
                "User.Read",
                "Sites.Read.All",
                "Files.Read.All",
            ],
            scope_delimiter: " ",
            revocation: None,
            extra_authorize_params: &[],
        },
    ),
    (
        "google_drive",
        Endpoints {
            authorize: "https://accounts.google.com/o/oauth2/v2/auth",
            token: "https://oauth2.googleapis.com/token",
            scopes: &["https://www.googleapis.com/auth/drive.file"],
            scope_delimiter: " ",
            revocation: Some((
                "https://oauth2.googleapis.com/revoke",
                RevocationStyle::Rfc7009,
            )),
            extra_authorize_params: &[],
        },
    ),
    (
        "google_workspace",
        Endpoints {
            authorize: "https://accounts.google.com/o/oauth2/v2/auth",
            token: "https://oauth2.googleapis.com/token",
            scopes: &[
                "https://www.googleapis.com/auth/gmail.readonly",
                "https://www.googleapis.com/auth/gmail.send",
                "https://www.googleapis.com/auth/calendar.readonly",
                "https://www.googleapis.com/auth/calendar.events",
                "https://www.googleapis.com/auth/documents.readonly",
            ],
            scope_delimiter: " ",
            revocation: Some((
                "https://oauth2.googleapis.com/revoke",
                RevocationStyle::Rfc7009,
            )),
            extra_authorize_params: &[("access_type", "offline"), ("prompt", "consent")],
        },
    ),
];

pub fn known_oauth_connectors() -> impl Iterator<Item = &'static str> {
    PROVIDERS.iter().map(|(id, _)| *id)
}

fn known_endpoints(connector_id: &str) -> Option<Endpoints> {
    PROVIDERS
        .iter()
        .find(|(id, _)| *id == connector_id)
        .map(|(_, endpoints)| *endpoints)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock::LockRecover;

    #[test]
    fn oauth_config_override_beats_env_and_carries_timeout() {
        let cfg = OAuthConfig::from_env()
            .with_provider("notion", "cid-override", Some("sec".into()))
            .with_callback_timeout(std::time::Duration::from_secs(7));
        let provider = cfg
            .provider("notion")
            .expect("override resolves a provider");
        assert_eq!(provider.client_id, "cid-override");
        assert_eq!(provider.client_secret.as_deref(), Some("sec"));
        assert_eq!(cfg.callback_timeout(), std::time::Duration::from_secs(7));
        assert!(cfg.provider("local_files").is_none());
    }

    #[test]
    fn google_drive_asks_only_for_the_narrow_per_file_scope() {
        let cfg = ProviderConfig::from_parts("google_drive", Some("cid".into()), None)
            .expect("configured");
        assert_eq!(
            cfg.scopes,
            vec!["https://www.googleapis.com/auth/drive.file".to_string()]
        );
    }

    #[test]
    fn google_drive_revokes_per_rfc_7009() {
        let cfg = ProviderConfig::from_parts("google_drive", Some("cid".into()), None).unwrap();
        let revocation = cfg.revocation.expect("Drive publishes a revoke endpoint");
        assert_eq!(revocation.style, RevocationStyle::Rfc7009);
    }

    #[test]
    fn unknown_connector_has_no_provider() {
        assert!(ProviderConfig::from_parts("local_files", Some("x".into()), None).is_none());
    }

    #[test]
    fn a_known_provider_needs_a_non_empty_client_id() {
        assert!(ProviderConfig::from_parts("notion", None, None).is_none());
        assert!(ProviderConfig::from_parts("notion", Some(String::new()), None).is_none());
    }

    #[test]
    fn assembles_a_known_provider_with_credentials() {
        let cfg =
            ProviderConfig::from_parts("notion", Some("cid-123".into()), Some("sec-456".into()))
                .expect("configured");
        assert_eq!(cfg.client_id, "cid-123");
        assert_eq!(cfg.client_secret.as_deref(), Some("sec-456"));
        assert!(cfg.authorize_url.starts_with("https://api.notion.com"));
        assert_eq!(cfg.token_url, "https://api.notion.com/v1/oauth/token");
        assert_eq!(cfg.scopes, vec!["read_content".to_string()]);
        let no_secret =
            ProviderConfig::from_parts("notion", Some("cid".into()), Some(String::new())).unwrap();
        assert_eq!(no_secret.client_secret, None);
    }

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_captured_provider_survives_its_variables_being_removed() {
        let _guard = ENV_LOCK.lock_recover();
        std::env::set_var("WHELK_OAUTH_NOTION_CLIENT_ID", "captured-id");
        std::env::set_var("WHELK_OAUTH_NOTION_CLIENT_SECRET", "captured-secret");

        let config = OAuthConfig::from_env();

        std::env::remove_var("WHELK_OAUTH_NOTION_CLIENT_ID");
        std::env::remove_var("WHELK_OAUTH_NOTION_CLIENT_SECRET");

        let provider = config
            .provider("notion")
            .expect("a captured provider must resolve after the environment is scrubbed");
        assert_eq!(provider.client_id, "captured-id");
        assert_eq!(provider.client_secret.as_deref(), Some("captured-secret"));
    }

    #[test]
    fn an_uncaptured_provider_is_not_read_from_the_environment() {
        let _guard = ENV_LOCK.lock_recover();
        std::env::remove_var("WHELK_OAUTH_GOOGLE_DRIVE_CLIENT_ID");
        let config = OAuthConfig::from_env();
        std::env::set_var("WHELK_OAUTH_GOOGLE_DRIVE_CLIENT_ID", "set-after-capture");

        let resolved = config.provider("google_drive");

        std::env::remove_var("WHELK_OAUTH_GOOGLE_DRIVE_CLIENT_ID");
        assert!(
            resolved.is_none(),
            "provider() must answer from what was captured, never from the environment"
        );
    }

    #[test]
    fn every_known_provider_secret_is_scrubbed() {
        let names = secret_env_names();
        let mut seen = 0;
        for connector_id in known_oauth_connectors() {
            seen += 1;
            assert!(
                is_known(connector_id),
                "{connector_id} is listed but has no known endpoints"
            );
            let expected = format!("WHELK_OAUTH_{}_CLIENT_SECRET", connector_id.to_uppercase());
            assert!(
                names.contains(&expected),
                "{expected} is not scrubbed, so it stays readable through the sandbox"
            );
        }
        // Notion and Google Drive; GitHub signs in with gh and has no OAuth client.
        assert!(seen >= 2, "the provider table lost entries");
    }

    #[test]
    fn the_named_secrets_are_scrubbed() {
        let names = secret_env_names();
        for expected in [
            "WHELK_SERVER_TOKEN",
            "WHELK_DAEMON_TOKEN",
            "WHELK_PUSH_RELAY_TOKEN",
            "WHELK_GOOGLE_PICKER_API_KEY",
            "WHELK_SERVER_CLOUDFLARE_TOKEN",
        ] {
            assert!(
                names.contains(&expected.to_string()),
                "{expected} is not scrubbed"
            );
        }
    }
}
