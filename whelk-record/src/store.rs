use rusqlite::{params, Connection, OptionalExtension};
use whelk_core::field_sync::{
    sync_fields_merge, sync_fields_note, sync_fields_state, FieldWrite, SyncedPreset,
    SyncedSetting, SyncedState, SyncedTitle, SYNCED_SETTING_KEYS,
};

mod full;
pub use full::{ConversationRow, EventCursor, NewEvent, ServerUsage, StoredRow, TimedNewEvent};

pub const EVENT_SCHEMA_VERSION: i64 = 1;

pub const DATABASE_VERSION: i64 = 15;

pub const APPLICATION_ID: i64 = 0x57484C4B;

pub struct Store {
    pub(crate) connection: Connection,
    device_key: Option<DeviceSigner>,
    notes_field_ledger: bool,
}

#[derive(Clone)]
struct DeviceSigner {
    secret: Vec<u8>,
    device: String,
}

pub struct ArmedRow {
    pub conversation_id: String,
    pub session_id: String,
    pub harness: Option<String>,
    pub host: Option<String>,
    pub workspace: Option<String>,
    pub cursor: Option<i64>,
}

fn present(value: &str) -> Option<&str> {
    Some(value).filter(|value| !value.trim().is_empty())
}

fn present_owned(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

pub struct Attachment {
    pub id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub kind: String,
    pub mime_type: String,
    pub filename: Option<String>,
    pub data: Vec<u8>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub pinned: bool,
    pub server_id: Option<String>,
    pub model_id: Option<String>,
    pub system_prompt: Option<String>,
    pub reasoning_effort: Option<String>,
    pub preset_connector_ids: Vec<String>,
}

pub use whelk_core::server_kind::{
    is_chat_backend, KIND_ACP_DSH, KIND_ANTHROPIC, KIND_ON_DEVICE, KIND_OPENAI_COMPAT,
    KIND_OPENCODE, KIND_PI, KIND_WHELK_HUB,
};

#[derive(Debug, Clone, PartialEq)]
pub struct MentionGrant {
    pub id: String,
    pub name: String,
    pub token: String,
    pub granted_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Server {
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

impl Server {
    pub fn cached_models(&self) -> Vec<String> {
        let Some(raw) = self.cached_models_json.as_deref() else {
            return Vec::new();
        };
        let Ok(serde_json::Value::Array(items)) = serde_json::from_str(raw) else {
            return Vec::new();
        };
        items
            .iter()
            .filter_map(|item| match item {
                serde_json::Value::String(id) => Some(id.clone()),
                serde_json::Value::Object(fields) => fields.get("id")?.as_str().map(str::to_string),
                _ => None,
            })
            .collect()
    }

    pub fn set_cached_models(&mut self, ids: &[String]) {
        let held: Vec<serde_json::Value> = self
            .cached_models_json
            .as_deref()
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or_default();
        let models: Vec<serde_json::Value> = ids
            .iter()
            .map(|id| {
                held.iter()
                    .find(|item| item.get("id").and_then(|it| it.as_str()) == Some(id))
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({ "id": id }))
            })
            .collect();
        self.cached_models_json = serde_json::to_string(&models).ok();
    }
}

pub fn models_json<S: AsRef<str>>(ids: &[S]) -> Option<String> {
    let models: Vec<serde_json::Value> = ids
        .iter()
        .map(|id| serde_json::json!({ "id": id.as_ref() }))
        .collect();
    serde_json::to_string(&models).ok()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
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

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub system_prompt: String,
    pub created_at: i64,
    pub workspace: Option<String>,
}

pub struct ProjectFile {
    pub id: String,
    pub project_id: String,
    pub filename: String,
    pub content: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredEvent {
    pub seq: i64,
    pub timestamp: i64,
    pub payload: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RemoteEvent {
    pub conversation_id: String,
    pub device: String,
    pub seq: i64,
    pub timestamp: i64,
    pub event_type: String,
    pub payload: String,
    pub chain: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum AdoptionRefusal {
    CountMismatch { table: String },
    SealChanged { conversation: String },
    SchemaMismatch,
}

#[derive(Debug)]
pub enum StoreError {
    Sqlite(rusqlite::Error),
    KeyRejected,
    NewerThanThisBuild { record: i64, build: i64 },
    NoSpace,
    AdoptionRefused(AdoptionRefusal),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Sqlite(e) => write!(f, "the record could not be opened: {e}"),
            StoreError::KeyRejected => write!(
                f,
                "the record could not be read with this key. Either your login keyring is locked or holding a different key, or the file is damaged. Check the keyring first and start Whelk again. Do not delete the database: if the key is what is missing, the record is intact, and deleting it is the one step that cannot be undone."
            ),
            StoreError::NewerThanThisBuild { .. } => write!(
                f,
                "this record was written by a newer version of Whelk, so this version cannot read it safely. Update Whelk to open it."
            ),
            StoreError::NoSpace => write!(
                f,
                "the disk is full, so the record was not changed. Free some space and start Whelk again."
            ),
            StoreError::AdoptionRefused(_) => write!(
                f,
                "the record could not be brought up to date, so Whelk left it as it was. Do not delete the database: it is intact."
            ),
        }
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        match &e {
            rusqlite::Error::SqliteFailure(error, _)
                if error.code == rusqlite::ffi::ErrorCode::DiskFull =>
            {
                StoreError::NoSpace
            }
            _ => StoreError::Sqlite(e),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Apple,
    Android,
    Rust,
}

// The record key on Apple and Android is a 256-bit random value. That is a raw
// key, not a passphrase (WHK-1584). The two clients deliver it in two shapes:
// Apple sends its 64 hex characters (DatabaseKey), Android sends the 32 raw bytes
// (the keystore). Either is a raw key. A key of any other shape, such as a test
// key, stays a passphrase.
pub(crate) fn is_raw_key(key: &[u8]) -> bool {
    key.len() == 32 || (key.len() == 64 && key.iter().all(u8::is_ascii_hexdigit))
}

// Set a raw key (WHK-1584). SQLCipher reads the x'...' form as a 256-bit raw key
// and skips PBKDF2. A 32-byte key is encoded to hex; a 64 hex character key is
// already the hex. The pragma is "key" on open and "rekey" on a migration.
pub(crate) fn set_raw_key(
    connection: &Connection,
    pragma: &str,
    key: &[u8],
) -> Result<(), StoreError> {
    let hex = if key.len() == 32 {
        let mut hex = String::with_capacity(64);
        for byte in key {
            hex.push(char::from_digit(u32::from(byte >> 4), 16).unwrap());
            hex.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap());
        }
        hex
    } else {
        std::str::from_utf8(key)
            .map_err(|_| StoreError::KeyRejected)?
            .to_string()
    };
    connection.execute_batch(&format!("PRAGMA {pragma} = \"x'{hex}'\""))?;
    Ok(())
}

// Ok(true) when the key opens the record, Ok(false) when the file is not a
// database under this key, which means another key format.
pub(crate) fn key_opens(connection: &Connection) -> Result<bool, StoreError> {
    match connection.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    }) {
        Ok(_) => Ok(true),
        Err(rusqlite::Error::SqliteFailure(error, _))
            if error.extended_code == rusqlite::ffi::SQLITE_NOTADB =>
        {
            Ok(false)
        }
        Err(e) => Err(StoreError::from(e)),
    }
}

// Apply a passphrase key. SQLCipher runs PBKDF2 on these bytes. A key that is not
// a 32-byte raw key, such as a test key, takes this path, and so does an existing
// record from an older build until the writer migrates it.
pub(crate) fn key_connection(connection: &Connection, key: &[u8]) -> Result<(), StoreError> {
    let length = std::os::raw::c_int::try_from(key.len()).map_err(|_| StoreError::KeyRejected)?;
    let code =
        unsafe { rusqlite::ffi::sqlite3_key(connection.handle(), key.as_ptr().cast(), length) };
    if code != rusqlite::ffi::SQLITE_OK {
        return Err(StoreError::Sqlite(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(code),
            None,
        )));
    }
    if key_opens(connection)? {
        Ok(())
    } else {
        Err(StoreError::KeyRejected)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum OpenMode {
    Writer,
    Reader,
}

fn open_bare(path: &std::path::Path, mode: OpenMode) -> Result<Connection, StoreError> {
    Ok(match mode {
        OpenMode::Writer => Connection::open(path)?,
        OpenMode::Reader => Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?,
    })
}

// Open a connection and key it (WHK-1584). A 32-byte key opens as a raw key, so
// SQLCipher skips PBKDF2. An existing record from an older build is still a
// passphrase key; the writer migrates it to the raw key in place, once, with
// PRAGMA rekey. A key that is not 32 bytes stays a passphrase key.
//
// It returns the keyed connection and whether the record still needs a migration
// to the raw key. It never rekeys here, so a later failure, such as a failed
// adoption, leaves the file as it was. The writer rekeys only after a successful
// adoption.
pub(crate) fn keyed_connection(
    path: &std::path::Path,
    key: &[u8],
    mode: OpenMode,
) -> Result<(Connection, bool), StoreError> {
    if !is_raw_key(key) {
        let connection = open_bare(path, mode)?;
        key_connection(&connection, key)?;
        return Ok((connection, false));
    }
    let connection = open_bare(path, mode)?;
    set_raw_key(&connection, "key", key)?;
    if key_opens(&connection)? {
        return Ok((connection, false));
    }
    // An older build wrote this record with a passphrase key. Open it that way.
    drop(connection);
    let connection = open_bare(path, mode)?;
    key_connection(&connection, key)?;
    Ok((connection, true))
}

pub type ArchivedRow = (Conversation, Option<usize>, Vec<(String, String, i64)>);

impl Store {
    pub fn open(path: &std::path::Path, key: &str) -> Result<Self, StoreError> {
        Self::open_keyed(path, key.as_bytes(), Origin::Rust)
    }

    pub(crate) fn open_keyed(
        path: &std::path::Path,
        key: &[u8],
        origin: Origin,
    ) -> Result<Self, StoreError> {
        let (connection, migrate_to_raw) = keyed_connection(path, key, OpenMode::Writer)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        crate::adopt::prepare(&connection, origin)?;
        // Adoption left the file as it was on any failure. Only now, with the
        // record adopted, migrate an older passphrase record to the raw key in
        // place (WHK-1584).
        if migrate_to_raw {
            set_raw_key(&connection, "rekey", key)?;
        }
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        Ok(Store {
            connection,
            device_key: None,
            notes_field_ledger: true,
        })
    }

    pub(crate) fn open_reader(path: &std::path::Path, key: &[u8]) -> Result<Self, StoreError> {
        let (connection, _migrate_to_raw) = keyed_connection(path, key, OpenMode::Reader)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Store {
            connection,
            device_key: None,
            notes_field_ledger: false,
        })
    }

    pub(crate) fn open_in_memory() -> Result<Self, StoreError> {
        let connection = Connection::open_in_memory()?;
        crate::adopt::prepare(&connection, Origin::Rust)?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        Ok(Store {
            connection,
            device_key: None,
            notes_field_ledger: false,
        })
    }

    pub fn set_notes_field_ledger(&mut self, notes: bool) {
        self.notes_field_ledger = notes;
    }

    pub fn add_attachment(&self, attachment: &Attachment) -> Result<(), StoreError> {
        Self::insert_attachment(&self.connection, attachment)
    }

    fn insert_attachment(
        connection: &Connection,
        attachment: &Attachment,
    ) -> Result<(), StoreError> {
        connection.execute(
            "INSERT OR REPLACE INTO attachment
                 (id, conversationId, messageId, kind, mimeType, filename, data, createdAt)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                attachment.id,
                attachment.conversation_id,
                attachment.message_id,
                attachment.kind,
                attachment.mime_type,
                attachment.filename,
                attachment.data,
                attachment.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn attachments_for(
        &self,
        conversation_id: &str,
        message_id: &str,
    ) -> Result<Vec<Attachment>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, conversationId, messageId, kind, mimeType, filename, data, createdAt
             FROM attachment WHERE conversationId = ?1 AND messageId = ?2
             ORDER BY createdAt, rowid",
        )?;
        let rows = statement.query_map([conversation_id, message_id], Self::attachment_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn attachments_in(&self, conversation_id: &str) -> Result<Vec<Attachment>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, conversationId, messageId, kind, mimeType, filename, data, createdAt
             FROM attachment WHERE conversationId = ?1 ORDER BY createdAt, rowid",
        )?;
        let rows = statement.query_map([conversation_id], Self::attachment_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    fn attachment_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Attachment> {
        Ok(Attachment {
            id: row.get(0)?,
            conversation_id: row.get(1)?,
            message_id: row.get(2)?,
            kind: row.get(3)?,
            mime_type: row.get(4)?,
            filename: row.get(5)?,
            data: row.get(6)?,
            created_at: row.get(7)?,
        })
    }

    pub(crate) fn rust_steps(connection: &Connection) -> Result<(), StoreError> {
        connection.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS conversation (
                id TEXT PRIMARY KEY NOT NULL,
                title TEXT NOT NULL,
                createdAt INTEGER NOT NULL,
                updatedAt INTEGER NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                serverId TEXT,
                modelId TEXT,
                systemPrompt TEXT,
                reasoningEffort TEXT,
                projectId TEXT,
                agentSessionId TEXT,
                agentHarness TEXT,
                agentHost TEXT,
                agentWorkspace TEXT,
                agentCursor INTEGER,
                draft TEXT
            );

            CREATE TABLE IF NOT EXISTS event (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                conversationId TEXT NOT NULL
                    REFERENCES conversation(id) ON DELETE CASCADE,
                seq INTEGER NOT NULL,
                timestamp INTEGER NOT NULL,
                schemaVersion INTEGER NOT NULL,
                type TEXT NOT NULL,
                payload TEXT NOT NULL
            );

            -- UNIQUE, matching the Apple schema's uniqueKey and Android's index.
            -- Defense in depth rather than decoration: `seq` is the fold order,
            -- and a duplicate would make two readers disagree about a record
            -- neither can correct afterwards.
            CREATE UNIQUE INDEX IF NOT EXISTS event_conversation_seq
                ON event(conversationId, seq);

            -- **Eleven columns, in Android's order.** The first version of this
            -- client shipped four of them under the same name, which review
            -- called what it was: a same-named table with a different shape is
            -- the divergence this module's header exists to prevent. It was
            -- removed until the roster needed it, and this is that.
            --
            -- `hasApiKey` is a flag rather than the key. The key itself lives in
            -- the Secret Service beside the database key, never in the record,
            -- which is why the other clients store a boolean here too.
            CREATE TABLE IF NOT EXISTS server (
                id TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL,
                baseUrl TEXT NOT NULL,
                kind TEXT NOT NULL DEFAULT 'openai_compat',
                dialect TEXT NOT NULL,
                defaultModel TEXT,
                hasApiKey INTEGER NOT NULL DEFAULT 0,
                cachedModels TEXT,
                workspace TEXT,
                createdAt INTEGER NOT NULL,
                sharedFrom TEXT
            );
            ",
        )?;
        let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version < 3 {
            connection.execute_batch(
                "
                -- **Presets, with the columns Apple and Android both hold.** The
                -- provenance four are not decoration: a shared preset carries a
                -- fingerprint so a recipient can tell an edited persona from the
                -- original, and a store that read them off the file and dropped
                -- them made that checkable in principle and unreadable in practice.
                --
                -- `exportedAt` is inside the fingerprint. A preset that arrived and
                -- is shared onward must go out carrying the time it came in, or its
                -- body no longer hashes to the fingerprint beside it and every
                -- recipient is told the original was edited. `createdAt` cannot
                -- stand in: on an imported row that is the moment of import.
                CREATE TABLE IF NOT EXISTS preset (
                    id TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL,
                systemPrompt TEXT NOT NULL DEFAULT '',
                serverId TEXT,
                modelId TEXT,
                connectorIds TEXT NOT NULL DEFAULT '[]',
                author TEXT,
                createdAt INTEGER NOT NULL,
                origin TEXT,
                fingerprint TEXT,
                signedBy TEXT,
                signature TEXT,
                exportedAt INTEGER
            );

                -- Projects: a pinned system prompt and pinned files a set of linked
                -- conversations share as standing context. The same three shapes
                -- Apple and Android hold.
                CREATE TABLE IF NOT EXISTS project (
                    id TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL,
                systemPrompt TEXT NOT NULL DEFAULT '',
                createdAt INTEGER NOT NULL
            );

                CREATE TABLE IF NOT EXISTS projectFile (
                    id TEXT PRIMARY KEY NOT NULL,
                projectId TEXT NOT NULL
                    REFERENCES project(id) ON DELETE CASCADE,
                filename TEXT NOT NULL,
                content TEXT NOT NULL,
                createdAt INTEGER NOT NULL
            );

                ",
            )?;
        }

        if version < 4 {
            connection.execute_batch(
                "
                -- **The same columns Android holds**, name for name, because the
                -- record is portable and an archive written on one client is read
                -- by another. `WhelkDatabase.kt`'s v-onCreate is the source; Apple's
                -- `AttachmentStore` holds the same shape.
                --
                -- Bytes in the database rather than files beside it, which is
                -- Android's decision and the reason is the same here: the file is
                -- encrypted with everything else, the cascade takes it when the
                -- conversation goes, and there is no second place that can get out
                -- of step with the log.
                CREATE TABLE IF NOT EXISTS attachment (
                    id TEXT PRIMARY KEY NOT NULL,
                    conversationId TEXT NOT NULL
                        REFERENCES conversation(id) ON DELETE CASCADE,
                    messageId TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    mimeType TEXT NOT NULL,
                    filename TEXT,
                    data BLOB NOT NULL,
                    createdAt INTEGER NOT NULL
                );

                CREATE INDEX IF NOT EXISTS attachment_message
                    ON attachment(conversationId, messageId);
                ",
            )?;
        }

        if version < 5 {
            connection.execute_batch(
                "
                -- **A key and a value, which is what a preference is.** Apple
                -- keeps these in `UserDefaults` and Android in `DataStore`; this
                -- desktop's equivalent would be `GSettings`, which needs a
                -- compiled schema installed beside the binary. That is a second
                -- place a setting can live and a second thing an AppImage has to
                -- carry, so they go in the database that already travels with
                -- the record.
                --
                -- Deliberately not encrypted separately: it is in the same
                -- SQLCipher file as everything else, which is the point.
                CREATE TABLE IF NOT EXISTS setting (
                    key TEXT PRIMARY KEY NOT NULL,
                    value TEXT NOT NULL
                );
                ",
            )?;
        }

        if version < 6 {
            let present: bool = connection.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('conversation')
                 WHERE name = 'presetConnectorIds'",
                [],
                |row| row.get(0),
            )?;
            if !present {
                connection.execute_batch(
                    "ALTER TABLE conversation
                         ADD COLUMN presetConnectorIds TEXT NOT NULL DEFAULT '[]';",
                )?;
            }
        }

        if version < 7 {
            connection.execute_batch(
                "
                -- **What a person let this device read**, so an `@` mention can
                -- reach a folder with no hub in the path at all.
                --
                -- The operating system's own picker is the permission: Files
                -- and a security-scoped bookmark on Apple, the Storage Access
                -- Framework on Android, a folder chooser here. What is stored
                -- is the handle that picker returned, and storing it is what
                -- makes the grant revocable: a permission somebody cannot take
                -- back is not one they gave.
                --
                -- **The same four columns on every client**, name for name,
                -- because the tenet asks for one spelling of a persisted value
                -- and three other implementations hold this shape.
                --
                -- `token` is the platform's handle and nothing else reads it:
                -- a base64 bookmark on Apple, a tree URI on Android, an
                -- absolute path on this desktop and in the terminal. `name` is
                -- what a person sees, because none of those four is a sentence.
                --
                -- **Deliberately not in the archive.** `whelk_core::archive`
                -- names the shapes it carries one by one, so this table is left
                -- out by construction rather than by a filter somebody has to
                -- remember. That is the right answer: a bookmark means nothing
                -- on another device, and a grant that traveled would claim a
                -- permission the receiving machine never gave.
                --
                -- `token` is UNIQUE because it is what a grant *is*: choosing
                -- the same folder twice in the picker is one permission, not
                -- two, and `add_mention_grant` upserts on it. Without the
                -- constraint that `ON CONFLICT` has nothing to match and fails
                -- at the statement rather than at the schema.
                CREATE TABLE IF NOT EXISTS mentionGrant (
                    id TEXT PRIMARY KEY NOT NULL,
                    name TEXT NOT NULL,
                    token TEXT NOT NULL UNIQUE,
                    grantedAt INTEGER NOT NULL
                );
                ",
            )?;
        }

        if version < 8 {
            let already: bool = connection
                .prepare("PRAGMA table_info(event)")?
                .query_map([], |row| row.get::<_, String>(1))?
                .filter_map(Result::ok)
                .any(|name| name == "chain");
            if !already {
                connection
                    .execute_batch("ALTER TABLE event ADD COLUMN chain TEXT NOT NULL DEFAULT ''")?;
            }
            connection.execute_batch(
                "
                CREATE TABLE IF NOT EXISTS seal (
                    conversationId TEXT NOT NULL
                        REFERENCES conversation(id) ON DELETE CASCADE,
                    seq INTEGER NOT NULL,
                    chain TEXT NOT NULL,
                    device TEXT NOT NULL,
                    signature TEXT NOT NULL,
                    PRIMARY KEY (conversationId, seq)
                );
                ",
            )?;
        }

        if version < 9 {
            let has_device = connection
                .prepare("PRAGMA table_info(event)")?
                .query_map([], |row| row.get::<_, String>(1))?
                .filter_map(Result::ok)
                .any(|name| name == "device");
            if !has_device {
                connection.execute_batch(
                    "ALTER TABLE event ADD COLUMN device TEXT NOT NULL DEFAULT ''",
                )?;
            }
            connection.execute_batch(
                "DROP INDEX IF EXISTS event_conversation_seq;
                 CREATE UNIQUE INDEX IF NOT EXISTS event_conversation_device_seq
                     ON event(conversationId, device, seq);",
            )?;
        }

        if version < 10 {
            connection.execute_batch(
                "CREATE INDEX IF NOT EXISTS event_conversation_seq_device
                     ON event(conversationId, seq, device);",
            )?;
        }

        if version < 11 {
            let present: bool = connection.query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('conversation')
                 WHERE name = 'reasoningEffort'",
                [],
                |row| row.get(0),
            )?;
            if !present {
                connection
                    .execute_batch("ALTER TABLE conversation ADD COLUMN reasoningEffort TEXT;")?;
            }
        }

        Ok(())
    }

    pub fn conversation_by_id(&self, id: &str) -> Result<Option<Conversation>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, title, createdAt, updatedAt, pinned, serverId, modelId, systemPrompt,
                    reasoningEffort, presetConnectorIds
             FROM conversation WHERE id = ?1",
        )?;
        let mut rows = statement.query_map(params![id], |row| {
            Ok(Conversation {
                id: row.get(0)?,
                title: row.get(1)?,
                created_at: row.get(2)?,
                updated_at: row.get(3)?,
                pinned: row.get::<_, i64>(4)? != 0,
                server_id: row.get(5)?,
                model_id: row.get(6)?,
                system_prompt: row.get(7)?,
                reasoning_effort: row.get(8)?,
                preset_connector_ids: serde_json::from_str(
                    &row.get::<_, String>(9).unwrap_or_else(|_| "[]".to_string()),
                )
                .unwrap_or_default(),
            })
        })?;
        rows.next().transpose().map_err(StoreError::from)
    }

    pub fn project_by_id(&self, id: &str) -> Result<Option<Project>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, systemPrompt, createdAt, workspace FROM project WHERE id = ?1",
        )?;
        let mut rows = statement.query_map(params![id], Self::project_row)?;
        rows.next().transpose().map_err(StoreError::from)
    }

    pub fn conversations(&self) -> Result<Vec<Conversation>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, title, createdAt, updatedAt, pinned, serverId, modelId, systemPrompt,
                    reasoningEffort, presetConnectorIds
             FROM conversation ORDER BY pinned DESC, updatedAt DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Conversation {
                id: row.get(0)?,
                title: row.get(1)?,
                created_at: row.get(2)?,
                updated_at: row.get(3)?,
                pinned: row.get::<_, i64>(4)? != 0,
                server_id: row.get(5)?,
                model_id: row.get(6)?,
                system_prompt: row.get(7)?,
                reasoning_effort: row.get(8)?,
                preset_connector_ids: serde_json::from_str(
                    &row.get::<_, String>(9).unwrap_or_else(|_| "[]".to_string()),
                )
                .unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// `PRAGMA foreign_keys` on, so one statement removes the conversation, its
    pub fn remove_conversation(&self, id: &str) -> Result<(), StoreError> {
        self.connection
            .execute("DELETE FROM conversation WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn prune_conversations_before(&self, cutoff_ms: i64) -> Result<Vec<String>, StoreError> {
        let mut statement = self
            .connection
            .prepare("DELETE FROM conversation WHERE updatedAt < ?1 RETURNING id")?;
        let ids = statement
            .query_map(params![cutoff_ms], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    pub fn rename_conversation(&self, id: &str, title: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE conversation SET title = ?2 WHERE id = ?1",
            params![id, title],
        )?;
        Ok(())
    }

    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE conversation SET pinned = ?2 WHERE id = ?1",
            params![id, pinned as i64],
        )?;
        Ok(())
    }

    pub fn set_conversation_model(&self, id: &str, model: &str) -> Result<bool, StoreError> {
        let changed = self.connection.execute(
            "UPDATE conversation SET modelId = ?2 WHERE id = ?1",
            params![id, model],
        )?;
        Ok(changed > 0)
    }

    pub fn set_conversation_route(
        &self,
        id: &str,
        server_id: &str,
        model: &str,
    ) -> Result<bool, StoreError> {
        let changed = self.connection.execute(
            "UPDATE conversation SET serverId = ?2, modelId = ?3 WHERE id = ?1",
            params![id, server_id, model],
        )?;
        Ok(changed > 0)
    }

    pub fn fork_conversation(
        &mut self,
        source_id: &str,
        after_message: &str,
        branch: &Conversation,
    ) -> Result<Option<whelk_core::fork::ForkRefusal>, StoreError> {
        let events = self
            .events(source_id)?
            .into_iter()
            .map(|row| row.payload)
            .collect();
        let prefix = whelk_core::fork::fork_prefix_events(events, after_message.to_string());
        if let Some(refusal) = prefix.refusal {
            return Ok(Some(refusal));
        }
        let rows: Vec<(String, String, i64)> = prefix
            .events
            .into_iter()
            .map(|event| {
                let kind = serde_json::from_str::<serde_json::Value>(&event)
                    .ok()
                    .and_then(|value| value.get("type")?.as_str().map(String::from))
                    .unwrap_or_else(|| "unknown".to_string());
                (kind, event, branch.updated_at)
            })
            .collect();
        self.create_conversation_with_events(branch, &rows)?;
        Ok(None)
    }

    pub fn start_sealed_copy(
        &mut self,
        source_id: &str,
        copy: &Conversation,
    ) -> Result<Option<whelk_core::fork::ForkRefusal>, StoreError> {
        let events = self
            .events(source_id)?
            .into_iter()
            .map(|row| row.payload)
            .collect();
        let Some(cut) = whelk_core::seal::seal_recovery_cut(events) else {
            return Ok(Some(whelk_core::fork::ForkRefusal::TurnUnfinished));
        };
        self.fork_conversation(source_id, &cut, copy)
    }

    pub fn create_conversation_with_events(
        &mut self,
        conversation: &Conversation,
        events: &[(String, String, i64)],
    ) -> Result<(), StoreError> {
        let device_key = self.device_key.clone();
        let transaction = self.connection.savepoint()?;
        transaction.execute(
            "INSERT INTO conversation
                (id, title, createdAt, updatedAt, pinned, serverId, modelId, systemPrompt,
                 reasoningEffort, presetConnectorIds)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                conversation.id,
                conversation.title,
                conversation.created_at,
                conversation.updated_at,
                conversation.pinned as i64,
                conversation.server_id,
                conversation.model_id,
                conversation.system_prompt,
                conversation.reasoning_effort,
                serde_json::to_string(&conversation.preset_connector_ids)
                    .unwrap_or_else(|_| "[]".to_string()),
            ],
        )?;
        let device = Self::local_device_id(device_key.as_ref());
        for (seq, (kind, payload, timestamp)) in events.iter().enumerate() {
            let chain = Self::chain_after(
                &transaction,
                &conversation.id,
                &device,
                seq as i64,
                *timestamp,
                kind,
                payload,
            )?;
            transaction.execute(
                "INSERT INTO event
                    (conversationId, seq, timestamp, schemaVersion, type, payload, chain, device)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    conversation.id,
                    seq as i64,
                    timestamp,
                    EVENT_SCHEMA_VERSION,
                    kind,
                    payload,
                    chain,
                    device,
                ],
            )?;
            Self::seal_in(
                &transaction,
                device_key.as_ref(),
                &conversation.id,
                seq as i64,
                kind,
                &chain,
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn create_conversation(&self, conversation: &Conversation) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT INTO conversation
                (id, title, createdAt, updatedAt, pinned, serverId, modelId, systemPrompt,
                 reasoningEffort, presetConnectorIds)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                conversation.id,
                conversation.title,
                conversation.created_at,
                conversation.updated_at,
                conversation.pinned as i64,
                conversation.server_id,
                conversation.model_id,
                conversation.system_prompt,
                conversation.reasoning_effort,
                serde_json::to_string(&conversation.preset_connector_ids)
                    .unwrap_or_else(|_| "[]".to_string()),
            ],
        )?;
        Ok(())
    }

    fn chain_after(
        transaction: &Connection,
        conversation_id: &str,
        device: &str,
        seq: i64,
        timestamp: i64,
        event_type: &str,
        payload: &str,
    ) -> Result<String, StoreError> {
        let previous: Option<String> = transaction
            .query_row(
                "SELECT chain FROM event WHERE conversationId = ?1 AND device = ?2 AND seq < ?3
                 ORDER BY seq DESC LIMIT 1",
                params![conversation_id, device, seq],
                |row| row.get(0),
            )
            .optional()?
            .filter(|chain: &String| !chain.is_empty());
        Ok(whelk_core::seal::chain_step(
            previous,
            whelk_core::seal::canonical_event(
                seq as u64,
                timestamp,
                event_type.to_string(),
                payload.to_string(),
            ),
        ))
    }

    pub fn adopt_device_key(&mut self, key: Option<Vec<u8>>) {
        self.device_key = key.filter(|bytes| bytes.len() == 32).and_then(|secret| {
            let device = whelk_core::seal::device_public_key(secret.clone())?;
            Some(DeviceSigner { secret, device })
        });
        let _ = self.note_sync_fields();
    }

    /// Writes an event authored by another device, preserving its device tag,
    /// seq and chain rather than stamping the local device. Idempotent on
    /// (conversation, device, seq), so a segment pulled twice is applied once.
    /// Creates the conversation if this device never held it. Answers whether
    /// the event was new.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_remote_event(
        &mut self,
        conversation_id: &str,
        device: &str,
        seq: i64,
        timestamp: i64,
        event_type: &str,
        payload: &str,
        chain: &str,
    ) -> Result<bool, StoreError> {
        let event = RemoteEvent {
            conversation_id: conversation_id.to_string(),
            device: device.to_string(),
            seq,
            timestamp,
            event_type: event_type.to_string(),
            payload: payload.to_string(),
            chain: chain.to_string(),
        };
        Ok(self.apply_remote_events(std::slice::from_ref(&event))? > 0)
    }

    pub fn apply_remote_events(&mut self, events: &[RemoteEvent]) -> Result<usize, StoreError> {
        let transaction = self.connection.savepoint()?;
        let mut inserted = 0;
        {
            let mut conversation = transaction.prepare_cached(
                "INSERT OR IGNORE INTO conversation
                    (id, title, createdAt, updatedAt, pinned, presetConnectorIds)
                 VALUES (?1, '', ?2, ?2, 0, '[]')",
            )?;
            let mut event_row = transaction.prepare_cached(
                "INSERT OR IGNORE INTO event
                    (conversationId, seq, timestamp, schemaVersion, type, payload, chain, device)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            let mut touched = transaction.prepare_cached(
                "UPDATE conversation SET updatedAt = MAX(updatedAt, ?1) WHERE id = ?2",
            )?;
            for event in events {
                conversation.execute(params![event.conversation_id, event.timestamp])?;
                let added = event_row.execute(params![
                    event.conversation_id,
                    event.seq,
                    event.timestamp,
                    EVENT_SCHEMA_VERSION,
                    event.event_type,
                    event.payload,
                    event.chain,
                    event.device,
                ])?;
                if added > 0 {
                    touched.execute(params![event.timestamp, event.conversation_id])?;
                    inserted += 1;
                }
            }
        }
        Self::adopt_ledger_titles(&transaction)?;
        transaction.commit()?;
        Ok(inserted)
    }

    fn adopt_ledger_titles(transaction: &Connection) -> Result<(), StoreError> {
        let ledger: Option<String> = transaction
            .query_row(
                "SELECT value FROM setting WHERE key = ?1",
                [SYNC_FIELDS_KEY],
                |row| row.get(0),
            )
            .optional()?;
        let Some(ledger) = ledger else {
            return Ok(());
        };
        let mut untitled = transaction.prepare_cached(
            "UPDATE conversation SET title = ?2 WHERE id = ?1 AND trim(title) = ''",
        )?;
        for title in sync_fields_state(ledger).titles {
            untitled.execute(params![title.conversation_id, title.title])?;
        }
        Ok(())
    }

    fn seal_in(
        transaction: &Connection,
        device_key: Option<&DeviceSigner>,
        conversation_id: &str,
        seq: i64,
        event_type: &str,
        head: &str,
    ) -> Result<(), StoreError> {
        let Some(signer) = device_key else {
            return Ok(());
        };
        if !whelk_core::seal::seals_at_rest(event_type.to_string()) {
            return Ok(());
        }
        let Some(signature) = whelk_core::seal::sign_head(signer.secret.clone(), head.to_string())
        else {
            return Ok(());
        };
        transaction.execute(
            "INSERT OR REPLACE INTO seal (conversationId, seq, chain, device, signature)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![conversation_id, seq, head, signer.device, signature],
        )?;
        Ok(())
    }

    fn local_device_id(device_key: Option<&DeviceSigner>) -> String {
        device_key
            .map(|signer| signer.device.clone())
            .unwrap_or_default()
    }

    pub fn append_batch(
        &mut self,
        conversation_id: &str,
        timestamp: i64,
        events: &[(String, String)],
    ) -> Result<(), StoreError> {
        let events: Vec<NewEvent> = events
            .iter()
            .map(|(type_tag, payload)| NewEvent {
                type_tag: type_tag.clone(),
                payload: payload.clone(),
            })
            .collect();
        self.append_rows(conversation_id, timestamp, &events, None)?;
        Ok(())
    }

    pub fn append(
        &mut self,
        conversation_id: &str,
        event_type: &str,
        timestamp: i64,
        payload: &str,
    ) -> Result<i64, StoreError> {
        let event = NewEvent {
            type_tag: event_type.to_string(),
            payload: payload.to_string(),
        };
        let written = self.append_rows(conversation_id, timestamp, &[event], None)?;
        Ok(written.first().map(|row| row.seq).unwrap_or_default())
    }

    pub fn sealed_rows(
        &self,
        conversation_id: &str,
    ) -> Result<Vec<whelk_core::seal::SealedRow>, StoreError> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT seq, timestamp, type, payload, chain, device FROM event
             WHERE conversationId = ?1 ORDER BY {}",
            whelk_core::merge::MERGE_ORDER_SQL
        ))?;
        let rows = statement
            .query_map(params![conversation_id], |row| {
                Ok(whelk_core::seal::SealedRow {
                    seq: row.get::<_, i64>(0)? as u64,
                    timestamp: row.get(1)?,
                    type_tag: row.get(2)?,
                    payload: row.get(3)?,
                    chain: row.get(4)?,
                    device: row.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn sealed_rows_after(
        &self,
        conversation_id: &str,
        device: &str,
        after: i64,
    ) -> Result<Vec<whelk_core::seal::SealedRow>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT seq, timestamp, type, payload, chain, device FROM event
             WHERE conversationId = ?1 AND device = ?2 AND seq > ?3 ORDER BY seq",
        )?;
        let rows = statement
            .query_map(params![conversation_id, device, after], |row| {
                Ok(whelk_core::seal::SealedRow {
                    seq: row.get::<_, i64>(0)? as u64,
                    timestamp: row.get(1)?,
                    type_tag: row.get(2)?,
                    payload: row.get(3)?,
                    chain: row.get(4)?,
                    device: row.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn seal_state(
        &self,
        conversation_id: &str,
    ) -> Result<whelk_core::seal::SealState, StoreError> {
        Ok(whelk_core::seal::verify_chain(
            self.sealed_rows(conversation_id)?,
        ))
    }

    pub fn seal_report(
        &self,
        conversation_id: &str,
    ) -> Result<whelk_core::seal::SealReport, StoreError> {
        let seal = self.seals(conversation_id)?.pop();
        Ok(whelk_core::seal::verify_record(
            self.sealed_rows(conversation_id)?,
            seal,
        ))
    }

    pub fn seal_conversation(
        &self,
        conversation_id: &str,
        secret_key: &[u8],
    ) -> Result<Option<whelk_core::seal::Seal>, StoreError> {
        let rows = self.sealed_rows(conversation_id)?;
        let Some(seal) = whelk_core::seal::seal_rows(rows, secret_key.to_vec()) else {
            return Ok(None);
        };
        self.connection.execute(
            "INSERT OR REPLACE INTO seal (conversationId, seq, chain, device, signature)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                conversation_id,
                seal.seq as i64,
                seal.chain,
                seal.device,
                seal.signature
            ],
        )?;
        Ok(Some(seal))
    }

    pub fn seals(&self, conversation_id: &str) -> Result<Vec<whelk_core::seal::Seal>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT seq, chain, device, signature FROM seal
             WHERE conversationId = ?1 ORDER BY seq",
        )?;
        let rows = statement
            .query_map(params![conversation_id], |row| {
                Ok(whelk_core::seal::Seal {
                    seq: row.get::<_, i64>(0)? as u64,
                    chain: row.get(1)?,
                    device: row.get(2)?,
                    signature: row.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn seal_signature_state(
        &self,
        conversation_id: &str,
    ) -> Result<whelk_core::seal::SignatureState, StoreError> {
        let seals = self.seals(conversation_id)?;
        let Some(seal) = seals.last() else {
            return Ok(whelk_core::seal::SignatureState::Unsigned);
        };
        Ok(whelk_core::seal::verify_seal(
            self.sealed_rows(conversation_id)?,
            seal.clone(),
        ))
    }

    pub fn server_by_id(&self, id: &str) -> Result<Option<Server>, StoreError> {
        Ok(self.servers()?.into_iter().find(|server| server.id == id))
    }

    pub fn arm_conversation(
        &self,
        conversation_id: &str,
        session_id: &str,
        harness: &str,
        host: &str,
        workspace: &str,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE conversation
                SET agentSessionId = ?2, agentHarness = ?3, agentHost = ?4,
                    agentWorkspace = ?5, agentCursor = NULL
             WHERE id = ?1",
            params![
                conversation_id,
                present(session_id),
                present(harness),
                present(host),
                present(workspace)
            ],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn attach_session(
        &mut self,
        session_id: &str,
        host: &str,
        harness: &str,
        workspace: &str,
        model: Option<&str>,
        server_id: Option<&str>,
        now: i64,
    ) -> Result<(String, Option<i64>), StoreError> {
        if let Some(existing) = self
            .armed_conversations()?
            .into_iter()
            .find(|row| row.session_id == session_id && row.host.as_deref() == Some(host))
        {
            return Ok((existing.conversation_id, existing.cursor));
        }

        let title = attach_session_title(workspace, session_id);
        let conversation = Conversation {
            id: format!("conv-{now}"),
            title,
            created_at: now,
            updated_at: now,
            pinned: false,
            server_id: server_id.map(str::to_string),
            model_id: model
                .map(str::trim)
                .filter(|it| !it.is_empty())
                .map(str::to_string),
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        self.create_conversation(&conversation)?;

        let boundary =
            whelk_core::event::SessionEvent::AgentBoundary(whelk_core::event::AgentBoundary {
                armed: true,
                harness: Some(harness.to_string()),
                host: Some(host.to_string()),
                workspace: (!workspace.trim().is_empty()).then(|| workspace.to_string()),
                session_id: Some(session_id.to_string()),
                seeded_from_transcript: false,
            });
        if let Ok(payload) = serde_json::to_string(&boundary) {
            self.append(&conversation.id, boundary.type_tag(), now, &payload)?;
        }
        self.arm_conversation(&conversation.id, session_id, harness, host, workspace)?;
        Ok((conversation.id, None))
    }

    pub fn disarm_conversation(&self, conversation_id: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE conversation
                SET agentSessionId = NULL, agentHarness = NULL, agentHost = NULL,
                    agentWorkspace = NULL, agentCursor = NULL
             WHERE id = ?1",
            params![conversation_id],
        )?;
        Ok(())
    }

    pub fn set_agent_cursor(&self, conversation_id: &str, cursor: i64) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE conversation SET agentCursor = ?2
             WHERE id = ?1 AND (agentCursor IS NULL OR agentCursor < ?2)",
            params![conversation_id, cursor],
        )?;
        Ok(())
    }

    pub fn armed_conversations(&self) -> Result<Vec<ArmedRow>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, agentSessionId, agentHarness, agentHost, agentWorkspace, agentCursor
             FROM conversation WHERE agentSessionId IS NOT NULL",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ArmedRow {
                conversation_id: row.get(0)?,
                session_id: row.get(1)?,
                harness: present_owned(row.get(2)?),
                host: present_owned(row.get(3)?),
                workspace: present_owned(row.get(4)?),
                cursor: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT value FROM setting WHERE key = ?1")?;
        let mut rows = statement.query_map([key], |row| row.get::<_, String>(0))?;
        Ok(rows.next().transpose()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.write_setting(key, value)?;
        if SYNCED_SETTING_KEYS.contains(&key) {
            self.note_sync_fields()?;
        }
        Ok(())
    }

    fn write_setting(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT INTO setting (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn synced_state(&self) -> Result<SyncedState, StoreError> {
        let mut settings = Vec::new();
        for key in SYNCED_SETTING_KEYS {
            if let Some(value) = self.setting(key)? {
                settings.push(SyncedSetting {
                    key: key.to_string(),
                    value,
                });
            }
        }
        let presets = self
            .presets()?
            .into_iter()
            .map(|preset| SyncedPreset {
                id: preset.id,
                name: preset.name,
                system_prompt: preset.system_prompt,
                model_id: preset.model_id,
                connector_ids: preset.connector_ids,
                author: preset.author,
                created_at: preset.created_at,
                origin: preset.origin,
                fingerprint: preset.fingerprint,
                signed_by: preset.signed_by,
                signature: preset.signature,
                exported_at: preset.exported_at,
            })
            .collect();
        let titles = self
            .conversations()?
            .into_iter()
            .filter(|conversation| !conversation.title.trim().is_empty())
            .map(|conversation| SyncedTitle {
                conversation_id: conversation.id,
                title: conversation.title,
            })
            .collect();
        Ok(SyncedState {
            settings,
            presets,
            removed_presets: Vec::new(),
            titles,
        })
    }

    pub fn note_sync_fields_as(&self, device: &str) -> Result<(), StoreError> {
        let ledger = self.setting(SYNC_FIELDS_KEY)?.unwrap_or_default();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as i64)
            .unwrap_or_default();
        if let Some(next) = sync_fields_note(ledger, self.synced_state()?, now, device.to_string())
        {
            self.write_setting(SYNC_FIELDS_KEY, &next)?;
        }
        Ok(())
    }

    fn note_sync_fields(&self) -> Result<(), StoreError> {
        if !self.notes_field_ledger {
            return Ok(());
        }
        let device = Self::local_device_id(self.device_key.as_ref());
        if device.is_empty() {
            return Ok(());
        }
        self.note_sync_fields_as(&device)
    }

    pub fn merge_sync_fields(&mut self, incoming: Vec<FieldWrite>) -> Result<bool, StoreError> {
        let held: std::collections::HashMap<String, Preset> = self
            .presets()?
            .into_iter()
            .map(|preset| (preset.id.clone(), preset))
            .collect();
        let transaction = self.connection.savepoint()?;
        let ledger: String = transaction
            .query_row(
                "SELECT value FROM setting WHERE key = ?1",
                [SYNC_FIELDS_KEY],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or_default();
        let Some(next) = sync_fields_merge(ledger, incoming) else {
            return Ok(false);
        };
        transaction.execute(
            "INSERT INTO setting (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![SYNC_FIELDS_KEY, next],
        )?;
        let state = sync_fields_state(next);
        for setting in state.settings {
            transaction.execute(
                "INSERT INTO setting (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![setting.key, setting.value],
            )?;
        }
        for synced in state.presets {
            let server_id = held
                .get(&synced.id)
                .and_then(|preset| preset.server_id.clone());
            Self::write_preset(
                &transaction,
                &Preset {
                    id: synced.id,
                    name: synced.name,
                    system_prompt: synced.system_prompt,
                    server_id,
                    model_id: synced.model_id,
                    connector_ids: synced.connector_ids,
                    author: synced.author,
                    created_at: synced.created_at,
                    origin: synced.origin,
                    fingerprint: synced.fingerprint,
                    signed_by: synced.signed_by,
                    signature: synced.signature,
                    exported_at: synced.exported_at,
                },
            )?;
        }
        for id in state.removed_presets {
            transaction.execute("DELETE FROM preset WHERE id = ?1", params![id])?;
        }
        for title in state.titles {
            transaction.execute(
                "UPDATE conversation SET title = ?2 WHERE id = ?1",
                params![title.conversation_id, title.title],
            )?;
        }
        transaction.commit()?;
        Ok(true)
    }

    pub fn delete_setting(&self, key: &str) -> Result<(), StoreError> {
        self.connection
            .execute("DELETE FROM setting WHERE key = ?1", params![key])?;
        Ok(())
    }

    pub fn migrate_setting(&self, old_key: &str, new_key: &str) -> Result<(), StoreError> {
        if self.setting(new_key)?.is_some() {
            self.delete_setting(old_key)?;
            return Ok(());
        }
        if let Some(value) = self.setting(old_key)? {
            self.set_setting(new_key, &value)?;
            self.delete_setting(old_key)?;
        }
        Ok(())
    }

    pub fn mention_grants(&self) -> Result<Vec<MentionGrant>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, name, token, grantedAt FROM mentionGrant ORDER BY grantedAt")?;
        let rows = statement.query_map([], |row| {
            Ok(MentionGrant {
                id: row.get(0)?,
                name: row.get(1)?,
                token: row.get(2)?,
                granted_at: row.get(3)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    pub fn add_mention_grant(&self, grant: &MentionGrant) -> Result<(), StoreError> {
        let held = self.connection.execute(
            "UPDATE mentionGrant SET name = ?2, token = ?3 WHERE id = ?1",
            params![grant.id, grant.name, grant.token],
        )?;
        if held > 0 {
            return Ok(());
        }
        self.connection.execute(
            "INSERT INTO mentionGrant (id, name, token, grantedAt) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(token) DO UPDATE SET name = excluded.name",
            params![grant.id, grant.name, grant.token, grant.granted_at],
        )?;
        Ok(())
    }

    pub fn remove_mention_grant(&self, id: &str) -> Result<(), StoreError> {
        self.connection
            .execute("DELETE FROM mentionGrant WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn servers(&self) -> Result<Vec<Server>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, baseUrl, kind, dialect, defaultModel, hasApiKey, createdAt,
                    workspace, cachedModels, sharedFrom
             FROM server ORDER BY createdAt",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Server {
                id: row.get(0)?,
                name: row.get(1)?,
                base_url: row.get(2)?,
                kind: row.get(3)?,
                dialect: row.get(4)?,
                default_model: row.get(5)?,
                has_api_key: row.get::<_, i64>(6)? != 0,
                created_at: row.get(7)?,
                workspace: row.get(8)?,
                cached_models_json: row.get(9)?,
                shared_from: row.get(10)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn upsert_server(&self, server: &Server) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT INTO server
                (id, name, baseUrl, kind, dialect, defaultModel, hasApiKey, createdAt,
                 workspace, cachedModels, sharedFrom)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                baseUrl = excluded.baseUrl,
                kind = excluded.kind,
                dialect = excluded.dialect,
                defaultModel = excluded.defaultModel,
                workspace = excluded.workspace,
                cachedModels = excluded.cachedModels,
                hasApiKey = excluded.hasApiKey,
                sharedFrom = excluded.sharedFrom",
            params![
                server.id,
                server.name,
                server.base_url,
                server.kind,
                server.dialect,
                server.default_model,
                server.has_api_key as i64,
                server.created_at,
                server.workspace,
                server.cached_models_json,
                server.shared_from,
            ],
        )?;
        Ok(())
    }

    pub fn remove_server(&self, id: &str) -> Result<(), StoreError> {
        self.connection
            .execute("DELETE FROM server WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn presets(&self) -> Result<Vec<Preset>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, systemPrompt, serverId, modelId, connectorIds, author,
                    createdAt, origin, fingerprint, signedBy, signature, exportedAt
             FROM preset ORDER BY createdAt DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Preset {
                id: row.get(0)?,
                name: row.get(1)?,
                system_prompt: row.get(2)?,
                server_id: row.get(3)?,
                model_id: row.get(4)?,
                connector_ids: serde_json::from_str::<Vec<String>>(&row.get::<_, String>(5)?)
                    .unwrap_or_default(),
                author: row.get(6)?,
                created_at: row.get(7)?,
                origin: row.get(8)?,
                fingerprint: row.get(9)?,
                signed_by: row.get(10)?,
                signature: row.get(11)?,
                exported_at: row.get(12)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    pub fn upsert_preset(&self, preset: &Preset) -> Result<(), StoreError> {
        Self::write_preset(&self.connection, preset)?;
        self.note_sync_fields()
    }

    fn write_preset(connection: &Connection, preset: &Preset) -> Result<(), StoreError> {
        connection.execute(
            "INSERT INTO preset
                (id, name, systemPrompt, serverId, modelId, connectorIds, author,
                 createdAt, origin, fingerprint, signedBy, signature, exportedAt)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                systemPrompt = excluded.systemPrompt,
                serverId = excluded.serverId,
                modelId = excluded.modelId,
                connectorIds = excluded.connectorIds,
                author = excluded.author,
                origin = excluded.origin,
                fingerprint = excluded.fingerprint,
                signedBy = excluded.signedBy,
                signature = excluded.signature,
                exportedAt = excluded.exportedAt",
            params![
                preset.id,
                preset.name,
                preset.system_prompt,
                preset.server_id,
                preset.model_id,
                serde_json::to_string(&preset.connector_ids).unwrap_or_else(|_| "[]".to_string()),
                preset.author,
                preset.created_at,
                preset.origin,
                preset.fingerprint,
                preset.signed_by,
                preset.signature,
                preset.exported_at,
            ],
        )?;
        Ok(())
    }

    pub fn remove_preset(&self, id: &str) -> Result<(), StoreError> {
        self.connection
            .execute("DELETE FROM preset WHERE id = ?1", params![id])?;
        self.note_sync_fields()
    }

    pub fn project_for(&self, conversation_id: &str) -> Result<Option<String>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT projectId FROM conversation WHERE id = ?1")?;
        let mut rows =
            statement.query_map([conversation_id], |row| row.get::<_, Option<String>>(0))?;
        Ok(rows.next().transpose()?.flatten())
    }

    pub fn set_project(
        &self,
        conversation_id: &str,
        project_id: Option<&str>,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE conversation SET projectId = ?2 WHERE id = ?1",
            params![conversation_id, project_id],
        )?;
        Ok(())
    }

    pub fn project_files(&self, project_id: &str) -> Result<Vec<ProjectFile>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, projectId, filename, content, createdAt
             FROM projectFile WHERE projectId = ?1 ORDER BY createdAt, filename",
        )?;
        let rows = statement.query_map([project_id], |row| {
            Ok(ProjectFile {
                id: row.get(0)?,
                project_id: row.get(1)?,
                filename: row.get(2)?,
                content: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn add_project_file(&self, file: &ProjectFile) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT OR REPLACE INTO projectFile (id, projectId, filename, content, createdAt)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                file.id,
                file.project_id,
                file.filename,
                file.content,
                file.created_at
            ],
        )?;
        Ok(())
    }

    pub fn remove_project_file(&self, id: &str) -> Result<(), StoreError> {
        self.connection
            .execute("DELETE FROM projectFile WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn projects(&self) -> Result<Vec<Project>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, systemPrompt, createdAt, workspace FROM project ORDER BY createdAt DESC",
        )?;
        let rows = statement.query_map([], Self::project_row)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    fn project_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Project> {
        Ok(Project {
            id: row.get(0)?,
            name: row.get(1)?,
            system_prompt: row.get(2)?,
            created_at: row.get(3)?,
            workspace: row.get(4)?,
        })
    }

    pub fn import_archive(
        &mut self,
        projects: &[Project],
        servers: &[Server],
        conversations: &[ArchivedRow],
    ) -> Result<(), StoreError> {
        let device_key = self.device_key.clone();
        let transaction = self.connection.savepoint()?;
        for project in projects {
            transaction.execute(
                "INSERT INTO project (id, name, systemPrompt, createdAt, workspace)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    project.id,
                    project.name,
                    project.system_prompt,
                    project.created_at,
                    project.workspace
                ],
            )?;
        }
        for server in servers {
            transaction.execute(
                "INSERT INTO server
                    (id, name, baseUrl, kind, dialect, defaultModel, hasApiKey,
                     workspace, cachedModels, createdAt, sharedFrom)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    server.id,
                    server.name,
                    server.base_url,
                    server.kind,
                    server.dialect,
                    server.default_model,
                    server.has_api_key as i64,
                    server.workspace,
                    server.cached_models_json,
                    server.created_at,
                    server.shared_from,
                ],
            )?;
        }
        for (conversation, project, events) in conversations {
            transaction.execute(
                "INSERT INTO conversation
                    (id, title, createdAt, updatedAt, pinned, serverId, modelId, systemPrompt,
                     reasoningEffort, presetConnectorIds)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    conversation.id,
                    conversation.title,
                    conversation.created_at,
                    conversation.updated_at,
                    conversation.pinned as i64,
                    conversation.server_id,
                    conversation.model_id,
                    conversation.system_prompt,
                    conversation.reasoning_effort,
                    serde_json::to_string(&conversation.preset_connector_ids)
                        .unwrap_or_else(|_| "[]".to_string()),
                ],
            )?;
            for (seq, (kind, payload, timestamp)) in events.iter().enumerate() {
                let chain = Self::chain_after(
                    &transaction,
                    &conversation.id,
                    "",
                    seq as i64,
                    *timestamp,
                    kind,
                    payload,
                )?;
                transaction.execute(
                    "INSERT INTO event
                        (conversationId, seq, timestamp, schemaVersion, type, payload, chain)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        conversation.id,
                        seq as i64,
                        timestamp,
                        EVENT_SCHEMA_VERSION,
                        kind,
                        payload,
                        chain
                    ],
                )?;
                Self::seal_in(
                    &transaction,
                    device_key.as_ref(),
                    &conversation.id,
                    seq as i64,
                    kind,
                    &chain,
                )?;
            }
            if let Some(index) = project {
                let Some(row) = projects.get(*index) else {
                    continue;
                };
                transaction.execute(
                    "UPDATE conversation SET projectId = ?2 WHERE id = ?1",
                    params![conversation.id, row.id],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn upsert_project(&self, project: &Project) -> Result<(), StoreError> {
        self.connection.execute(
            "INSERT INTO project (id, name, systemPrompt, createdAt, workspace)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                systemPrompt = excluded.systemPrompt,
                workspace = excluded.workspace",
            params![
                project.id,
                project.name,
                project.system_prompt,
                project.created_at,
                project.workspace
            ],
        )?;
        Ok(())
    }

    pub fn create_conversation_in_project(
        &mut self,
        conversation: &Conversation,
        project_id: &str,
    ) -> Result<(), StoreError> {
        let transaction = self.connection.savepoint()?;
        transaction.execute(
            "INSERT INTO conversation
                (id, title, createdAt, updatedAt, pinned, serverId, modelId, systemPrompt,
                 reasoningEffort, presetConnectorIds)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                conversation.id,
                conversation.title,
                conversation.created_at,
                conversation.updated_at,
                conversation.pinned as i64,
                conversation.server_id,
                conversation.model_id,
                conversation.system_prompt,
                conversation.reasoning_effort,
                serde_json::to_string(&conversation.preset_connector_ids)
                    .unwrap_or_else(|_| "[]".to_string()),
            ],
        )?;
        transaction.execute(
            "UPDATE conversation SET projectId = ?2 WHERE id = ?1",
            params![conversation.id, project_id],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn remove_project(&mut self, id: &str) -> Result<(), StoreError> {
        let transaction = self.connection.savepoint()?;
        transaction.execute(
            "UPDATE conversation SET projectId = NULL WHERE projectId = ?1",
            params![id],
        )?;
        transaction.execute("DELETE FROM projectFile WHERE projectId = ?1", params![id])?;
        transaction.execute("DELETE FROM project WHERE id = ?1", params![id])?;
        transaction.commit()?;
        Ok(())
    }

    pub fn events(&self, conversation_id: &str) -> Result<Vec<StoredEvent>, StoreError> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT seq, timestamp, payload FROM event WHERE conversationId = ?1 ORDER BY {}",
            whelk_core::merge::MERGE_ORDER_SQL
        ))?;
        let rows = statement.query_map(params![conversation_id], |row| {
            Ok(StoredEvent {
                seq: row.get(0)?,
                timestamp: row.get(1)?,
                payload: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn waiting_logs(&self) -> Result<Vec<whelk_core::waiting::SessionLog>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, title FROM conversation WHERE id IN \
             (SELECT conversationId FROM event WHERE type = 'permission_request')",
        )?;
        let candidates = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        candidates
            .into_iter()
            .map(|(conversation_id, title)| {
                let events = self
                    .events(&conversation_id)?
                    .into_iter()
                    .map(|row| {
                        serde_json::from_str(&row.payload)
                            .ok()
                            .map(|event| (Some(row.timestamp), event))
                    })
                    .collect();
                Ok(whelk_core::waiting::SessionLog {
                    conversation_id,
                    title,
                    events,
                })
            })
            .collect()
    }

    pub fn events_after(
        &self,
        conversation_id: &str,
        after_seq: i64,
    ) -> Result<Vec<StoredEvent>, StoreError> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT seq, timestamp, payload FROM event WHERE conversationId = ?1 AND seq > ?2 \
             ORDER BY {}",
            whelk_core::merge::MERGE_ORDER_SQL
        ))?;
        let rows = statement.query_map(params![conversation_id, after_seq], |row| {
            Ok(StoredEvent {
                seq: row.get(0)?,
                timestamp: row.get(1)?,
                payload: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn event_count(&self, conversation_id: &str) -> Result<usize, StoreError> {
        let count: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM event WHERE conversationId = ?1",
            params![conversation_id],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as usize)
    }
}

pub const DEFAULT_SYSTEM_PROMPT_KEY: &str = "defaultSystemPrompt";
pub const SYNC_FIELDS_KEY: &str = "sync.fields";

pub const TEAM_POLICY_KEY: &str = "app.whelk.team-policy";

pub const MANAGED_POLICY_KEY: &str = "app.whelk.managed-policy";

impl Store {
    pub fn roster_policy(&self) -> Option<whelk_core::policy::TeamPolicy> {
        self.setting(TEAM_POLICY_KEY)
            .ok()
            .flatten()
            .map(whelk_core::policy::decode_policy)
    }

    pub fn managed_policy(
        &self,
        now: i64,
        roots: &[whelk_core::managed_policy::TrustedRoot],
    ) -> Option<whelk_core::managed_policy::ManagedPolicy> {
        whelk_core::managed_policy::managed_policy_in_force(
            self.setting(MANAGED_POLICY_KEY).ok().flatten(),
            now,
            roots.to_vec(),
        )
    }

    pub fn effective_team_policy(
        &self,
        now: i64,
        roots: &[whelk_core::managed_policy::TrustedRoot],
    ) -> whelk_core::policy::TeamPolicy {
        whelk_core::managed_policy::effective_team_policy(
            self.roster_policy(),
            self.managed_policy(now, roots),
            now,
        )
    }

    pub fn adopt_managed_policy(
        &self,
        answers: Vec<Option<String>>,
        now: i64,
        roots: &[whelk_core::managed_policy::TrustedRoot],
    ) -> Result<(), StoreError> {
        let stored = self.setting(MANAGED_POLICY_KEY)?;
        let answers = if answers.is_empty() {
            vec![None]
        } else {
            answers
        };
        let held = answers.into_iter().fold(stored.clone(), |held, answer| {
            whelk_core::managed_policy::managed_policy_after(held, answer, now, roots.to_vec())
        });
        match held {
            Some(signed) if Some(&signed) != stored.as_ref() => {
                self.set_setting(MANAGED_POLICY_KEY, &signed)
            }
            Some(_) => Ok(()),
            None if stored.is_some() => self.delete_setting(MANAGED_POLICY_KEY),
            None => Ok(()),
        }
    }

    pub fn prune_past_retention(
        &self,
        policy: &whelk_core::policy::TeamPolicy,
        now_ms: i64,
    ) -> Result<Vec<String>, StoreError> {
        match whelk_core::policy::policy_retention_cutoff_ms(policy.clone(), now_ms) {
            Some(cutoff) => self.prune_conversations_before(cutoff),
            None => Ok(Vec::new()),
        }
    }
}

impl Store {
    pub fn system_prompt_for(&self, conversation_id: &str) -> Result<Option<String>, StoreError> {
        let Some(conversation) = self.conversation_by_id(conversation_id)? else {
            return Ok(None);
        };

        let mut parts = whelk_core::system_prompt::SystemPromptParts {
            conversation: conversation.system_prompt,
            app_default: self.setting(DEFAULT_SYSTEM_PROMPT_KEY)?,
            ..Default::default()
        };

        if let Some(project_id) = self.project_for(conversation_id)? {
            if let Some(project) = self.project_by_id(&project_id)? {
                parts.project = Some(project.system_prompt);
                parts.files = self
                    .project_files(&project_id)?
                    .into_iter()
                    .map(|file| whelk_core::system_prompt::PinnedFile {
                        filename: file.filename,
                        content: file.content,
                    })
                    .collect();
            }
        }

        Ok(whelk_core::system_prompt::compose_system_prompt(parts))
    }
}

pub fn attach_session_title(workspace: &str, session_id: &str) -> String {
    let name = workspace
        .trim()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");
    if name.is_empty() {
        session_id.to_string()
    } else {
        name.to_string()
    }
}

#[cfg(test)]
mod hygiene_tests {
    use super::*;

    fn temp_db(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "whelk-record-hygiene-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir.join("record.sqlite")
    }

    #[test]
    fn a_sixty_four_hex_key_is_a_raw_key() {
        let path = temp_db("keyform");
        let key = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        // A 64 hex character key is a raw key, so SQLCipher skips PBKDF2
        // (WHK-1584). The record opens again with the same key.
        drop(Store::open(&path, key).expect("opens with the raw key"));
        drop(Store::open(&path, key).expect("opens again with the raw key"));
        // A key that is not a raw key is a passphrase, and this one is wrong, so
        // it does not open the record.
        assert!(matches!(
            Store::open(&path, "a short passphrase"),
            Err(StoreError::KeyRejected)
        ));
    }

    #[test]
    fn a_record_stamped_by_a_newer_build_is_refused_and_keeps_its_stamp() {
        let path = temp_db("newer");
        let key = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
        {
            let store = Store::open(&path, key).expect("opens");
            store
                .connection
                .pragma_update(None, "user_version", DATABASE_VERSION + 5)
                .expect("stamp a future version");
        }
        assert!(matches!(
            Store::open(&path, key),
            Err(StoreError::NewerThanThisBuild { record, build })
                if record == DATABASE_VERSION + 5 && build == DATABASE_VERSION
        ));
        let connection = rusqlite::Connection::open(&path).expect("opens");
        crate::store::set_raw_key(&connection, "key", key.as_bytes()).expect("raw key");
        let version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("user_version");
        assert_eq!(version, DATABASE_VERSION + 5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> Store {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!("whelk-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("{name}-{unique}.sqlite"));
        let _ = std::fs::remove_file(&path);
        Store::open(&path, "test-key").expect("opens")
    }

    fn conversation(id: &str) -> Conversation {
        Conversation {
            id: id.to_string(),
            title: "A conversation".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        }
    }

    #[test]
    fn retention_prunes_each_conversation_older_than_the_cutoff_and_keeps_the_rest() {
        let store = store("retention");
        for (id, updated_at, pinned) in [
            ("old", 100, false),
            ("old-pinned", 200, true),
            ("new", 900, false),
        ] {
            store
                .create_conversation(&Conversation {
                    updated_at,
                    pinned,
                    ..conversation(id)
                })
                .expect("create");
        }
        let mut pruned = store.prune_conversations_before(500).expect("prune");
        pruned.sort();
        assert_eq!(pruned, vec!["old".to_string(), "old-pinned".to_string()]);
        let left: Vec<String> = store
            .conversations()
            .expect("list")
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(left, vec!["new".to_string()]);
        assert!(store
            .prune_conversations_before(500)
            .expect("again")
            .is_empty());
    }

    #[test]
    fn a_renamed_conversation_title_syncs_to_another_device() {
        let a = store("sync-title-a");
        a.create_conversation(&conversation("c1"))
            .expect("create on a");
        a.rename_conversation("c1", "Tides").expect("rename");
        a.note_sync_fields_as("device-a").expect("note");
        let ledger = a
            .setting(SYNC_FIELDS_KEY)
            .expect("read")
            .unwrap_or_default();
        let writes =
            whelk_core::field_sync::sync_fields_unpushed(ledger, "device-a".to_string(), 0);
        assert!(
            writes
                .iter()
                .any(|w| w.scope == "conversation" && w.field == "title" && w.value == "Tides"),
            "the title is an outgoing field write"
        );

        let mut b = store("sync-title-b");
        b.create_conversation(&conversation("c1"))
            .expect("create on b");
        b.merge_sync_fields(writes).expect("merge into b");
        let title = b
            .conversations()
            .expect("list")
            .into_iter()
            .find(|c| c.id == "c1")
            .map(|c| c.title);
        assert_eq!(title.as_deref(), Some("Tides"), "the title arrived on b");
    }

    #[test]
    fn a_title_that_arrives_before_its_conversation_names_it_when_the_events_land() {
        let a = store("sync-title-first-a");
        a.create_conversation(&conversation("c1"))
            .expect("create on a");
        a.rename_conversation("c1", "Tides").expect("rename");
        a.create_conversation(&conversation("c2"))
            .expect("create on a");
        a.rename_conversation("c2", "Mine").expect("rename");
        a.note_sync_fields_as("device-a").expect("note");
        let ledger = a
            .setting(SYNC_FIELDS_KEY)
            .expect("read")
            .unwrap_or_default();
        let writes =
            whelk_core::field_sync::sync_fields_unpushed(ledger, "device-a".to_string(), 0);

        let mut b = store("sync-title-first-b");
        b.create_conversation(&conversation("c2"))
            .expect("create on b");
        b.merge_sync_fields(writes).expect("merge into b");
        b.rename_conversation("c2", "Kept").expect("rename on b");
        let pulled = |id: &str| RemoteEvent {
            conversation_id: id.into(),
            device: "device-a".into(),
            seq: 1,
            timestamp: 1_701,
            event_type: "message_delta".into(),
            payload: "e1".into(),
            chain: String::new(),
        };
        b.apply_remote_events(&[pulled("c1"), pulled("c2")])
            .expect("apply");
        let title = |id: &str| b.conversation_by_id(id).expect("read").map(|c| c.title);
        assert_eq!(title("c1").as_deref(), Some("Tides"));
        assert_eq!(
            title("c2").as_deref(),
            Some("Kept"),
            "a title the device holds is not replaced"
        );
    }

    #[test]
    fn an_old_passphrase_record_migrates_to_a_raw_key_with_no_data_loss() {
        let directory = std::env::temp_dir().join(format!(
            "whelk-rekey-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
        ));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join("record.sqlite");
        let key = *b"00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

        // An older build wrote this record with a passphrase key, so SQLCipher
        // ran PBKDF2 on the 64 hex characters. Give it a whelk schema and a
        // setting.
        {
            let connection = Connection::open(&path).expect("opens");
            key_connection(&connection, &key).expect("passphrase key");
            crate::adopt::prepare(&connection, Origin::Rust).expect("prepares");
            connection
                .execute(
                    "INSERT INTO setting (key, value) VALUES ('probe', 'kept')",
                    [],
                )
                .expect("writes a setting");
        }

        // The raw key alone does not open the old format before the migration.
        {
            let connection = Connection::open(&path).expect("opens");
            set_raw_key(&connection, "key", &key).expect("raw key");
            assert!(
                !key_opens(&connection).expect("probe"),
                "the raw key must not open the passphrase record before migration"
            );
        }

        // The writer opens the record, adopts it, then migrates it to the raw key.
        {
            let store = Store::open_keyed(&path, &key, Origin::Rust).expect("migrates");
            assert_eq!(
                store.setting("probe").expect("reads").as_deref(),
                Some("kept"),
                "the setting survives the migration"
            );
        }

        // The record is now raw-keyed: the raw key opens it, the passphrase does
        // not, and a reader opens it and reads the setting.
        {
            let connection = Connection::open(&path).expect("opens");
            set_raw_key(&connection, "key", &key).expect("raw key");
            assert!(
                key_opens(&connection).expect("probe"),
                "the raw key opens the migrated record"
            );
        }
        {
            let connection = Connection::open(&path).expect("opens");
            assert!(
                key_connection(&connection, &key).is_err(),
                "the passphrase no longer opens the migrated record"
            );
        }
        let reader = Store::open_reader(&path, &key).expect("reader opens raw");
        assert_eq!(
            reader.setting("probe").expect("reads").as_deref(),
            Some("kept"),
        );

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn continuing_on_another_route_moves_the_conversation_there() {
        let store = store("route-move");
        store
            .create_conversation(&conversation("c1"))
            .expect("creates");
        assert!(store
            .set_conversation_route("c1", "runtime", "qwen3")
            .expect("moves"));
        let moved = store
            .conversation_by_id("c1")
            .expect("reads")
            .expect("exists");
        assert_eq!(moved.server_id.as_deref(), Some("runtime"));
        assert_eq!(moved.model_id.as_deref(), Some("qwen3"));
        assert!(!store
            .set_conversation_route("gone", "runtime", "qwen3")
            .expect("runs"));
    }

    #[test]
    fn last_activity_follows_the_turn_time_and_a_streamed_replay_never_bumps_it() {
        let mut store = store("last-activity");
        store
            .create_conversation(&conversation("c1"))
            .expect("creates");

        store.append("c1", "message_end", 1000, "{}").expect("turn");
        let after_turn = store
            .conversation_by_id("c1")
            .expect("reads")
            .expect("exists");
        assert_eq!(after_turn.updated_at, 1000);

        store
            .append("c1", "message_delta", 9_999_999, "{}")
            .expect("delta");
        let after_delta = store
            .conversation_by_id("c1")
            .expect("reads")
            .expect("exists");
        assert_eq!(
            after_delta.updated_at, 1000,
            "a streamed delta must not touch last-activity"
        );

        store
            .append("c1", "message_end", 500, "{}")
            .expect("replay");
        let after_replay = store
            .conversation_by_id("c1")
            .expect("reads")
            .expect("exists");
        assert_eq!(
            after_replay.updated_at, 500,
            "last-activity follows the event timestamp, not wall-clock, so a reconnect replay cannot bump it to now"
        );
    }

    #[test]
    fn repairing_an_interrupted_turn_keeps_its_last_activity_and_its_place() {
        let mut store = store("repair-last-activity");
        store
            .create_conversation(&conversation("c1"))
            .expect("creates");
        store
            .append(
                "c1",
                "message_start",
                1000,
                r#"{"type":"message_start","message_id":"a","role":"assistant"}"#,
            )
            .expect("start");
        store
            .append(
                "c1",
                "message_delta",
                1000,
                r#"{"type":"message_delta","message_id":"a","channel":"text","text":"par"}"#,
            )
            .expect("delta");

        store
            .create_conversation(&conversation("c2"))
            .expect("creates");
        store
            .append(
                "c2",
                "message_end",
                2000,
                r#"{"type":"message_end","message_id":"b","stop_reason":"natural"}"#,
            )
            .expect("c2 end");
        store
            .append("c2", "done", 2000, r#"{"type":"done"}"#)
            .expect("c2 done");

        let unrepaired = store
            .repair_interrupted("cut off", "no reply", None, 9_999_999)
            .expect("repairs");
        assert!(
            unrepaired.is_empty(),
            "the log decodes, so repair closes it"
        );

        let repaired = store
            .conversation_by_id("c1")
            .expect("reads")
            .expect("exists");
        assert_eq!(
            repaired.updated_at, 1000,
            "repair stamps the terminal events at the last real activity, not wall-clock now, so the sidebar time does not move"
        );
        let payloads: Vec<String> = store
            .events("c1")
            .expect("events")
            .into_iter()
            .map(|row| row.payload)
            .collect();
        assert!(
            payloads
                .iter()
                .any(|payload| payload.contains(r#""type":"done""#)),
            "the turn now rests on a tail the fold accepts: {payloads:?}"
        );

        let order: Vec<String> = store
            .conversations()
            .expect("reads")
            .into_iter()
            .map(|row| row.id)
            .collect();
        assert_eq!(
            order.first().map(String::as_str),
            Some("c2"),
            "a repaired conversation keeps its place in the sort: {order:?}"
        );
    }

    fn arm_boundary(store: &Store, id: &str) -> whelk_core::event::AgentBoundary {
        store
            .events(id)
            .expect("events")
            .iter()
            .filter_map(|event| serde_json::from_str(&event.payload).ok())
            .find_map(|event| match event {
                whelk_core::event::SessionEvent::AgentBoundary(boundary) => Some(boundary),
                _ => None,
            })
            .expect("the arm divider landed in the log")
    }

    #[test]
    fn attach_session_dedupes_and_resumes_from_the_cursor() {
        let mut store = store("attach-session");

        let (first, cursor) = store
            .attach_session(
                "ses_1",
                "http://hub.local",
                "whelk_daemon",
                "/src/whelk",
                Some("m"),
                None,
                5,
            )
            .expect("attaches");
        assert_eq!(cursor, None, "a fresh attach replays from the start");
        let armed = store.armed_conversations().expect("reads");
        assert_eq!(armed.len(), 1);
        assert_eq!(armed[0].session_id, "ses_1");
        assert_eq!(armed[0].conversation_id, first);
        let conversation = store
            .conversation_by_id(&first)
            .expect("reads")
            .expect("row");
        assert_eq!(
            conversation.title, "whelk",
            "the title is the workspace basename"
        );

        let boundary = arm_boundary(&store, &first);
        assert!(boundary.armed);
        assert_eq!(
            boundary.workspace.as_deref(),
            Some("/src/whelk"),
            "a named workspace still lands in the append-only boundary"
        );
        assert_eq!(
            armed[0].workspace.as_deref(),
            Some("/src/whelk"),
            "and in the row a client reads on resume"
        );
        assert_eq!(boundary.session_id.as_deref(), Some("ses_1"));

        store.set_agent_cursor(&first, 9).expect("cursor advances");
        let (again, resume) = store
            .attach_session(
                "ses_1",
                "http://hub.local",
                "whelk_daemon",
                "/src/whelk",
                Some("m"),
                None,
                6,
            )
            .expect("re-attaches");
        assert_eq!(again, first, "a second attach reuses the conversation");
        assert_eq!(
            resume,
            Some(9),
            "a second attach resumes from the cursor, never replaying"
        );
        assert_eq!(store.armed_conversations().expect("reads").len(), 1);
    }

    #[test]
    fn attach_session_titles_an_empty_workspace_by_session_id() {
        let mut store = store("attach-empty-ws");
        let (id, _) = store
            .attach_session(
                "ses_2",
                "http://hub.local",
                "whelk_daemon",
                "",
                None,
                None,
                5,
            )
            .expect("attaches");
        let conversation = store.conversation_by_id(&id).expect("reads").expect("row");
        assert_eq!(
            conversation.title, "ses_2",
            "an empty workspace titles by session id, matching the picker row"
        );

        let armed = store.armed_conversations().expect("reads");
        assert_eq!(
            armed[0].workspace, None,
            "a blank workspace stays unset in the row rather than being invented as ~"
        );
        assert_eq!(
            arm_boundary(&store, &id).workspace,
            None,
            "the append-only boundary must not record a workspace the server never named"
        );
    }

    #[test]
    fn an_appended_event_reads_back_in_order() {
        let mut store = store("append-order");
        store.create_conversation(&conversation("c1")).expect("row");
        assert_eq!(store.append("c1", "message_start", 10, "{}").unwrap(), 0);
        assert_eq!(store.append("c1", "message_delta", 11, "{}").unwrap(), 1);
        assert_eq!(store.append("c1", "message_end", 12, "{}").unwrap(), 2);
        let events = store.events("c1").expect("events");
        assert_eq!(
            events.iter().map(|e| e.seq).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
    }

    #[test]
    fn the_preset_and_project_tables_match_the_other_clients() {
        let store = store("preset-columns");
        let columns = |table: &str| -> Vec<String> {
            let mut statement = store
                .connection
                .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
                .expect("pragma");
            let rows = statement
                .query_map([], |row| row.get::<_, String>(0))
                .expect("query");
            rows.collect::<Result<Vec<_>, _>>().expect("columns")
        };
        assert_eq!(
            columns("preset"),
            vec![
                "id",
                "name",
                "systemPrompt",
                "serverId",
                "modelId",
                "connectorIds",
                "author",
                "createdAt",
                "origin",
                "fingerprint",
                "signedBy",
                "signature",
                "exportedAt",
            ]
        );
        assert_eq!(
            columns("project"),
            vec!["id", "name", "systemPrompt", "createdAt", "workspace"]
        );
        assert_eq!(
            columns("projectFile"),
            vec!["id", "projectId", "filename", "content", "createdAt"]
        );
    }

    #[test]
    fn a_conversation_started_in_a_project_is_linked_to_it() {
        let mut store = store("project-start");
        let project = Project {
            id: "proj-1".to_string(),
            name: "Whelk".to_string(),
            system_prompt: "Read the diff whole.".to_string(),
            created_at: 1,
            workspace: None,
        };
        store.upsert_project(&project).expect("writes");

        let conversation = Conversation {
            id: "conv-1".to_string(),
            title: project.name.clone(),
            created_at: 2,
            updated_at: 2,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        store
            .create_conversation_in_project(&conversation, &project.id)
            .expect("creates");

        assert_eq!(
            store.project_for(&conversation.id).expect("reads"),
            Some(project.id),
            "a conversation named after a project and left outside it composes with nothing"
        );
        assert_eq!(store.conversations().expect("reads").len(), 1);
    }

    #[test]
    fn deleting_a_project_keeps_its_conversations_and_clears_the_link() {
        let mut store = store("project-delete");
        let project = Project {
            id: "proj-1".to_string(),
            name: "Whelk".to_string(),
            system_prompt: "Read the diff whole.".to_string(),
            created_at: 1,
            workspace: None,
        };
        store.upsert_project(&project).expect("writes");
        store
            .add_project_file(&ProjectFile {
                id: "pf-1".to_string(),
                project_id: project.id.clone(),
                filename: "ARCHITECTURE.md".to_string(),
                content: "the event model".to_string(),
                created_at: 2,
            })
            .expect("pins");
        let conversation = Conversation {
            id: "conv-1".to_string(),
            title: "In the project".to_string(),
            created_at: 3,
            updated_at: 3,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        store.create_conversation(&conversation).expect("creates");
        store
            .set_project(&conversation.id, Some(&project.id))
            .expect("links");
        assert_eq!(
            store.project_for(&conversation.id).expect("reads"),
            Some(project.id.clone())
        );

        store.remove_project(&project.id).expect("removes");

        assert!(store.projects().expect("reads").is_empty());
        assert!(
            store.project_files(&project.id).expect("reads").is_empty(),
            "the files go with it, or they are context nothing names"
        );
        assert_eq!(
            store.project_for(&conversation.id).expect("reads"),
            None,
            "a link to a project that is gone asks for a prompt nothing can answer"
        );
        assert_eq!(
            store.conversations().expect("reads").len(),
            1,
            "the conversation is the record of what happened, and a project is a label on it"
        );
    }

    #[test]
    fn a_preset_reads_back_with_its_provenance() {
        let store = store("preset-roundtrip");
        let preset = Preset {
            id: "p1".to_string(),
            name: "Reviewer".to_string(),
            system_prompt: "Be exact.".to_string(),
            server_id: None,
            model_id: Some("qwen3-coder".to_string()),
            connector_ids: vec!["github".to_string(), "weather".to_string()],
            author: Some("Duncan".to_string()),
            created_at: 10,
            origin: Some(whelk_core::preset::preset_origin_wire(
                whelk_core::preset::PresetOrigin::Url,
            )),
            fingerprint: Some("abc123".to_string()),
            signed_by: Some("team".to_string()),
            signature: Some("sig".to_string()),
            exported_at: Some(99),
        };
        store.upsert_preset(&preset).expect("write");
        let read = store.presets().expect("read");
        assert_eq!(read, vec![preset.clone()]);

        let renamed = Preset {
            name: "Reviewer II".to_string(),
            ..preset
        };
        store.upsert_preset(&renamed).expect("write");
        let read = store.presets().expect("read");
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].name, "Reviewer II");
        assert_eq!(read[0].exported_at, Some(99));

        store.remove_preset("p1").expect("remove");
        assert!(store.presets().expect("read").is_empty());
    }

    #[test]
    fn seq_starts_again_for_each_conversation() {
        let mut store = store("per-conversation-seq");
        store.create_conversation(&conversation("c1")).expect("row");
        store.create_conversation(&conversation("c2")).expect("row");
        store.append("c1", "message_start", 1, "{}").unwrap();
        store.append("c1", "message_end", 2, "{}").unwrap();
        assert_eq!(store.append("c2", "message_start", 3, "{}").unwrap(), 0);
    }

    #[test]
    fn an_append_touches_the_conversation() {
        let mut store = store("touches");
        store.create_conversation(&conversation("c1")).expect("row");
        store.append("c1", "message_start", 99, "{}").unwrap();
        let listed = store.conversations().expect("list");
        assert_eq!(listed[0].updated_at, 99);
    }

    #[test]
    fn the_next_seq_and_the_merged_read_do_not_walk_the_conversation() {
        let mut store = store("seq-index");
        store.create_conversation(&conversation("c1")).expect("row");
        let rows: Vec<(String, String)> = (0..2_000)
            .map(|_| ("message_delta".to_string(), "{}".to_string()))
            .collect();
        store.append_batch("c1", 1, &rows).expect("appends");
        let cost = |sql: &str, status: rusqlite::StatementStatus| {
            let mut statement = store.connection.prepare(sql).expect("prepares");
            statement
                .query_map(["c1"], |_| Ok(()))
                .expect("runs")
                .for_each(drop);
            statement.get_status(status)
        };
        let next_seq = "SELECT COALESCE(MAX(seq), -1) + 1 FROM event WHERE conversationId = ?1";
        assert!(cost(next_seq, rusqlite::StatementStatus::VmStep) < 100);
        let merged = format!(
            "SELECT seq FROM event WHERE conversationId = ?1 ORDER BY {}",
            whelk_core::merge::MERGE_ORDER_SQL
        );
        assert_eq!(cost(&merged, rusqlite::StatementStatus::Sort), 0);
    }

    #[test]
    fn a_streamed_delta_leaves_the_conversation_row_alone() {
        let mut store = store("delta-touches");
        store.create_conversation(&conversation("c1")).expect("row");
        store.append("c1", "message_start", 10, "{}").unwrap();
        store.append("c1", "message_delta", 20, "{}").unwrap();
        store
            .append_batch("c1", 30, &[("tool_call_output".into(), "{}".into())])
            .unwrap();
        assert_eq!(store.conversations().expect("list")[0].updated_at, 10);
        store.append("c1", "message_end", 40, "{}").unwrap();
        assert_eq!(store.conversations().expect("list")[0].updated_at, 40);
    }

    #[test]
    fn an_unreadable_file_names_both_causes_and_asks_for_no_deletion() {
        let directory = std::env::temp_dir().join(format!("whelk-corrupt-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join("corrupt.sqlite");
        std::fs::write(&path, b"this is not a database").expect("write");
        match Store::open(&path, "any-key") {
            Err(error @ StoreError::KeyRejected) => {
                let sentence = error.to_string();
                assert!(
                    sentence.contains("keyring"),
                    "names the key cause: {sentence}"
                );
                assert!(
                    sentence.contains("damaged"),
                    "names the damage cause: {sentence}"
                );
                assert!(
                    sentence.contains("Do not delete"),
                    "asks for no destructive step: {sentence}"
                );
            }
            Err(other) => panic!("expected KeyRejected, got {other:?}"),
            Ok(_) => panic!("a file of junk opened as a record"),
        }
    }

    fn server(id: &str) -> Server {
        Server {
            id: id.to_string(),
            name: "Workstation".to_string(),
            base_url: "http://workstation:1234/v1".to_string(),
            kind: "openai_compat".to_string(),
            dialect: "generic".to_string(),
            default_model: None,
            has_api_key: false,
            created_at: 10,
            workspace: None,
            cached_models_json: None,
            shared_from: None,
        }
    }

    #[test]
    fn an_unknown_conversation_has_no_persona() {
        let store = store("persona-unknown");
        assert_eq!(store.system_prompt_for("nope").expect("not an error"), None);
    }

    #[test]
    fn a_conversations_own_prompt_is_what_composes() {
        let store = store("persona-own");
        let mut row = conversation("c1");
        row.system_prompt = Some("be brief".to_string());
        store.create_conversation(&row).expect("created");
        let composed = store.system_prompt_for("c1").expect("not an error");
        assert!(
            composed
                .as_deref()
                .is_some_and(|it| it.contains("be brief")),
            "{composed:?}"
        );
    }

    #[test]
    fn a_targeted_lookup_matches_the_scan() {
        let store = store("persona-targeted");
        let mut row = conversation("c1");
        row.system_prompt = Some("p".to_string());
        store.create_conversation(&row).expect("created");
        let scanned = store
            .conversations()
            .expect("read")
            .into_iter()
            .find(|row| row.id == "c1");
        let targeted = store.conversation_by_id("c1").expect("read");
        assert_eq!(scanned, targeted);
        assert_eq!(store.conversation_by_id("nope").expect("read"), None);
    }

    #[test]
    fn a_server_reads_back_and_an_edit_replaces_it() {
        let store = store("roster");
        store.upsert_server(&server("s1")).expect("added");
        assert_eq!(
            store.servers().expect("read")[0].base_url,
            "http://workstation:1234/v1"
        );

        let mut fixed = server("s1");
        fixed.base_url = "http://workstation:8080/v1".to_string();
        store.upsert_server(&fixed).expect("edited");
        let listed = store.servers().expect("read");
        assert_eq!(listed.len(), 1, "an edit is not a second server");
        assert_eq!(listed[0].base_url, "http://workstation:8080/v1");

        store.remove_server("s1").expect("removed");
        assert!(store.servers().expect("read").is_empty());
    }

    #[test]
    fn an_edit_keeps_the_columns_it_does_not_name() {
        let store = store("edit-keeps");
        let mut first = server("s1");
        first.workspace = Some("~/Projects/whelk".to_string());
        first.set_cached_models(&["qwen3".to_string()]);
        store.upsert_server(&first).expect("added");
        store
            .connection
            .execute(
                "UPDATE server SET sharedFrom = ?1 WHERE id = ?2",
                params!["a-colleague", "s1"],
            )
            .expect("set the column the roster layer will write");

        let mut fixed = store.server_by_id("s1").expect("read").expect("present");
        fixed.base_url = "http://corrected:1234/v1".to_string();
        fixed.created_at = 999;
        store.upsert_server(&fixed).expect("edited");

        let (shared, created): (Option<String>, i64) = store
            .connection
            .query_row(
                "SELECT sharedFrom, createdAt FROM server WHERE id = 's1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("row");
        assert_eq!(
            shared.as_deref(),
            Some("a-colleague"),
            "sharedFrom was erased"
        );
        assert_eq!(created, 10, "an edit must not move the server in the list");

        let read = store.server_by_id("s1").expect("read").expect("present");
        assert_eq!(read.workspace.as_deref(), Some("~/Projects/whelk"));
        assert_eq!(read.cached_models(), vec!["qwen3".to_string()]);
    }

    #[test]
    fn the_server_table_matches_the_other_clients() {
        let store = store("server-schema");
        let mut statement = store
            .connection
            .prepare("SELECT name FROM pragma_table_info('server') ORDER BY cid")
            .expect("pragma");
        let columns: Vec<String> = statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("query")
            .collect::<Result<Vec<_>, _>>()
            .expect("rows");
        assert_eq!(
            columns,
            vec![
                "id",
                "name",
                "baseUrl",
                "kind",
                "dialect",
                "defaultModel",
                "hasApiKey",
                "cachedModels",
                "workspace",
                "createdAt",
                "sharedFrom",
            ],
            "the roster schema drifted from the other clients"
        );
    }

    #[test]
    fn the_schema_version_is_recorded() {
        let store = store("version");
        let version: i64 = store
            .connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("user_version");
        assert_eq!(version, DATABASE_VERSION);
    }

    #[test]
    fn a_wrong_key_does_not_open_the_record() {
        let directory = std::env::temp_dir().join(format!("whelk-key-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join("keyed.sqlite");
        let _ = std::fs::remove_file(&path);
        {
            let mut store = Store::open(&path, "the-right-key").expect("opens");
            store.create_conversation(&conversation("c1")).expect("row");
            store.append("c1", "message_start", 1, "{}").unwrap();
        }
        match Store::open(&path, "the-wrong-key") {
            Err(StoreError::KeyRejected) => {}
            Err(other) => panic!("expected KeyRejected, got {other:?}"),
            Ok(_) => panic!("the wrong key opened the record"),
        }
    }

    /// deletes something. SQLite needs `PRAGMA foreign_keys` on for it to do
    #[test]
    fn an_attachment_lives_with_its_conversation() {
        let store = store("attachments");
        let conversation = Conversation {
            id: "c1".to_string(),
            title: "one".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        store.create_conversation(&conversation).expect("created");

        let attachment = Attachment {
            id: "att-1".to_string(),
            conversation_id: "c1".to_string(),
            message_id: "m1".to_string(),
            kind: "image".to_string(),
            mime_type: "image/png".to_string(),
            filename: Some("shot.png".to_string()),
            data: vec![1, 2, 3, 4],
            created_at: 2,
        };
        store.add_attachment(&attachment).expect("added");

        let read = store.attachments_for("c1", "m1").expect("read");
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].data, vec![1, 2, 3, 4]);
        assert_eq!(read[0].filename.as_deref(), Some("shot.png"));
        assert_eq!(read[0].mime_type, "image/png");

        assert_eq!(store.attachments_in("c1").expect("read").len(), 1);

        store
            .connection
            .execute("DELETE FROM conversation WHERE id = ?1", ["c1"])
            .expect("deleted");
        assert!(
            store.attachments_in("c1").expect("read").is_empty(),
            "the cascade did not take the attachment: foreign keys are probably off"
        );
    }

    #[test]
    fn two_files_on_one_message_are_two_rows() {
        let store = store("attachments");
        store
            .create_conversation(&Conversation {
                id: "c1".to_string(),
                title: "one".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("created");

        for index in 0..2 {
            store
                .add_attachment(&Attachment {
                    id: format!("att-m1-{index}"),
                    conversation_id: "c1".to_string(),
                    message_id: "m1".to_string(),
                    kind: "image".to_string(),
                    mime_type: "image/png".to_string(),
                    filename: Some("shot.png".to_string()),
                    data: vec![index as u8],
                    created_at: 2,
                })
                .expect("added");
        }
        assert_eq!(store.attachments_for("c1", "m1").expect("read").len(), 2);
    }

    #[test]
    fn a_message_with_no_attachments_reads_empty() {
        let store = store("attachments");
        assert!(store.attachments_for("c1", "m1").expect("read").is_empty());
    }

    #[test]
    fn an_existing_database_gains_the_attachment_table() {
        let directory = std::env::temp_dir().join(format!("whelk-v3-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join("upgrade.sqlite");
        let _ = std::fs::remove_file(&path);

        {
            let store = Store::open(&path, "test-key").expect("opens");
            store
                .connection
                .execute_batch("DROP TABLE IF EXISTS attachment;")
                .expect("dropped");
            store
                .connection
                .pragma_update(None, "user_version", 3)
                .expect("set to 3");
            store
                .connection
                .pragma_update(None, "application_id", 0)
                .expect("an unstamped Rust record");
        }

        let store = Store::open(&path, "test-key").expect("reopens");
        let version: i64 = store
            .connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("user_version");
        assert_eq!(version, DATABASE_VERSION);

        assert!(store.attachments_in("nobody").expect("reads").is_empty());
    }

    #[test]
    fn events_after_reads_only_the_rows_past_a_seq_and_the_count_reads_them_all() {
        let mut store = store("events-after");
        store
            .create_conversation(&Conversation {
                id: "c1".to_string(),
                title: "one".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("created");
        let rows: Vec<(String, String)> = (0..3)
            .map(|index| ("text_delta".to_string(), format!("{{\"n\":{index}}}")))
            .collect();
        store.append_batch("c1", 5, &rows).expect("appended");

        let all = store.events("c1").expect("events");
        let after = store.events_after("c1", all[0].seq).expect("events after");
        assert_eq!(after, all[1..].to_vec());
        assert!(store
            .events_after("c1", all[2].seq)
            .expect("none after the last")
            .is_empty());
        assert_eq!(store.event_count("c1").expect("count"), 3);
        assert_eq!(store.event_count("nobody").expect("count"), 0);
    }

    /// `PRAGMA foreign_keys` on for `ON DELETE CASCADE` to do anything at all.
    #[test]
    fn deleting_a_conversation_takes_its_events_and_attachments() {
        let store = store("delete-conversation");
        let conversation = Conversation {
            id: "c1".to_string(),
            title: "one".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        store.create_conversation(&conversation).expect("created");

        let mut store = store;
        store
            .append("c1", "message_start", 2, r#"{"type":"message_start"}"#)
            .expect("appended");
        store
            .add_attachment(&Attachment {
                id: "att-1".to_string(),
                conversation_id: "c1".to_string(),
                message_id: "m1".to_string(),
                kind: "image".to_string(),
                mime_type: "image/png".to_string(),
                filename: Some("shot.png".to_string()),
                data: vec![1, 2, 3],
                created_at: 3,
            })
            .expect("added");

        assert_eq!(store.events("c1").expect("events").len(), 1);
        assert_eq!(store.attachments_in("c1").expect("files").len(), 1);

        store.remove_conversation("c1").expect("removed");

        assert!(store.conversations().expect("list").is_empty());
        assert!(
            store.events("c1").expect("events").is_empty(),
            "the log outlived its conversation: foreign keys are probably off"
        );
        assert!(
            store.attachments_in("c1").expect("files").is_empty(),
            "the attachments outlived their conversation"
        );
    }

    #[test]
    fn deleting_one_conversation_keeps_the_rest() {
        let store = store("delete-one");
        for id in ["c1", "c2"] {
            store
                .create_conversation(&Conversation {
                    id: id.to_string(),
                    title: id.to_string(),
                    created_at: 1,
                    updated_at: 1,
                    pinned: false,
                    server_id: None,
                    model_id: None,
                    system_prompt: None,
                    reasoning_effort: None,
                    preset_connector_ids: Vec::new(),
                })
                .expect("created");
        }
        store.remove_conversation("c1").expect("removed");
        let left = store.conversations().expect("list");
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, "c2");
    }

    #[test]
    fn renaming_keeps_the_conversations_place() {
        let store = store("rename");
        store
            .create_conversation(&Conversation {
                id: "c1".to_string(),
                title: "Untitled".to_string(),
                created_at: 1,
                updated_at: 100,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("created");

        store
            .rename_conversation("c1", "Tailnet setup")
            .expect("renamed");

        let read = store.conversations().expect("list");
        assert_eq!(read[0].title, "Tailnet setup");
        assert_eq!(read[0].updated_at, 100, "renaming counted as activity");
    }

    #[test]
    fn a_pinned_conversation_comes_first() {
        let store = store("pin");
        for (id, updated) in [("c1", 100), ("c2", 200)] {
            store
                .create_conversation(&Conversation {
                    id: id.to_string(),
                    title: id.to_string(),
                    created_at: 1,
                    updated_at: updated,
                    pinned: false,
                    server_id: None,
                    model_id: None,
                    system_prompt: None,
                    reasoning_effort: None,
                    preset_connector_ids: Vec::new(),
                })
                .expect("created");
        }
        assert_eq!(store.conversations().expect("list")[0].id, "c2");

        store.set_pinned("c1", true).expect("pinned");
        let read = store.conversations().expect("list");
        assert_eq!(read[0].id, "c1", "the pinned conversation is not first");
        assert!(read[0].pinned);
        assert_eq!(read[0].updated_at, 100, "pinning counted as activity");

        store.set_pinned("c1", false).expect("unpinned");
        assert_eq!(store.conversations().expect("list")[0].id, "c2");
    }

    #[test]
    fn a_server_can_be_found_by_id() {
        let store = store("server-by-id");
        for id in ["s1", "s2"] {
            store
                .upsert_server(&Server {
                    id: id.to_string(),
                    name: id.to_string(),
                    base_url: format!("http://{id}:1234"),
                    kind: "openai_compat".to_string(),
                    dialect: "generic".to_string(),
                    default_model: None,
                    has_api_key: false,
                    created_at: 1,
                    workspace: None,
                    cached_models_json: None,
                    shared_from: None,
                })
                .expect("saved");
        }
        let found = store.server_by_id("s2").expect("read").expect("present");
        assert_eq!(found.base_url, "http://s2:1234");
        assert!(store.server_by_id("gone").expect("read").is_none());
    }

    #[test]
    fn an_empty_host_is_stored_and_read_as_absent() {
        let store = store("armed-empty-host");
        store
            .create_conversation(&Conversation {
                id: "c1".to_string(),
                title: "one".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("created");

        store
            .arm_conversation("c1", "ses-1", "whelk_daemon", "   ", "")
            .expect("armed");
        let stored: (Option<String>, Option<String>) = store
            .connection
            .query_row(
                "SELECT agentHost, agentWorkspace FROM conversation WHERE id = ?1",
                params!["c1"],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("read the columns");
        assert_eq!(stored.0, None, "the host column holds NULL, not whitespace");
        assert_eq!(stored.1, None, "and so does the workspace column");

        let rows = store.armed_conversations().expect("read");
        assert_eq!(rows.len(), 1, "the conversation is still armed");
        assert_eq!(rows[0].host, None, "an empty host is not a host");
        assert_eq!(rows[0].workspace, None, "nor is an empty workspace");
        assert_eq!(
            rows[0].harness.as_deref(),
            Some("whelk_daemon"),
            "and a real value is untouched"
        );

        store
            .connection
            .execute(
                "UPDATE conversation SET agentHost = ?2 WHERE id = ?1",
                rusqlite::params!["c1", ""],
            )
            .expect("wrote an empty host the old way");
        let rows = store.armed_conversations().expect("read");
        assert_eq!(
            rows[0].host, None,
            "a row written before this fix still reads as no host"
        );

        store
            .arm_conversation("c1", "ses-2", "whelk_daemon", " http://hub:41235 ", "~")
            .expect("armed again");
        let kept: Option<String> = store
            .connection
            .query_row(
                "SELECT agentHost FROM conversation WHERE id = ?1",
                params!["c1"],
                |row| row.get(0),
            )
            .expect("read the column");
        assert_eq!(
            kept.as_deref(),
            Some(" http://hub:41235 "),
            "a present value is stored exactly as the caller gave it"
        );
    }

    #[test]
    fn an_empty_session_id_leaves_the_conversation_unarmed() {
        let store = store("armed-empty-session");
        store
            .create_conversation(&Conversation {
                id: "c1".to_string(),
                title: "one".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("created");

        store
            .arm_conversation("c1", "", "whelk_daemon", "http://hub:41235", "~")
            .expect("armed");
        assert!(
            store.armed_conversations().expect("read").is_empty(),
            "an arm the hub never granted a session for is not an arm"
        );
    }

    #[test]
    fn arming_is_remembered_and_disarming_forgets_it() {
        let store = store("armed-state");
        store
            .create_conversation(&Conversation {
                id: "c1".to_string(),
                title: "one".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("created");

        assert!(store.armed_conversations().expect("read").is_empty());

        store
            .arm_conversation("c1", "ses-1", "whelk_daemon", "http://hub:41235", "~")
            .expect("armed");
        let rows = store.armed_conversations().expect("read");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].session_id, "ses-1");
        assert_eq!(rows[0].host.as_deref(), Some("http://hub:41235"));
        assert_eq!(rows[0].workspace.as_deref(), Some("~"));
        assert_eq!(rows[0].cursor, None);

        store.disarm_conversation("c1").expect("disarmed");
        assert!(store.armed_conversations().expect("read").is_empty());
    }

    #[test]
    fn the_agent_cursor_is_monotonic() {
        let store = store("agent-cursor");
        store
            .create_conversation(&Conversation {
                id: "c1".to_string(),
                title: "one".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("created");
        store
            .arm_conversation("c1", "ses-1", "whelk_daemon", "http://hub", "~")
            .expect("armed");

        store.set_agent_cursor("c1", 12).expect("set");
        assert_eq!(
            store.armed_conversations().expect("read")[0].cursor,
            Some(12)
        );

        store.set_agent_cursor("c1", 5).expect("set");
        assert_eq!(
            store.armed_conversations().expect("read")[0].cursor,
            Some(12),
            "the cursor moved backwards"
        );

        store.set_agent_cursor("c1", 30).expect("set");
        assert_eq!(
            store.armed_conversations().expect("read")[0].cursor,
            Some(30)
        );

        store.disarm_conversation("c1").expect("disarmed");
        store
            .arm_conversation("c1", "ses-2", "whelk_daemon", "http://hub", "~")
            .expect("re-armed");
        assert_eq!(store.armed_conversations().expect("read")[0].cursor, None);
    }

    #[test]
    fn a_conversation_can_belong_to_a_project() {
        let store = store("project-link");
        store
            .create_conversation(&Conversation {
                id: "c1".to_string(),
                title: "one".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("created");
        store
            .upsert_project(&Project {
                id: "p1".to_string(),
                name: "Tailnet".to_string(),
                system_prompt: "Answer for this network.".to_string(),
                created_at: 1,
                workspace: None,
            })
            .expect("project");

        assert_eq!(store.project_for("c1").expect("read"), None);
        store.set_project("c1", Some("p1")).expect("linked");
        assert_eq!(
            store.project_for("c1").expect("read").as_deref(),
            Some("p1")
        );

        store.set_project("c1", None).expect("unlinked");
        assert_eq!(store.project_for("c1").expect("read"), None);
    }

    #[test]
    fn project_files_round_trip() {
        let store = store("project-files");
        store
            .upsert_project(&Project {
                id: "p1".to_string(),
                name: "Tailnet".to_string(),
                system_prompt: String::new(),
                created_at: 1,
                workspace: None,
            })
            .expect("project");

        for (id, when) in [("f2", 20), ("f1", 10)] {
            store
                .add_project_file(&ProjectFile {
                    id: id.to_string(),
                    project_id: "p1".to_string(),
                    filename: format!("{id}.md"),
                    content: format!("content of {id}"),
                    created_at: when,
                })
                .expect("added");
        }

        let files = store.project_files("p1").expect("read");
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].id, "f1");
        assert_eq!(files[1].id, "f2");

        store.remove_project_file("f1").expect("removed");
        assert_eq!(store.project_files("p1").expect("read").len(), 1);
    }

    #[test]
    fn a_branch_and_its_events_land_together() {
        let mut store = store("fork-atomic");
        let branch = Conversation {
            id: "b1".to_string(),
            title: "one (branch)".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        let events = vec![
            (
                "message_start".to_string(),
                r#"{"type":"message_start"}"#.to_string(),
                11,
            ),
            (
                "message_end".to_string(),
                r#"{"type":"message_end"}"#.to_string(),
                22,
            ),
        ];
        store
            .create_conversation_with_events(&branch, &events)
            .expect("created");

        assert_eq!(store.conversations().expect("list").len(), 1);
        assert_eq!(store.events("b1").expect("events").len(), 2);
        let stored = store.events("b1").expect("events");
        assert_eq!(
            stored.iter().map(|row| row.timestamp).collect::<Vec<_>>(),
            vec![11, 22]
        );
    }

    #[test]
    fn a_failed_branch_leaves_no_conversation() {
        let mut store = store("fork-rollback");
        let branch = Conversation {
            id: "b1".to_string(),
            title: "one (branch)".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        store
            .create_conversation_with_events(&branch, &[])
            .expect("created");
        let second = store.create_conversation_with_events(&branch, &[]);

        assert!(second.is_err(), "a duplicate conversation id was accepted");
        assert_eq!(store.conversations().expect("list").len(), 1);
    }

    #[test]
    fn a_setting_round_trips_and_absence_is_none() {
        let store = store("settings");
        assert_eq!(store.setting("appearance").expect("read"), None);

        store.set_setting("appearance", "paper").expect("set");
        assert_eq!(
            store.setting("appearance").expect("read").as_deref(),
            Some("paper")
        );

        store.set_setting("appearance", "dark").expect("set");
        assert_eq!(
            store.setting("appearance").expect("read").as_deref(),
            Some("dark")
        );
    }

    #[test]
    fn migrate_setting_renames_and_leaves_the_old_key_gone() {
        let store = store("migrate-setting");
        store
            .set_setting("app.whelk.org-license", "v4.public.lic")
            .expect("set old");

        store
            .migrate_setting("app.whelk.org-license", "app.whelk.seat-license")
            .expect("migrate");

        assert_eq!(
            store
                .setting("app.whelk.seat-license")
                .expect("read new")
                .as_deref(),
            Some("v4.public.lic"),
            "the value moves to the new key"
        );
        assert_eq!(
            store.setting("app.whelk.org-license").expect("read old"),
            None,
            "the old key is gone"
        );
    }

    #[test]
    fn migrate_setting_keeps_a_value_already_at_the_new_key() {
        let store = store("migrate-setting-idempotent");
        store
            .set_setting("app.whelk.seat-license", "current")
            .expect("set new");
        store
            .set_setting("app.whelk.org-license", "stale")
            .expect("set old");

        store
            .migrate_setting("app.whelk.org-license", "app.whelk.seat-license")
            .expect("migrate");

        assert_eq!(
            store
                .setting("app.whelk.seat-license")
                .expect("read")
                .as_deref(),
            Some("current"),
            "a value already at the new key is not overwritten by the old"
        );
        assert_eq!(
            store
                .setting("app.whelk.org-license")
                .expect("read")
                .as_deref(),
            None,
            "the stale old key is still cleared"
        );
    }

    #[test]
    fn migrate_setting_is_a_noop_when_neither_key_exists() {
        let store = store("migrate-setting-absent");
        store
            .migrate_setting("app.whelk.org-license", "app.whelk.seat-license")
            .expect("migrate");
        assert_eq!(store.setting("app.whelk.seat-license").expect("read"), None);
    }

    #[test]
    fn an_existing_database_gains_the_setting_table() {
        let directory = std::env::temp_dir().join(format!("whelk-v4-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join("upgrade.sqlite");
        let _ = std::fs::remove_file(&path);

        {
            let store = Store::open(&path, "test-key").expect("opens");
            store
                .connection
                .execute_batch("DROP TABLE IF EXISTS setting;")
                .expect("dropped");
            store
                .connection
                .pragma_update(None, "user_version", 4)
                .expect("set to 4");
            store
                .connection
                .pragma_update(None, "application_id", 0)
                .expect("an unstamped Rust record");
        }

        let store = Store::open(&path, "test-key").expect("reopens");
        let version: i64 = store
            .connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("user_version");
        assert_eq!(version, DATABASE_VERSION);
        assert_eq!(store.setting("appearance").expect("reads"), None);
    }
}

#[cfg(test)]
mod seal_tests {
    use super::*;
    use whelk_core::seal::{SealBreak, SealState, SignatureState};

    const KEY: [u8; 32] = [3u8; 32];

    fn store(name: &str) -> Store {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!("whelk-seal-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("{name}-{unique}.sqlite"));
        let _ = std::fs::remove_file(&path);
        Store::open(&path, "test-key").expect("opens")
    }

    fn conversation(store: &mut Store, id: &str) {
        store
            .create_conversation(&Conversation {
                id: id.to_string(),
                title: "Sealed".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("conversation");
    }

    #[test]
    fn an_event_carries_the_device_that_wrote_it() {
        let mut store = store("device-column");
        conversation(&mut store, "c1");
        store.adopt_device_key(Some(KEY.to_vec()));
        store
            .append("c1", "message_delta", 1_700, "hi")
            .expect("append");
        store.append("c1", "done", 1_700, "{}").expect("append");
        let device = whelk_core::seal::device_public_key(KEY.to_vec()).expect("device id");
        let rows = store.sealed_rows("c1").expect("rows");
        assert!(!rows.is_empty());
        assert!(
            rows.iter().all(|row| row.device == device),
            "every row this device wrote carries its id, not the empty placeholder"
        );
        assert_eq!(
            whelk_core::seal::verify_chain(rows),
            whelk_core::seal::SealState::Intact
        );
    }

    #[test]
    fn a_store_with_no_device_key_leaves_the_event_device_empty() {
        let mut store = store("no-device-column");
        conversation(&mut store, "c1");
        store
            .append("c1", "message_delta", 1_700, "hi")
            .expect("append");
        let rows = store.sealed_rows("c1").expect("rows");
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|row| row.device.is_empty()));
    }

    #[test]
    fn an_imported_archive_is_chained_and_sealed_by_the_device_that_read_it_in() {
        let mut store = store("imported");
        store.adopt_device_key(Some(KEY.to_vec()));
        let conversation = Conversation {
            id: "c1".to_string(),
            title: "Imported".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        store
            .import_archive(
                &[],
                &[],
                &[(
                    conversation,
                    None,
                    vec![
                        ("message_delta".to_string(), "one".to_string(), 1_700),
                        ("done".to_string(), "{}".to_string(), 1_700),
                    ],
                )],
            )
            .expect("import");
        assert!(
            store
                .sealed_rows("c1")
                .expect("rows")
                .iter()
                .all(|row| !row.chain.is_empty()),
            "an imported row is stored by this device, so this device's chain covers it"
        );
        assert_eq!(store.seal_state("c1").expect("state"), SealState::Intact);
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Signed
        );
    }

    #[test]
    fn a_turn_that_comes_to_rest_is_signed_without_anybody_asking() {
        let mut store = store("signed-on-append");
        store.adopt_device_key(Some(KEY.to_vec()));
        conversation(&mut store, "c1");
        store
            .append("c1", "message_delta", 1_700, "one")
            .expect("append");
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Unsigned,
            "a turn still being written carries no signature"
        );
        store.append("c1", "done", 1_700, "{}").expect("append");
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Signed
        );
        assert_eq!(store.seals("c1").expect("seals").len(), 1);
    }

    #[test]
    fn a_signed_turn_edited_afterwards_reads_as_forged() {
        let mut store = store("forged-after-append");
        store.adopt_device_key(Some(KEY.to_vec()));
        conversation(&mut store, "c1");
        store
            .append("c1", "message_delta", 1_700, "one")
            .expect("append");
        store.append("c1", "done", 1_700, "{}").expect("append");
        store
            .connection
            .execute(
                "UPDATE event SET payload = 'tampered'
                 WHERE conversationId = 'c1' AND seq = 0",
                [],
            )
            .expect("tamper");
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Forged
        );
    }

    #[test]
    fn a_device_that_never_minted_a_key_writes_an_unsigned_chain_rather_than_failing() {
        let mut store = store("no-device-key");
        conversation(&mut store, "c1");
        store.append("c1", "done", 1_700, "{}").expect("append");
        assert_eq!(store.seal_state("c1").expect("state"), SealState::Intact);
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Unsigned
        );
    }

    #[test]
    fn a_key_that_is_not_thirty_two_bytes_is_refused_rather_than_used() {
        let mut store = store("wrong-length-key");
        store.adopt_device_key(Some(vec![1, 2, 3]));
        conversation(&mut store, "c1");
        store.append("c1", "done", 1_700, "{}").expect("append");
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Unsigned
        );
    }

    #[test]
    fn each_resting_turn_leaves_its_own_seal_and_the_last_one_is_the_head() {
        let mut store = store("two-turns");
        store.adopt_device_key(Some(KEY.to_vec()));
        conversation(&mut store, "c1");
        for _ in 0..2 {
            store
                .append("c1", "message_delta", 1_700, "text")
                .expect("append");
            store.append("c1", "done", 1_700, "{}").expect("append");
        }
        let seals = store.seals("c1").expect("seals");
        assert_eq!(seals.len(), 2);
        assert_eq!(seals.last().expect("last").seq, 3);
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Signed
        );
    }

    #[test]
    fn an_appended_log_is_sealed_as_it_is_written() {
        let mut store = store("appended");
        conversation(&mut store, "c1");
        for text in ["one", "two", "three"] {
            store
                .append("c1", "message_delta", 1_700, text)
                .expect("append");
        }
        let rows = store.sealed_rows("c1").expect("rows");
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|row| !row.chain.is_empty()));
        assert_eq!(store.seal_state("c1").expect("state"), SealState::Intact);
    }

    #[test]
    fn a_record_that_gains_a_device_key_mid_log_still_verifies_per_device() {
        let mut store = store("mixed-device");
        conversation(&mut store, "c1");
        store
            .append("c1", "message_delta", 1_700, "one")
            .expect("append");
        store.append("c1", "done", 1_700, "{}").expect("append");
        store.adopt_device_key(Some(KEY.to_vec()));
        store
            .append("c1", "message_delta", 1_700, "two")
            .expect("append");
        store.append("c1", "done", 1_700, "{}").expect("append");

        let rows = store.sealed_rows("c1").expect("rows");
        let devices: std::collections::BTreeSet<_> =
            rows.iter().map(|row| row.device.as_str()).collect();
        assert_eq!(
            devices.len(),
            2,
            "the record holds an empty-device group and a keyed group"
        );
        assert_eq!(
            store.seal_state("c1").expect("state"),
            SealState::Intact,
            "the chain links per device, so verify_chain holds across the transition"
        );
    }

    fn dropped_turn(store: &mut Store, conversation_id: &str) {
        let tail = [
            (
                "message_start",
                r#"{"type":"message_start","message_id":"u2","role":"user"}"#,
            ),
            (
                "message_delta",
                r#"{"type":"message_delta","message_id":"u2","channel":"text","text":"next"}"#,
            ),
            (
                "message_end",
                r#"{"type":"message_end","message_id":"u2","stop_reason":"natural"}"#,
            ),
            (
                "message_start",
                r#"{"type":"message_start","message_id":"a2","role":"assistant"}"#,
            ),
            (
                "message_delta",
                r#"{"type":"message_delta","message_id":"a2","channel":"text","text":"part"}"#,
            ),
            (
                "error",
                r#"{"type":"error","code":"network","message":"","message_key":"connection_dropped","message_id":"a2"}"#,
            ),
            (
                "message_end",
                r#"{"type":"message_end","message_id":"a2","stop_reason":"error"}"#,
            ),
            ("done", r#"{"type":"done"}"#),
        ];
        for (kind, payload) in tail {
            store
                .append(conversation_id, kind, 1_800, payload)
                .expect("append");
        }
    }

    #[test]
    fn a_turn_that_drops_mid_stream_keeps_the_seal_valid() {
        let mut store = store("dropped-turn");
        store.adopt_device_key(Some(KEY.to_vec()));
        conversation(&mut store, "c1");
        store
            .append("c1", "message_delta", 1_700, "one")
            .expect("append");
        store.append("c1", "done", 1_700, "{}").expect("append");
        dropped_turn(&mut store, "c1");
        assert_eq!(store.seal_state("c1").expect("state"), SealState::Intact);
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Signed
        );
    }

    #[test]
    fn a_dropped_turn_after_rows_from_before_the_device_column_keeps_the_seal_valid() {
        let mut store = store("dropped-after-legacy");
        conversation(&mut store, "c1");
        store
            .append("c1", "message_delta", 1_700, "one")
            .expect("append");
        store.append("c1", "done", 1_700, "{}").expect("append");
        store
            .seal_conversation("c1", &KEY)
            .expect("seal")
            .expect("a legacy seal over the unattributed rows");
        store.adopt_device_key(Some(KEY.to_vec()));
        dropped_turn(&mut store, "c1");
        assert_eq!(store.seal_state("c1").expect("state"), SealState::Intact);
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Signed,
            "the repair tail of a dropped turn is chained and signed per device, so a head \
             over every row would differ from the one this device signed"
        );
    }

    #[test]
    fn a_broken_seal_recovers_into_a_new_sealed_conversation_and_the_old_one_stays() {
        let mut store = store("recover");
        store.adopt_device_key(Some(KEY.to_vec()));
        conversation(&mut store, "c1");
        dropped_turn(&mut store, "c1");
        store
            .append(
                "c1",
                "message_start",
                1_900,
                r#"{"type":"message_start","message_id":"u3","role":"user"}"#,
            )
            .expect("append");
        store
            .connection
            .execute(
                "UPDATE event SET payload = replace(payload, 'part', 'edited')
                 WHERE conversationId = 'c1' AND type = 'message_delta'",
                [],
            )
            .expect("tamper");
        assert!(matches!(
            store.seal_state("c1").expect("state"),
            SealState::Broken { .. }
        ));

        let copy = Conversation {
            id: "c2".to_string(),
            title: "Sealed".to_string(),
            created_at: 2_000,
            updated_at: 2_000,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        assert_eq!(store.start_sealed_copy("c1", &copy).expect("copy"), None);
        assert_eq!(store.seal_state("c2").expect("state"), SealState::Intact);
        assert_eq!(
            store.seal_signature_state("c2").expect("state"),
            SignatureState::Signed
        );
        let copied: Vec<String> = store
            .events("c2")
            .expect("events")
            .into_iter()
            .map(|row| row.payload)
            .collect();
        assert!(copied.iter().any(|line| line.contains("edited")));
        assert!(
            !copied.iter().any(|line| line.contains("\"u3\"")),
            "the copy ends at the last message that finished"
        );
        assert!(
            matches!(
                store.seal_state("c1").expect("state"),
                SealState::Broken { .. }
            ),
            "the old conversation stays, and still reads as unverified"
        );
    }

    #[test]
    fn a_conversation_with_no_finished_message_has_nothing_to_copy() {
        let mut store = store("recover-empty");
        store.adopt_device_key(Some(KEY.to_vec()));
        conversation(&mut store, "c1");
        let copy = Conversation {
            id: "c2".to_string(),
            title: "Sealed".to_string(),
            created_at: 2_000,
            updated_at: 2_000,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        assert_eq!(
            store.start_sealed_copy("c1", &copy).expect("copy"),
            Some(whelk_core::fork::ForkRefusal::TurnUnfinished)
        );
        assert_eq!(store.conversations().expect("list").len(), 1);
    }

    #[test]
    fn a_remote_event_keeps_its_device_and_chain_and_applies_once() {
        let mut source = store("remote-source");
        source.adopt_device_key(Some(KEY.to_vec()));
        conversation(&mut source, "c1");
        source
            .append("c1", "message_delta", 1_700, "hi")
            .expect("append");
        source.append("c1", "done", 1_700, "{}").expect("append");
        let rows = source.sealed_rows("c1").expect("rows");
        let author = whelk_core::seal::device_public_key(KEY.to_vec()).expect("a device id");

        let mut destination = store("remote-dest");
        for row in &rows {
            assert!(
                destination
                    .apply_remote_event(
                        "c1",
                        &row.device,
                        row.seq as i64,
                        row.timestamp,
                        &row.type_tag,
                        &row.payload,
                        &row.chain,
                    )
                    .expect("apply"),
                "the first apply is new"
            );
        }
        for row in &rows {
            assert!(
                !destination
                    .apply_remote_event(
                        "c1",
                        &row.device,
                        row.seq as i64,
                        row.timestamp,
                        &row.type_tag,
                        &row.payload,
                        &row.chain,
                    )
                    .expect("apply"),
                "a re-applied event is not new"
            );
        }

        let applied = destination.sealed_rows("c1").expect("rows");
        assert_eq!(applied.len(), 2, "no duplicates on the second pass");
        assert!(applied.iter().all(|row| row.device == author));
        assert_eq!(
            destination.seal_state("c1").expect("state"),
            SealState::Intact,
            "the author device's chain verifies on the receiving device"
        );
    }

    #[test]
    fn two_devices_that_write_one_seq_read_back_in_the_merged_order() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/merged-order.json"
        )))
        .expect("the fixture is JSON");
        let id = fixture["conversation"].as_str().expect("conversation");
        let mut rows: Vec<whelk_core::seal::SealedRow> = fixture["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| whelk_core::seal::SealedRow {
                seq: row["seq"].as_u64().expect("seq"),
                timestamp: row["timestamp"].as_i64().expect("timestamp"),
                type_tag: row["type"].as_str().expect("type").to_string(),
                payload: row["event"].as_str().expect("event").to_string(),
                chain: String::new(),
                device: row["device"].as_str().expect("device").to_string(),
            })
            .collect();
        let devices: std::collections::BTreeSet<String> =
            rows.iter().map(|row| row.device.clone()).collect();
        for device in devices {
            let group: Vec<_> = rows
                .iter()
                .filter(|row| row.device == device)
                .cloned()
                .collect();
            let chains = whelk_core::seal::chain_for(group);
            for (row, chain) in rows
                .iter_mut()
                .filter(|row| row.device == device)
                .zip(chains)
            {
                row.chain = chain;
            }
        }

        let mut store = store("merged-order");
        for row in &rows {
            store
                .apply_remote_event(
                    id,
                    &row.device,
                    row.seq as i64,
                    row.timestamp,
                    &row.type_tag,
                    &row.payload,
                    &row.chain,
                )
                .expect("apply");
        }

        let want: Vec<(String, u64)> = fixture["merged"]
            .as_array()
            .expect("merged")
            .iter()
            .map(|key| {
                (
                    key["device"].as_str().expect("device").to_string(),
                    key["seq"].as_u64().expect("seq"),
                )
            })
            .collect();
        let read: Vec<(String, u64)> = store
            .sealed_rows(id)
            .expect("rows")
            .into_iter()
            .map(|row| (row.device, row.seq))
            .collect();
        assert_eq!(read, want);

        let merged = whelk_core::merge::merge_log(
            rows.iter()
                .map(|row| whelk_core::merge::MergeEntry {
                    device: row.device.clone(),
                    seq: row.seq,
                    timestamp: row.timestamp,
                    event_json: row.payload.clone(),
                })
                .collect(),
        );
        let events = store.events(id).expect("events");
        assert_eq!(
            events.iter().map(|e| e.payload.clone()).collect::<Vec<_>>(),
            merged
                .iter()
                .map(|e| e.event_json.clone())
                .collect::<Vec<_>>(),
            "the store reads the same order merge_log gives"
        );

        let state = whelk_core::projection::fold_state(
            events
                .into_iter()
                .map(|e| whelk_core::projection::TimedEvent {
                    timestamp_ms: Some(e.timestamp),
                    event_json: e.payload,
                })
                .collect(),
        )
        .expect("folds");
        let ids: Vec<String> = state.messages.iter().map(|m| m.id.0.clone()).collect();
        let messages: Vec<String> = fixture["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .map(|id| id.as_str().expect("id").to_string())
            .collect();
        assert_eq!(ids, messages);
        assert_eq!(
            store.seal_state(id).expect("state"),
            SealState::Intact,
            "each device's chain verifies on its own in the merged order"
        );
    }

    #[test]
    fn editing_a_payload_behind_the_clients_back_is_found() {
        let mut store = store("edited");
        conversation(&mut store, "c1");
        for text in ["one", "two", "three"] {
            store
                .append("c1", "message_delta", 1_700, text)
                .expect("append");
        }
        store
            .connection
            .execute(
                "UPDATE event SET payload = 'tampered' WHERE conversationId = 'c1' AND seq = 1",
                [],
            )
            .expect("tamper");
        assert_eq!(
            store.seal_state("c1").expect("state"),
            SealState::Broken {
                at_seq: 1,
                reason: SealBreak::Rewritten
            }
        );
    }

    #[test]
    fn deleting_a_row_behind_the_clients_back_is_found() {
        let mut store = store("deleted");
        conversation(&mut store, "c1");
        for text in ["one", "two", "three"] {
            store
                .append("c1", "message_delta", 1_700, text)
                .expect("append");
        }
        store
            .connection
            .execute(
                "DELETE FROM event WHERE conversationId = 'c1' AND seq = 1",
                [],
            )
            .expect("delete");
        assert!(matches!(
            store.seal_state("c1").expect("state"),
            SealState::Broken { .. }
        ));
    }

    #[test]
    fn a_record_written_before_the_chain_existed_reads_as_unsealed() {
        let mut store = store("legacy");
        conversation(&mut store, "c1");
        store
            .append("c1", "message_delta", 1_700, "one")
            .expect("append");
        store
            .connection
            .execute(
                "UPDATE event SET chain = '' WHERE conversationId = 'c1'",
                [],
            )
            .expect("clear");
        assert_eq!(store.seal_state("c1").expect("state"), SealState::Unsealed);
    }

    #[test]
    fn sealing_signs_the_head_and_it_verifies_afterwards() {
        let mut store = store("signed");
        conversation(&mut store, "c1");
        for text in ["one", "two"] {
            store
                .append("c1", "message_delta", 1_700, text)
                .expect("append");
        }
        let seal = store
            .seal_conversation("c1", &KEY)
            .expect("seal")
            .expect("some");
        assert_eq!(seal.seq, 1);
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Signed
        );
        assert_eq!(store.seals("c1").expect("seals").len(), 1);
    }

    #[test]
    fn a_sealed_log_edited_afterwards_fails_the_signature_as_well_as_the_chain() {
        let mut store = store("forged");
        conversation(&mut store, "c1");
        for text in ["one", "two"] {
            store
                .append("c1", "message_delta", 1_700, text)
                .expect("append");
        }
        store.seal_conversation("c1", &KEY).expect("seal");
        store
            .connection
            .execute(
                "UPDATE event SET payload = 'tampered', chain = (
                     SELECT chain FROM event WHERE conversationId = 'c1' AND seq = 1
                 ) WHERE conversationId = 'c1' AND seq = 1",
                [],
            )
            .expect("tamper");
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Forged
        );
    }

    #[test]
    fn truncating_a_sealed_log_is_caught_by_the_signature_where_the_chain_cannot() {
        let mut store = store("truncated");
        conversation(&mut store, "c1");
        for text in ["one", "two", "three"] {
            store
                .append("c1", "message_delta", 1_700, text)
                .expect("append");
        }
        store.seal_conversation("c1", &KEY).expect("seal");
        store
            .connection
            .execute(
                "DELETE FROM event WHERE conversationId = 'c1' AND seq = 2",
                [],
            )
            .expect("truncate");
        assert_eq!(
            store.seal_state("c1").expect("state"),
            SealState::Intact,
            "the chain alone cannot tell a truncated log from one still being written"
        );
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Forged,
            "but the seal names a head, and the head moved"
        );
    }

    #[test]
    fn a_conversation_nobody_sealed_is_unsigned_rather_than_forged() {
        let mut store = store("unsigned");
        conversation(&mut store, "c1");
        store
            .append("c1", "message_delta", 1_700, "one")
            .expect("append");
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Unsigned
        );
    }

    #[test]
    fn sealing_an_empty_conversation_seals_nothing() {
        let mut store = store("empty");
        conversation(&mut store, "c1");
        assert!(store.seal_conversation("c1", &KEY).expect("seal").is_none());
    }

    const TWO_DEVICE_SEAL: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/two-device-seal.json"
    ));

    fn apply_rows(store: &mut Store, conversation_id: &str, rows: &[serde_json::Value]) {
        for row in rows {
            store
                .apply_remote_event(
                    conversation_id,
                    row["device"].as_str().expect("device"),
                    row["seq"].as_i64().expect("seq"),
                    row["timestamp"].as_i64().expect("timestamp"),
                    row["type"].as_str().expect("type"),
                    row["event"].as_str().expect("event"),
                    row["chain"].as_str().expect("chain"),
                )
                .expect("apply");
        }
    }

    #[test]
    fn a_two_device_conversation_verifies_on_both_devices() {
        let fixture: serde_json::Value =
            serde_json::from_str(TWO_DEVICE_SEAL).expect("the fixture is JSON");
        let id = fixture["conversation"].as_str().expect("conversation");
        let rows = fixture["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), 12, "the two-device seal fixture changed");
        for (index, device) in fixture["devices"]
            .as_array()
            .expect("devices")
            .iter()
            .enumerate()
        {
            let mut store = store(&format!("two-device-{index}"));
            apply_rows(&mut store, id, rows);
            let secret =
                whelk_core::codec::hex_decode(device["secret_key"].as_str().expect("secret"))
                    .expect("hex");
            let seal = store
                .seal_conversation(id, &secret)
                .expect("seal")
                .expect("some");
            assert_eq!(seal.device, device["device"].as_str().expect("device"));
            assert_eq!(seal.seq, device["seal"]["seq"].as_u64().expect("seq"));
            assert_eq!(seal.chain, device["head"].as_str().expect("head"));
            assert_eq!(
                seal.signature,
                device["seal"]["signature"].as_str().expect("signature")
            );
            assert_eq!(store.seal_state(id).expect("state"), SealState::Intact);
            assert_eq!(
                store.seal_signature_state(id).expect("state"),
                SignatureState::Signed
            );
        }
    }

    #[test]
    fn a_turn_sealed_on_append_still_verifies_after_another_device_writes_the_same_seqs() {
        let mut store = store("append-then-remote");
        store.adopt_device_key(Some(KEY.to_vec()));
        conversation(&mut store, "c1");
        for (seq, payload) in [(0, "theirs"), (1, "{}")] {
            store
                .apply_remote_event(
                    "c1",
                    "other-device",
                    seq,
                    1_700,
                    if seq == 0 { "message_delta" } else { "done" },
                    payload,
                    "",
                )
                .expect("apply");
        }
        store
            .append("c1", "message_delta", 1_700, "mine")
            .expect("append");
        store.append("c1", "done", 1_700, "{}").expect("append");
        store
            .apply_remote_event("c1", "other-device", 2, 1_700, "message_delta", "late", "")
            .expect("apply");
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Signed,
            "the seal written at rest covers this device's rows alone"
        );
    }

    #[test]
    fn a_seal_held_from_before_rows_carried_a_device_still_verifies_beside_another_device() {
        let mut store = store("legacy-seal");
        conversation(&mut store, "c1");
        for text in ["one", "two"] {
            store
                .append("c1", "message_delta", 1_700, text)
                .expect("append");
        }
        let seal = store
            .seal_conversation("c1", &KEY)
            .expect("seal")
            .expect("some");
        store
            .apply_remote_event("c1", "other-device", 1, 1_700, "message_delta", "x", "")
            .expect("apply");
        store
            .apply_remote_event("c1", "other-device", 2, 1_700, "message_delta", "y", "")
            .expect("apply");
        assert_eq!(store.seals("c1").expect("seals"), vec![seal]);
        assert_eq!(
            store.seal_signature_state("c1").expect("state"),
            SignatureState::Signed
        );
    }

    fn remote(conversation: &str, device: &str, seq: i64) -> RemoteEvent {
        RemoteEvent {
            conversation_id: conversation.into(),
            device: device.into(),
            seq,
            timestamp: 1_700 + seq,
            event_type: "message_delta".into(),
            payload: format!("e{seq}"),
            chain: String::new(),
        }
    }

    #[test]
    fn a_page_applies_once_and_counts_only_the_new_events() {
        let mut store = store("remote-page");
        let page: Vec<RemoteEvent> = (1..=3)
            .map(|seq| remote("c1", "other-device", seq))
            .chain([remote("c2", "other-device", 1)])
            .collect();
        assert_eq!(store.apply_remote_events(&page).expect("apply"), 4);
        assert_eq!(store.apply_remote_events(&page).expect("again"), 0);
        assert_eq!(store.event_count("c1").expect("count"), 3);
        assert_eq!(
            store
                .conversation_by_id("c2")
                .expect("read")
                .map(|c| c.updated_at),
            Some(1_701)
        );
    }

    #[test]
    fn the_rows_after_a_seq_are_only_the_rows_of_that_device() {
        let mut store = store("rows-after");
        conversation(&mut store, "c1");
        let page: Vec<RemoteEvent> = (1..=4).map(|seq| remote("c1", "mine", seq)).collect();
        store.apply_remote_events(&page).expect("apply");
        store
            .apply_remote_events(&[remote("c1", "other", 3)])
            .expect("apply");
        let seqs: Vec<u64> = store
            .sealed_rows_after("c1", "mine", 2)
            .expect("rows")
            .iter()
            .map(|row| row.seq)
            .collect();
        assert_eq!(seqs, [3, 4]);
    }
}

#[cfg(test)]
mod preset_connector_column_tests {
    use super::*;

    fn store(name: &str) -> Store {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!("whelk-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("{name}-{unique}.sqlite"));
        let _ = std::fs::remove_file(&path);
        Store::open(&path, "test-key").expect("opens")
    }

    fn conversation(id: &str, preset_connector_ids: Vec<String>) -> Conversation {
        Conversation {
            id: id.to_string(),
            title: "From a preset".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids,
        }
    }

    #[test]
    fn a_presets_connector_ids_round_trip_through_the_column() {
        let store = store("preset-round-trip");
        let written = conversation(
            "c-preset",
            vec!["local_files".to_string(), "github".to_string()],
        );
        store.create_conversation(&written).expect("row");

        assert_eq!(
            store
                .conversation_by_id("c-preset")
                .expect("read")
                .expect("row")
                .preset_connector_ids,
            vec!["local_files".to_string(), "github".to_string()],
        );
    }

    #[test]
    fn a_conversation_started_from_no_preset_reads_back_as_none_asked_for() {
        let store = store("preset-none");
        store
            .create_conversation(&conversation("c-plain", Vec::new()))
            .expect("row");

        assert!(store
            .conversation_by_id("c-plain")
            .expect("read")
            .expect("row")
            .preset_connector_ids
            .is_empty());
    }

    #[test]
    fn an_id_carrying_a_separator_survives() {
        let store = store("preset-separator");
        let written = conversation("c-odd", vec!["a,b".to_string(), "c\"d".to_string()]);
        store.create_conversation(&written).expect("row");

        assert_eq!(
            store
                .conversation_by_id("c-odd")
                .expect("read")
                .expect("row")
                .preset_connector_ids,
            vec!["a,b".to_string(), "c\"d".to_string()],
        );
    }

    #[test]
    fn an_unreadable_value_reads_as_none_asked_for() {
        let store = store("preset-unreadable");
        store
            .create_conversation(&conversation("c-broken", Vec::new()))
            .expect("row");
        store
            .connection
            .execute(
                "UPDATE conversation SET presetConnectorIds = ?1 WHERE id = ?2",
                rusqlite::params!["not json at all", "c-broken"],
            )
            .expect("write");

        assert!(store
            .conversation_by_id("c-broken")
            .expect("the row still reads")
            .expect("row")
            .preset_connector_ids
            .is_empty());
    }

    fn grant(id: &str, name: &str, token: &str, at: i64) -> MentionGrant {
        MentionGrant {
            id: id.to_string(),
            name: name.to_string(),
            token: token.to_string(),
            granted_at: at,
        }
    }

    #[test]
    fn a_folder_grant_is_recorded_listed_and_revoked() {
        let store = store("grant-round-trip");
        assert!(store.mention_grants().expect("reads").is_empty());

        store
            .add_mention_grant(&grant("g2", "Notes", "token-notes", 200))
            .expect("writes");
        store
            .add_mention_grant(&grant("g1", "Source", "token-source", 100))
            .expect("writes");

        let held = store.mention_grants().expect("reads");
        assert_eq!(
            held.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(),
            vec!["g1", "g2"],
            "oldest first, which is the order they were granted in"
        );
        assert_eq!(held[0].name, "Source");
        assert_eq!(held[0].token, "token-source");
        assert_eq!(held[0].granted_at, 100);

        store.remove_mention_grant("g1").expect("revokes");
        assert_eq!(
            store
                .mention_grants()
                .expect("reads")
                .iter()
                .map(|g| g.id.as_str())
                .collect::<Vec<_>>(),
            vec!["g2"],
            "revoking one leaves the other"
        );
    }

    #[test]
    fn granting_the_same_folder_twice_is_one_grant() {
        let store = store("grant-upsert");
        store
            .add_mention_grant(&grant("g1", "Source", "same-token", 100))
            .expect("writes");
        store
            .add_mention_grant(&grant("g-other", "Source, renamed", "same-token", 900))
            .expect("writes again");

        let held = store.mention_grants().expect("reads");
        assert_eq!(held.len(), 1, "one folder, one grant");
        assert_eq!(
            held[0].id, "g1",
            "the first id stands, so a revoke still aims"
        );
        assert_eq!(
            held[0].name, "Source, renamed",
            "the name follows, because a folder can be renamed under it"
        );
        assert_eq!(
            held[0].granted_at, 100,
            "the grant is as old as it is; re-picking does not refresh it"
        );
    }

    #[test]
    fn a_record_written_before_grants_gains_the_table() {
        let directory = std::env::temp_dir().join(format!("whelk-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join("grant-migration.sqlite");
        let _ = std::fs::remove_file(&path);

        {
            let older = Store::open(&path, "test-key").expect("opens");
            older
                .connection
                .execute_batch("DROP TABLE IF EXISTS mentionGrant;")
                .expect("as though it never existed");
            older
                .connection
                .pragma_update(None, "user_version", 6)
                .expect("older version");
            older
                .connection
                .pragma_update(None, "application_id", 0)
                .expect("an unstamped Rust record");
        }

        let reopened = Store::open(&path, "test-key").expect("an older record still opens");
        assert!(
            reopened
                .mention_grants()
                .expect("the table is there")
                .is_empty(),
            "an older record opens with no grants rather than failing to open"
        );
        let version: i64 = reopened
            .connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("version");
        assert_eq!(version, DATABASE_VERSION);
    }
}
