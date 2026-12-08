use crate::lock::LockRecover;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickedFile {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "mimeType", skip_serializing_if = "String::is_empty")]
    pub mime_type: String,
    #[serde(default)]
    pub picked_at: i64,
}

#[derive(Clone)]
pub struct PickedFileStore {
    path: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl PickedFileStore {
    pub fn from_env() -> Self {
        let path = std::env::var("WHELK_PICKED_FILES_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_path);
        PickedFileStore {
            path,
            lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn with_path(path: impl Into<PathBuf>) -> Self {
        PickedFileStore {
            path: path.into(),
            lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn list(&self, connector_id: &str) -> Result<Vec<PickedFile>, PickerError> {
        let mut files = self.load()?.remove(connector_id).unwrap_or_default();
        files.sort_by_key(|f| std::cmp::Reverse(f.picked_at));
        Ok(files)
    }

    pub fn record(
        &self,
        connector_id: &str,
        files: &[PickedFile],
        now: i64,
    ) -> Result<usize, PickerError> {
        let _guard = self.lock.lock_recover();
        let mut all = self.load()?;
        let entry = all.entry(connector_id.to_string()).or_default();
        let mut stored = 0;
        for file in files {
            if file.id.trim().is_empty() {
                continue;
            }
            let mut file = file.clone();
            file.picked_at = now;
            match entry.iter_mut().find(|existing| existing.id == file.id) {
                Some(existing) => *existing = file,
                None => entry.push(file),
            }
            stored += 1;
        }
        self.save(&all)?;
        Ok(stored)
    }

    pub fn forget(&self, connector_id: &str, file_id: &str) -> Result<(), PickerError> {
        let _guard = self.lock.lock_recover();
        let mut all = self.load()?;
        if let Some(entry) = all.get_mut(connector_id) {
            entry.retain(|f| f.id != file_id);
        }
        self.save(&all)
    }

    fn load(&self) -> Result<std::collections::BTreeMap<String, Vec<PickedFile>>, PickerError> {
        match std::fs::read_to_string(&self.path) {
            Ok(body) if body.trim().is_empty() => Ok(Default::default()),
            Ok(body) => {
                serde_json::from_str(&body).map_err(|e| PickerError(format!("read picks: {e}")))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
            Err(e) => Err(PickerError(format!("open picks: {e}"))),
        }
    }

    fn save(
        &self,
        all: &std::collections::BTreeMap<String, Vec<PickedFile>>,
    ) -> Result<(), PickerError> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| PickerError(format!("create dir: {e}")))?;
        }
        let body = serde_json::to_string_pretty(all).map_err(|e| PickerError(e.to_string()))?;
        crate::licensing::write_private(&self.path, &body)
            .map_err(|e| PickerError(format!("write picks: {e}")))?;
        Ok(())
    }
}

fn default_path() -> PathBuf {
    let base = std::env::var("HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(".whelk").join("picked-files.json")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerConfig {
    pub api_key: String,
    pub app_id: String,
}

impl PickerConfig {
    pub fn from_env() -> Option<Self> {
        Self::from_parts(
            std::env::var("WHELK_GOOGLE_PICKER_API_KEY").ok(),
            std::env::var("WHELK_GOOGLE_PICKER_APP_ID").ok(),
        )
    }

    pub fn from_parts(api_key: Option<String>, app_id: Option<String>) -> Option<Self> {
        let api_key = api_key.filter(|s| !s.trim().is_empty())?;
        let app_id = app_id.filter(|s| !s.trim().is_empty())?;
        Some(PickerConfig { api_key, app_id })
    }
}

#[derive(Debug, Clone)]
pub struct PickTicket {
    pub token: String,
    pub connector_id: String,
    pub expires_at: i64,
    pub purpose: TicketPurpose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TicketPurpose {
    Pick,
    Auth,
}

pub const TICKET_TTL_SECONDS: i64 = 10 * 60;

#[derive(Clone, Default)]
pub struct TicketStore {
    tickets: Arc<Mutex<Vec<PickTicket>>>,
}

impl TicketStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn issue(
        &self,
        connector_id: &str,
        token: String,
        now: i64,
        purpose: TicketPurpose,
    ) -> PickTicket {
        let ticket = PickTicket {
            token,
            connector_id: connector_id.to_string(),
            expires_at: now + TICKET_TTL_SECONDS,
            purpose,
        };
        let mut tickets = self.tickets.lock_recover();
        tickets.retain(|t| t.expires_at > now);
        tickets.push(ticket.clone());
        drop(tickets);
        ticket
    }

    pub fn redeem(
        &self,
        token: &str,
        connector_id: &str,
        now: i64,
        purpose: TicketPurpose,
    ) -> bool {
        let mut tickets = self.tickets.lock_recover();
        tickets.retain(|t| t.expires_at > now);
        let Some(index) = tickets.iter().position(|t| {
            t.connector_id == connector_id
                && t.purpose == purpose
                && constant_time_eq(&t.token, token)
        }) else {
            return false;
        };
        tickets.remove(index);
        true
    }
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn picker_page(
    connector_id: &str,
    access_token: &str,
    config: &PickerConfig,
    client_id: &str,
    post_token: &str,
) -> String {
    let api_key = escape_js(&config.api_key);
    let app_id = escape_js(&config.app_id);
    let access_token = escape_js(access_token);
    let client_id = escape_js(client_id);
    let post_token = escape_js(post_token);
    let connector = escape_js(connector_id);
    format!(
        r#"<!doctype html><meta charset=utf-8>
<title>Choose Drive files</title>
<body style="font-family:-apple-system,sans-serif;max-width:34rem;margin:4rem auto">
<h1>Choose Drive files</h1>
<p id=status>The Google Picker opens.</p>
<p style="color:#5F5D59;font-size:.9em">Whelk reaches only the files you choose here. It never asks Google for your whole Drive.</p>
<script src="https://apis.google.com/js/api.js" referrerpolicy="no-referrer" async defer onload="gapiReady()"></script>
<script>
const STATUS = document.getElementById('status');
function gapiReady() {{ gapi.load('picker', build); }}
function build() {{
  const view = new google.picker.DocsView(google.picker.ViewId.DOCS)
    .setIncludeFolders(true)
    .setSelectFolderEnabled(false);
  new google.picker.PickerBuilder()
    .setAppId('{app_id}')
    .setOAuthToken('{access_token}')
    .setDeveloperKey('{api_key}')
    .setTitle('Choose files to share with Whelk')
    .addView(view)
    .enableFeature(google.picker.Feature.MULTISELECT_ENABLED)
    .setCallback(onPick)
    .build()
    .setVisible(true);
  STATUS.textContent = 'Choose the files Whelk may read when the Drive connector works. The connector is off now.';
}}
function onPick(data) {{
  if (data.action !== google.picker.Action.PICKED) {{
    if (data.action === google.picker.Action.CANCEL) STATUS.textContent = 'Nothing chosen.';
    return;
  }}
  const files = data.docs.map(d => ({{ id: d.id, name: d.name, mimeType: d.mimeType }}));
  fetch('/connectors/{connector}/picked', {{
    method: 'POST',
    headers: {{ 'Content-Type': 'application/json', 'Authorization': 'Bearer {post_token}' }},
    body: JSON.stringify({{ files }})
  }}).then(r => {{
    STATUS.textContent = r.ok
      ? files.length + ' file(s) recorded. The Drive connector is off now, so Whelk reads none of them. You can close this page.'
      : 'Google shared the files, but Whelk Server could not record them.';
  }}).catch(() => {{
    STATUS.textContent = 'Google shared the files, but Whelk Server could not be reached to record them.';
  }});
}}
// The client id is unused by the Picker itself; it is written here so an
// operator debugging a mismatched project can see which client the token
// belongs to without reading the server's environment.
const WHELK_OAUTH_CLIENT_ID = '{client_id}';
</script>
</body>"#
    )
}

fn escape_js(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '<' => out.push_str("\\u003C"),
            '>' => out.push_str("\\u003E"),
            _ => out.push(ch),
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerError(pub String);

impl std::fmt::Display for PickerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for PickerError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> PickedFileStore {
        let path = std::env::temp_dir().join(format!("whelk-picks-{name}.json"));
        let _ = std::fs::remove_file(&path);
        PickedFileStore::with_path(path)
    }

    fn file(id: &str, name: &str) -> PickedFile {
        PickedFile {
            id: id.into(),
            name: name.into(),
            mime_type: "application/pdf".into(),
            picked_at: 0,
        }
    }

    #[test]
    fn picks_round_trip_and_list_newest_first() {
        let store = temp_store("round-trip");
        store
            .record("google_drive", &[file("a", "Alpha")], 100)
            .unwrap();
        store
            .record("google_drive", &[file("b", "Beta")], 200)
            .unwrap();

        let listed = store.list("google_drive").unwrap();
        assert_eq!(
            listed.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            vec!["Beta", "Alpha"]
        );
        assert_eq!(listed[0].picked_at, 200);
    }

    #[test]
    fn picking_the_same_file_again_updates_rather_than_duplicates() {
        let store = temp_store("dedupe");
        store
            .record("google_drive", &[file("a", "Alpha")], 100)
            .unwrap();
        store
            .record("google_drive", &[file("a", "Alpha renamed")], 300)
            .unwrap();

        let listed = store.list("google_drive").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "Alpha renamed");
        assert_eq!(listed[0].picked_at, 300);
    }

    #[test]
    fn connectors_keep_separate_records() {
        let store = temp_store("per-connector");
        store
            .record("google_drive", &[file("a", "Alpha")], 100)
            .unwrap();
        store.record("notion", &[file("n", "Note")], 100).unwrap();

        assert_eq!(store.list("google_drive").unwrap().len(), 1);
        assert_eq!(store.list("notion").unwrap()[0].name, "Note");
        assert!(store.list("github").unwrap().is_empty());
    }

    #[test]
    fn forgetting_removes_exactly_one_file() {
        let store = temp_store("forget");
        store
            .record(
                "google_drive",
                &[file("a", "Alpha"), file("b", "Beta")],
                100,
            )
            .unwrap();
        store.forget("google_drive", "a").unwrap();

        let listed = store.list("google_drive").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "b");
    }

    #[test]
    fn a_missing_store_is_empty_rather_than_an_error() {
        let store = PickedFileStore::with_path(
            std::env::temp_dir().join("whelk-picks-does-not-exist.json"),
        );
        let _ = std::fs::remove_file(std::env::temp_dir().join("whelk-picks-does-not-exist.json"));
        assert!(store.list("google_drive").unwrap().is_empty());
    }

    #[test]
    fn a_file_with_no_id_is_skipped_and_not_counted() {
        let store = temp_store("no-id");
        let stored = store
            .record(
                "google_drive",
                &[file("", "Nameless"), file("b", "Beta")],
                100,
            )
            .unwrap();
        assert_eq!(store.list("google_drive").unwrap().len(), 1);
        assert_eq!(stored, 1);
    }

    #[test]
    fn a_ticket_is_good_once_for_one_connector() {
        let tickets = TicketStore::new();
        let ticket = tickets.issue("google_drive", "tok".into(), 1_000, TicketPurpose::Pick);

        assert!(!tickets.redeem(&ticket.token, "notion", 1_000, TicketPurpose::Pick));
        assert!(tickets.redeem(&ticket.token, "google_drive", 1_000, TicketPurpose::Pick));
        assert!(!tickets.redeem(&ticket.token, "google_drive", 1_000, TicketPurpose::Pick));
    }

    #[test]
    fn a_ticket_expires_even_unused() {
        let tickets = TicketStore::new();
        let ticket = tickets.issue("google_drive", "tok".into(), 1_000, TicketPurpose::Pick);

        assert!(!tickets.redeem(
            &ticket.token,
            "google_drive",
            1_000 + TICKET_TTL_SECONDS + 1,
            TicketPurpose::Pick
        ));
        assert!(!tickets.redeem(&ticket.token, "google_drive", 1_000, TicketPurpose::Pick));
    }

    #[test]
    fn a_ticket_does_not_cross_purposes() {
        let tickets = TicketStore::new();
        let pick = tickets.issue("google_drive", "one".into(), 1_000, TicketPurpose::Pick);
        let auth = tickets.issue("google_drive", "two".into(), 1_000, TicketPurpose::Auth);

        assert!(!tickets.redeem(&pick.token, "google_drive", 1_000, TicketPurpose::Auth));
        assert!(!tickets.redeem(&auth.token, "google_drive", 1_000, TicketPurpose::Pick));
        assert!(tickets.redeem(&pick.token, "google_drive", 1_000, TicketPurpose::Pick));
        assert!(tickets.redeem(&auth.token, "google_drive", 1_000, TicketPurpose::Auth));
    }

    #[test]
    fn an_unknown_ticket_is_refused() {
        let tickets = TicketStore::new();
        tickets.issue("google_drive", "real".into(), 1_000, TicketPurpose::Pick);
        assert!(!tickets.redeem("guessed", "google_drive", 1_000, TicketPurpose::Pick));
        assert!(!tickets.redeem("", "google_drive", 1_000, TicketPurpose::Pick));
    }

    #[test]
    fn the_page_carries_a_ticket_and_never_the_hubs_bearer() {
        let config = PickerConfig {
            api_key: "key-1".into(),
            app_id: "12345".into(),
        };
        let page = picker_page(
            "google_drive",
            "ya29.token",
            &config,
            "cid.apps",
            "ticket-abc",
        );

        assert!(page.contains("'Authorization': 'Bearer ticket-abc'"));
    }

    #[test]
    fn the_page_carries_the_token_and_the_project_values() {
        let config = PickerConfig {
            api_key: "key-1".into(),
            app_id: "12345".into(),
        };
        let page = picker_page(
            "google_drive",
            "ya29.token",
            &config,
            "cid.apps",
            "hub-token",
        );

        assert!(page.contains("setOAuthToken('ya29.token')"));
        assert!(page.contains("setDeveloperKey('key-1')"));
        assert!(page.contains("setAppId('12345')"));
        assert!(page.contains("/connectors/google_drive/picked"));
        assert!(page.contains("'Authorization': 'Bearer hub-token'"));
    }

    #[test]
    fn interpolated_values_cannot_break_out_of_the_script() {
        let config = PickerConfig {
            api_key: "k'); alert(1); ('".into(),
            app_id: "</script><script>alert(2)</script>".into(),
        };
        let page = picker_page("google_drive", "t", &config, "cid", "hub");

        assert!(!page.contains("k'); alert(1)"));
        assert!(!page.contains("</script><script>"));
        assert!(page.contains("\\u003C/script\\u003E"));
    }

    #[test]
    fn the_config_needs_both_values_or_none() {
        assert!(PickerConfig::from_parts(Some("k".into()), Some("a".into())).is_some());
        assert!(PickerConfig::from_parts(Some("k".into()), None).is_none());
        assert!(PickerConfig::from_parts(None, Some("a".into())).is_none());
        assert!(PickerConfig::from_parts(Some("k".into()), Some("  ".into())).is_none());
    }
}
