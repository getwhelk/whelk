use serde::{Deserialize, Serialize};

pub const ARCHIVE_VERSION: u32 = 1;

#[uniffi::export]
pub fn archive_version() -> u32 {
    ARCHIVE_VERSION
}

#[uniffi::export]
pub fn archive_magic() -> Vec<u8> {
    b"WHELKARC\x01".to_vec()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct ArchivedConversation {
    pub title: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<u32>,
    pub events: Vec<ArchivedEvent>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct ArchivedEvent {
    pub timestamp_ms: i64,
    pub event_json: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct ArchivedServer {
    pub name: String,
    pub base_url: String,
    pub kind: String,
    pub dialect: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    #[serde(default)]
    pub needs_key: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct ArchivedProject {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
pub struct RecordArchive {
    pub version: u32,
    pub written_at_ms: i64,
    #[serde(default)]
    pub projects: Vec<ArchivedProject>,
    #[serde(default)]
    pub servers: Vec<ArchivedServer>,
    #[serde(default)]
    pub conversations: Vec<ArchivedConversation>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ArchiveProblem {
    Malformed,
    UnsupportedVersion { version: u32 },
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ArchiveImport {
    pub archive: Option<RecordArchive>,
    pub problem: Option<ArchiveProblem>,
}

#[uniffi::export]
pub fn encode_archive(archive: RecordArchive) -> String {
    serde_json::to_string(&archive).unwrap_or_else(|_| String::from("{}"))
}

#[uniffi::export]
pub fn decode_archive(text: String) -> ArchiveImport {
    #[derive(Deserialize)]
    struct VersionPeek {
        version: u32,
    }

    if let Ok(peek) = serde_json::from_str::<VersionPeek>(&text) {
        if peek.version > ARCHIVE_VERSION {
            return refused(ArchiveProblem::UnsupportedVersion {
                version: peek.version,
            });
        }
    }
    match serde_json::from_str::<RecordArchive>(&text) {
        Ok(archive) => ArchiveImport {
            archive: Some(archive),
            problem: None,
        },
        Err(_) => refused(ArchiveProblem::Malformed),
    }
}

fn refused(problem: ArchiveProblem) -> ArchiveImport {
    ArchiveImport {
        archive: None,
        problem: Some(problem),
    }
}
