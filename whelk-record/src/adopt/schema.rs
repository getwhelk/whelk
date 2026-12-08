use rusqlite::Connection;

use crate::store::StoreError;

pub(crate) const TABLES: [&str; 10] = [
    "conversation",
    "event",
    "seal",
    "attachment",
    "server",
    "preset",
    "project",
    "projectFile",
    "setting",
    "mentionGrant",
];

pub(crate) fn create_table(
    connection: &Connection,
    table: &str,
    suffix: &str,
) -> Result<(), StoreError> {
    let name = format!("\"{table}{suffix}\"");
    let body = match table {
        "conversation" => {
            "id TEXT PRIMARY KEY NOT NULL,
             title TEXT NOT NULL,
             createdAt INTEGER NOT NULL,
             updatedAt INTEGER NOT NULL,
             pinned INTEGER NOT NULL DEFAULT 0,
             serverId TEXT,
             modelId TEXT,
             systemPrompt TEXT,
             projectId TEXT,
             agentSessionId TEXT,
             agentHarness TEXT,
             agentHost TEXT,
             agentWorkspace TEXT,
             agentCursor INTEGER,
             draft TEXT,
             presetConnectorIds TEXT NOT NULL DEFAULT '[]',
             piCursor TEXT,
             reasoningEffort TEXT"
        }
        "event" => {
            "id INTEGER PRIMARY KEY AUTOINCREMENT,
             conversationId TEXT NOT NULL REFERENCES conversation(id) ON DELETE CASCADE,
             seq INTEGER NOT NULL,
             timestamp INTEGER NOT NULL,
             schemaVersion INTEGER NOT NULL,
             type TEXT NOT NULL,
             payload TEXT NOT NULL,
             chain TEXT NOT NULL DEFAULT '',
             device TEXT NOT NULL DEFAULT ''"
        }
        "seal" => {
            "conversationId TEXT NOT NULL REFERENCES conversation(id) ON DELETE CASCADE,
             seq INTEGER NOT NULL,
             chain TEXT NOT NULL,
             device TEXT NOT NULL,
             signature TEXT NOT NULL,
             PRIMARY KEY (conversationId, seq)"
        }
        "attachment" => {
            "id TEXT PRIMARY KEY NOT NULL,
             conversationId TEXT NOT NULL REFERENCES conversation(id) ON DELETE CASCADE,
             messageId TEXT NOT NULL,
             kind TEXT NOT NULL,
             mimeType TEXT NOT NULL,
             filename TEXT,
             data BLOB NOT NULL,
             createdAt INTEGER NOT NULL"
        }
        "server" => {
            "id TEXT PRIMARY KEY NOT NULL,
             name TEXT NOT NULL,
             baseUrl TEXT NOT NULL,
             kind TEXT NOT NULL DEFAULT 'openai_compat',
             dialect TEXT NOT NULL,
             defaultModel TEXT,
             hasApiKey INTEGER NOT NULL DEFAULT 0,
             cachedModels TEXT,
             workspace TEXT,
             createdAt INTEGER NOT NULL,
             sharedFrom TEXT"
        }
        "preset" => {
            "id TEXT PRIMARY KEY NOT NULL,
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
             exportedAt INTEGER"
        }
        "project" => {
            "id TEXT PRIMARY KEY NOT NULL,
             name TEXT NOT NULL,
             systemPrompt TEXT NOT NULL DEFAULT '',
             createdAt INTEGER NOT NULL,
             workspace TEXT"
        }
        "projectFile" => {
            "id TEXT PRIMARY KEY NOT NULL,
             projectId TEXT NOT NULL REFERENCES project(id) ON DELETE CASCADE,
             filename TEXT NOT NULL,
             content TEXT NOT NULL,
             createdAt INTEGER NOT NULL"
        }
        "setting" => {
            "key TEXT PRIMARY KEY NOT NULL,
             value TEXT NOT NULL"
        }
        "mentionGrant" => {
            "id TEXT PRIMARY KEY NOT NULL,
             name TEXT NOT NULL,
             token TEXT NOT NULL UNIQUE,
             grantedAt INTEGER NOT NULL"
        }
        _ => {
            return Err(StoreError::AdoptionRefused(
                crate::store::AdoptionRefusal::SchemaMismatch,
            ))
        }
    };
    connection.execute_batch(&format!("CREATE TABLE {name} ({body});"))?;
    Ok(())
}

pub(crate) fn create_indexes(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE UNIQUE INDEX event_conversation_device_seq ON event(conversationId, device, seq);
         CREATE INDEX event_conversation_seq_device ON event(conversationId, seq, device);
         CREATE INDEX event_conversation_type_seq ON event(conversationId, type, seq);
         CREATE INDEX attachment_message ON attachment(conversationId, messageId);
         CREATE INDEX projectFile_project ON projectFile(projectId);
         CREATE INDEX conversation_list ON conversation(pinned DESC, updatedAt DESC);",
    )?;
    Ok(())
}

pub(crate) fn create(connection: &Connection) -> Result<(), StoreError> {
    for table in TABLES {
        create_table(connection, table, "")?;
    }
    create_indexes(connection)
}

pub(crate) fn columns(connection: &Connection, table: &str) -> Result<Vec<String>, StoreError> {
    let mut statement =
        connection.prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")?;
    let names = statement
        .query_map([table], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(names)
}

pub(crate) fn exists(connection: &Connection, table: &str) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [table],
        |row| row.get(0),
    )?)
}

pub(crate) fn shape(connection: &Connection) -> Result<Vec<String>, StoreError> {
    let mut lines = Vec::new();
    for table in TABLES {
        let mut columns = connection.prepare(
            "SELECT name, type, \"notnull\", ifnull(dflt_value, ''), pk FROM pragma_table_info(?1) ORDER BY cid",
        )?;
        for row in columns.query_map([table], |row| {
            Ok(format!(
                "{table} column {} {} {} {} {}",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?
            ))
        })? {
            lines.push(row?);
        }
        let mut keys = connection.prepare(
            "SELECT \"table\", \"from\", ifnull(\"to\", ''), on_update, on_delete FROM pragma_foreign_key_list(?1) ORDER BY id, seq",
        )?;
        for row in keys.query_map([table], |row| {
            Ok(format!(
                "{table} references {} {} {} {} {}",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?
            ))
        })? {
            lines.push(row?);
        }
        let mut indexes = connection
            .prepare("SELECT name, \"unique\", origin, partial FROM pragma_index_list(?1)")?;
        let listed = indexes
            .query_map([table], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (name, unique, origin, partial) in listed {
            let mut keyed = connection.prepare(
                "SELECT ifnull(name, ''), \"desc\", coll FROM pragma_index_xinfo(?1) WHERE key = 1 ORDER BY seqno",
            )?;
            let keys = keyed
                .query_map([&name], |row| {
                    Ok(format!(
                        "{}:{}:{}",
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?
                .join(",");
            let label = if origin == "c" { name } else { origin };
            lines.push(format!("{table} index {label} {unique} {partial} {keys}"));
        }
    }
    lines.sort();
    Ok(lines)
}

pub(crate) fn fresh_shape() -> Result<Vec<String>, StoreError> {
    let connection = Connection::open_in_memory()?;
    create(&connection)?;
    shape(&connection)
}
