use crate::store;

pub use crate::store::{
    ConversationRow, EventCursor, NewEvent, ServerUsage, StoredRow, TimedNewEvent,
};

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct AgentBinding {
    pub session_id: Option<String>,
    pub harness: Option<String>,
    pub host: Option<String>,
    pub workspace: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct ConversationUpdate {
    pub binding: Option<AgentBinding>,
    pub pi_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServerRow {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub kind: String,
    pub dialect: String,
    pub default_model: Option<String>,
    pub has_api_key: bool,
    pub workspace: Option<String>,
    pub cached_models_json: Option<String>,
    pub created_at: i64,
    pub shared_from: Option<String>,
}

impl From<store::Server> for ServerRow {
    fn from(server: store::Server) -> Self {
        let store::Server {
            id,
            name,
            base_url,
            kind,
            dialect,
            default_model,
            has_api_key,
            workspace,
            cached_models_json,
            created_at,
            shared_from,
        } = server;
        Self {
            id,
            name,
            base_url,
            kind,
            dialect,
            default_model,
            has_api_key,
            workspace,
            cached_models_json,
            created_at,
            shared_from,
        }
    }
}

impl From<ServerRow> for store::Server {
    fn from(row: ServerRow) -> Self {
        let ServerRow {
            id,
            name,
            base_url,
            kind,
            dialect,
            default_model,
            has_api_key,
            workspace,
            cached_models_json,
            created_at,
            shared_from,
        } = row;
        Self {
            id,
            name,
            base_url,
            kind,
            dialect,
            default_model,
            has_api_key,
            workspace,
            cached_models_json,
            created_at,
            shared_from,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PresetRow {
    pub id: String,
    pub name: String,
    pub system_prompt: String,
    pub server_id: Option<String>,
    pub model_id: Option<String>,
    pub connector_ids: Vec<String>,
    pub author: Option<String>,
    pub created_at: i64,
    pub origin: Option<String>,
    pub fingerprint: Option<String>,
    pub signed_by: Option<String>,
    pub signature: Option<String>,
    pub exported_at: Option<i64>,
}

impl From<store::Preset> for PresetRow {
    fn from(preset: store::Preset) -> Self {
        let store::Preset {
            id,
            name,
            system_prompt,
            server_id,
            model_id,
            connector_ids,
            author,
            created_at,
            origin,
            fingerprint,
            signed_by,
            signature,
            exported_at,
        } = preset;
        Self {
            id,
            name,
            system_prompt,
            server_id,
            model_id,
            connector_ids,
            author,
            created_at,
            origin,
            fingerprint,
            signed_by,
            signature,
            exported_at,
        }
    }
}

impl From<PresetRow> for store::Preset {
    fn from(row: PresetRow) -> Self {
        let PresetRow {
            id,
            name,
            system_prompt,
            server_id,
            model_id,
            connector_ids,
            author,
            created_at,
            origin,
            fingerprint,
            signed_by,
            signature,
            exported_at,
        } = row;
        Self {
            id,
            name,
            system_prompt,
            server_id,
            model_id,
            connector_ids,
            author,
            created_at,
            origin,
            fingerprint,
            signed_by,
            signature,
            exported_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    pub system_prompt: String,
    pub created_at: i64,
    pub workspace: Option<String>,
}

impl From<store::Project> for ProjectRow {
    fn from(project: store::Project) -> Self {
        let store::Project {
            id,
            name,
            system_prompt,
            created_at,
            workspace,
        } = project;
        Self {
            id,
            name,
            system_prompt,
            created_at,
            workspace,
        }
    }
}

impl From<ProjectRow> for store::Project {
    fn from(row: ProjectRow) -> Self {
        let ProjectRow {
            id,
            name,
            system_prompt,
            created_at,
            workspace,
        } = row;
        Self {
            id,
            name,
            system_prompt,
            created_at,
            workspace,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ProjectFileRow {
    pub id: String,
    pub project_id: String,
    pub filename: String,
    pub content: String,
    pub created_at: i64,
}

impl From<store::ProjectFile> for ProjectFileRow {
    fn from(file: store::ProjectFile) -> Self {
        let store::ProjectFile {
            id,
            project_id,
            filename,
            content,
            created_at,
        } = file;
        Self {
            id,
            project_id,
            filename,
            content,
            created_at,
        }
    }
}

impl From<ProjectFileRow> for store::ProjectFile {
    fn from(row: ProjectFileRow) -> Self {
        let ProjectFileRow {
            id,
            project_id,
            filename,
            content,
            created_at,
        } = row;
        Self {
            id,
            project_id,
            filename,
            content,
            created_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AttachmentRow {
    pub id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub kind: String,
    pub mime_type: String,
    pub filename: Option<String>,
    pub data: Vec<u8>,
    pub created_at: i64,
}

impl From<store::Attachment> for AttachmentRow {
    fn from(attachment: store::Attachment) -> Self {
        let store::Attachment {
            id,
            conversation_id,
            message_id,
            kind,
            mime_type,
            filename,
            data,
            created_at,
        } = attachment;
        Self {
            id,
            conversation_id,
            message_id,
            kind,
            mime_type,
            filename,
            data,
            created_at,
        }
    }
}

impl From<AttachmentRow> for store::Attachment {
    fn from(row: AttachmentRow) -> Self {
        let AttachmentRow {
            id,
            conversation_id,
            message_id,
            kind,
            mime_type,
            filename,
            data,
            created_at,
        } = row;
        Self {
            id,
            conversation_id,
            message_id,
            kind,
            mime_type,
            filename,
            data,
            created_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MentionGrantRow {
    pub id: String,
    pub name: String,
    pub token: String,
    pub granted_at: i64,
}

impl From<store::MentionGrant> for MentionGrantRow {
    fn from(grant: store::MentionGrant) -> Self {
        let store::MentionGrant {
            id,
            name,
            token,
            granted_at,
        } = grant;
        Self {
            id,
            name,
            token,
            granted_at,
        }
    }
}

impl From<MentionGrantRow> for store::MentionGrant {
    fn from(row: MentionGrantRow) -> Self {
        let MentionGrantRow {
            id,
            name,
            token,
            granted_at,
        } = row;
        Self {
            id,
            name,
            token,
            granted_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RemoteEventRow {
    pub conversation_id: String,
    pub device: String,
    pub seq: i64,
    pub timestamp: i64,
    pub event_type: String,
    pub payload: String,
    pub chain: String,
}

impl From<RemoteEventRow> for store::RemoteEvent {
    fn from(row: RemoteEventRow) -> Self {
        let RemoteEventRow {
            conversation_id,
            device,
            seq,
            timestamp,
            event_type,
            payload,
            chain,
        } = row;
        Self {
            conversation_id,
            device,
            seq,
            timestamp,
            event_type,
            payload,
            chain,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SearchHitRow {
    pub conversation_id: String,
    pub conversation_title: String,
    pub when_ms: Option<i64>,
    pub role: String,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SearchResultRows {
    pub hits: Vec<SearchHitRow>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ArchiveImportSummary {
    pub conversations: u32,
    pub projects: u32,
    pub servers: u32,
    pub servers_needing_keys: u32,
    pub events_dropped: u32,
    pub unrepaired: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ForkOutcome {
    pub conversation: Option<ConversationRow>,
    pub refusal: Option<whelk_core::fork::ForkRefusal>,
}
