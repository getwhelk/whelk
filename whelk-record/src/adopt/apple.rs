use rusqlite::Connection;

use super::{schema, Plan};
use crate::store::{AdoptionRefusal, Origin, StoreError};

pub(crate) const MARKER: &str = "whelk-record-v15";

const KNOWN: [&str; 21] = [
    "v1",
    "v2-agent-sessions",
    "v3-server-kind",
    "v4-attachments",
    "v5-projects",
    "v6-agent-binding",
    "v7-pi-cursor",
    "v8-presets",
    "v9-agent-servers",
    "v10-agent-cursor",
    "v11-event-type-index",
    "v12-shared-servers",
    "v13-preset-provenance",
    "v14-event-timestamp-millis",
    "v15-remaining-timestamps-millis",
    "v16-preset-connectors",
    "v17-mention-grants",
    "v18-sealed-record",
    "v19-project-workspace",
    "v20-event-device",
    "v21-event-seq-index",
];

const DAEMON_SESSIONS: &str = "UPDATE conversation
    SET agentSessionId = NULL, agentHarness = NULL,
        agentHost = NULL, agentWorkspace = NULL
    WHERE agentHarness = 'whelk_daemon' AND agentSessionId IS NOT NULL";

pub(crate) fn applied(connection: &Connection) -> Result<Vec<String>, StoreError> {
    let mut statement = connection.prepare("SELECT identifier FROM grdb_migrations")?;
    let identifiers = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(identifiers)
}

pub(super) fn plan(connection: &Connection) -> Result<Plan, StoreError> {
    if !schema::exists(connection, "grdb_migrations")? {
        return Err(StoreError::AdoptionRefused(AdoptionRefusal::SchemaMismatch));
    }
    let applied = applied(connection)?;
    if applied
        .iter()
        .any(|identifier| !KNOWN.contains(&identifier.as_str()))
    {
        return Err(StoreError::NewerThanThisBuild {
            record: applied.len() as i64,
            build: KNOWN.len() as i64,
        });
    }
    let mut fixes = Vec::new();
    if !applied
        .iter()
        .any(|identifier| identifier == "v10-agent-cursor")
    {
        fixes.push(DAEMON_SESSIONS);
    }
    Ok(Plan {
        origin: Origin::Apple,
        fixes,
    })
}

pub(super) fn stamp(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS grdb_migrations (identifier TEXT NOT NULL PRIMARY KEY)",
    )?;
    connection.execute(
        "INSERT OR IGNORE INTO grdb_migrations (identifier) VALUES (?1)",
        [MARKER],
    )?;
    Ok(())
}
