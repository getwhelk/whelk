use rusqlite::Connection;
use whelk_core::seal::{Seal, SealReport, SealedRow};

use crate::store::{AdoptionRefusal, Origin, Store, StoreError, APPLICATION_ID, DATABASE_VERSION};

mod android;
pub(crate) mod apple;
pub(crate) mod schema;

const LAST_RUST_VERSION: i64 = 10;

const MILLISECOND_COLUMNS: [(&str, &str); 9] = [
    ("conversation", "createdAt"),
    ("conversation", "updatedAt"),
    ("event", "timestamp"),
    ("attachment", "createdAt"),
    ("server", "createdAt"),
    ("preset", "createdAt"),
    ("project", "createdAt"),
    ("projectFile", "createdAt"),
    ("mentionGrant", "grantedAt"),
];

pub(crate) struct Plan {
    origin: Origin,
    fixes: Vec<&'static str>,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Steps,
    Created,
    Copied,
    Swapped,
    Fixed,
    Checked,
    Stamped,
}

#[cfg(test)]
pub(crate) const STAGES: [Stage; 7] = [
    Stage::Steps,
    Stage::Created,
    Stage::Copied,
    Stage::Swapped,
    Stage::Fixed,
    Stage::Checked,
    Stage::Stamped,
];

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    At(Stage),
    NoRoom,
}

#[cfg(test)]
thread_local! {
    pub(crate) static FAULT: std::cell::Cell<Option<Fault>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn reached(stage: Stage) -> Result<(), StoreError> {
    if FAULT.with(|fault| fault.get()) == Some(Fault::At(stage)) {
        return Err(StoreError::Sqlite(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR),
            Some(format!("injected at {stage:?}")),
        )));
    }
    Ok(())
}

#[cfg(test)]
fn limit_room(connection: &Connection) -> Result<(), StoreError> {
    if FAULT.with(|fault| fault.get()) == Some(Fault::NoRoom) {
        let pages: i64 = connection.query_row("PRAGMA page_count", [], |row| row.get(0))?;
        connection.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))?;
    }
    Ok(())
}

macro_rules! reached {
    ($stage:ident) => {
        #[cfg(test)]
        reached(Stage::$stage)?;
    };
}

pub(crate) fn prepare(connection: &Connection, origin: Origin) -> Result<(), StoreError> {
    let application_id: i64 =
        connection.query_row("PRAGMA application_id", [], |row| row.get(0))?;
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if application_id == APPLICATION_ID {
        if version > DATABASE_VERSION {
            return Err(StoreError::NewerThanThisBuild {
                record: version,
                build: DATABASE_VERSION,
            });
        }
        return Ok(());
    }
    let objects: i64 =
        connection.query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))?;
    if objects == 0 {
        return transaction(connection, |connection| create(connection, origin));
    }
    let plan = match origin {
        Origin::Apple => apple::plan(connection)?,
        Origin::Android => android::plan(version)?,
        Origin::Rust => rust_plan(version)?,
    };
    connection.execute_batch("PRAGMA foreign_keys = OFF")?;
    #[cfg(test)]
    limit_room(connection)?;
    transaction(connection, |connection| rebuild(connection, &plan))?;
    connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    Ok(())
}

fn rust_plan(version: i64) -> Result<Plan, StoreError> {
    if version > LAST_RUST_VERSION {
        return Err(StoreError::NewerThanThisBuild {
            record: version,
            build: DATABASE_VERSION,
        });
    }
    Ok(Plan {
        origin: Origin::Rust,
        fixes: Vec::new(),
    })
}

fn transaction(
    connection: &Connection,
    body: impl FnOnce(&Connection) -> Result<(), StoreError>,
) -> Result<(), StoreError> {
    connection.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = body(connection).and_then(|()| Ok(connection.execute_batch("COMMIT")?));
    if outcome.is_err() && !connection.is_autocommit() {
        connection.execute_batch("ROLLBACK")?;
    }
    outcome
}

fn create(connection: &Connection, origin: Origin) -> Result<(), StoreError> {
    schema::create(connection)?;
    stamp(connection, origin)
}

fn stamp(connection: &Connection, origin: Origin) -> Result<(), StoreError> {
    if origin == Origin::Apple {
        apple::stamp(connection)?;
    }
    connection.pragma_update(None, "application_id", APPLICATION_ID)?;
    connection.pragma_update(None, "user_version", DATABASE_VERSION)?;
    Ok(())
}

fn rebuild(connection: &Connection, plan: &Plan) -> Result<(), StoreError> {
    if plan.origin == Origin::Rust {
        Store::rust_steps(connection)?;
    }
    reached!(Steps);
    let held: Vec<&str> = schema::TABLES
        .into_iter()
        .filter(|table| schema::exists(connection, table).unwrap_or(false))
        .collect();
    let counts = counts(connection, &held)?;
    let reports = reports(connection)?;

    for table in schema::TABLES {
        schema::create_table(connection, table, "_v15")?;
    }
    reached!(Created);
    for table in &held {
        copy(connection, plan.origin, table)?;
    }
    reached!(Copied);
    for table in &held {
        connection.execute_batch(&format!("DROP TABLE \"{table}\""))?;
    }
    for table in schema::TABLES {
        connection.execute_batch(&format!(
            "ALTER TABLE \"{table}_v15\" RENAME TO \"{table}\""
        ))?;
    }
    schema::create_indexes(connection)?;
    reached!(Swapped);
    for fix in &plan.fixes {
        connection.execute_batch(fix)?;
    }
    reached!(Fixed);
    check(connection, &held, &counts, &reports)?;
    reached!(Checked);
    stamp(connection, plan.origin)?;
    reached!(Stamped);
    Ok(())
}

fn counts(connection: &Connection, tables: &[&str]) -> Result<Vec<i64>, StoreError> {
    tables
        .iter()
        .map(|table| {
            Ok(
                connection.query_row(&format!("SELECT count(*) FROM \"{table}\""), [], |row| {
                    row.get(0)
                })?,
            )
        })
        .collect()
}

fn millis(column: &str) -> String {
    format!(
        "CASE typeof(\"{column}\") WHEN 'text' THEN CAST(ROUND((julianday(\"{column}\") - 2440587.5) * 86400000.0) AS INTEGER) ELSE \"{column}\" END"
    )
}

fn seconds(column: &str) -> String {
    format!(
        "CASE typeof(\"{column}\") WHEN 'text' THEN CAST((julianday(\"{column}\") - 2440587.5) * 86400.0 AS INTEGER) ELSE \"{column}\" END"
    )
}

fn expression(origin: Origin, table: &str, column: &str) -> String {
    match (origin, table, column) {
        (Origin::Apple, "mentionGrant", "grantedAt") => "\"grantedAt\" / 1000".to_string(),
        (_, "preset", "exportedAt") => seconds(column),
        _ if MILLISECOND_COLUMNS.contains(&(table, column)) => millis(column),
        _ => format!("\"{column}\""),
    }
}

fn copy(connection: &Connection, origin: Origin, table: &str) -> Result<(), StoreError> {
    let held = schema::columns(connection, table)?;
    let shared: Vec<String> = schema::columns(connection, &format!("{table}_v15"))?
        .into_iter()
        .filter(|column| held.contains(column))
        .collect();
    let named = shared
        .iter()
        .map(|column| format!("\"{column}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let selected = shared
        .iter()
        .map(|column| expression(origin, table, column))
        .collect::<Vec<_>>()
        .join(", ");
    connection.execute_batch(&format!(
        "INSERT INTO \"{table}_v15\" ({named}) SELECT {selected} FROM \"{table}\""
    ))?;
    Ok(())
}

pub(crate) fn reports(connection: &Connection) -> Result<Vec<(String, SealReport)>, StoreError> {
    if !schema::exists(connection, "conversation")? || !schema::exists(connection, "event")? {
        return Ok(Vec::new());
    }
    let columns = schema::columns(connection, "event")?;
    let held = |column: &str| {
        if columns.iter().any(|it| it == column) {
            format!("\"{column}\"")
        } else {
            "''".to_string()
        }
    };
    let rows_sql = format!(
        "SELECT seq, {}, type, payload, {}, {} FROM event WHERE conversationId = ?1 ORDER BY seq, {}",
        millis("timestamp"),
        held("chain"),
        held("device"),
        held("device"),
    );
    let sealed = schema::exists(connection, "seal")?;
    let mut ids = connection.prepare("SELECT id FROM conversation ORDER BY id")?;
    let ids = ids
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut rows = connection.prepare(&rows_sql)?;
    let mut reports = Vec::with_capacity(ids.len());
    for id in ids {
        let log = rows
            .query_map([&id], |row| {
                Ok(SealedRow {
                    seq: row.get::<_, i64>(0)? as u64,
                    timestamp: row.get(1)?,
                    type_tag: row.get(2)?,
                    payload: row.get(3)?,
                    chain: row.get(4)?,
                    device: row.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let seal = if sealed {
            last_seal(connection, &id)?
        } else {
            None
        };
        reports.push((id, whelk_core::seal::verify_record(log, seal)));
    }
    Ok(reports)
}

fn last_seal(connection: &Connection, conversation_id: &str) -> Result<Option<Seal>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT seq, chain, device, signature FROM seal WHERE conversationId = ?1 ORDER BY seq DESC LIMIT 1",
    )?;
    let mut rows = statement.query_map([conversation_id], |row| {
        Ok(Seal {
            seq: row.get::<_, i64>(0)? as u64,
            chain: row.get(1)?,
            device: row.get(2)?,
            signature: row.get(3)?,
        })
    })?;
    Ok(rows.next().transpose()?)
}

fn refused(reason: AdoptionRefusal) -> StoreError {
    StoreError::AdoptionRefused(reason)
}

fn check(
    connection: &Connection,
    held: &[&str],
    before: &[i64],
    reports_before: &[(String, SealReport)],
) -> Result<(), StoreError> {
    for ((table, count), expected) in held.iter().zip(counts(connection, held)?).zip(before) {
        if count != *expected {
            return Err(refused(AdoptionRefusal::CountMismatch {
                table: table.to_string(),
            }));
        }
    }
    let mut orphans = connection.prepare("PRAGMA foreign_key_check")?;
    if let Some(table) = orphans
        .query_map([], |row| row.get::<_, String>(0))?
        .next()
        .transpose()?
    {
        return Err(refused(AdoptionRefusal::CountMismatch { table }));
    }
    let after = reports(connection)?;
    for (conversation, report) in reports_before {
        let same = after
            .iter()
            .find(|(id, _)| id == conversation)
            .is_some_and(|(_, held)| held == report);
        if !same {
            return Err(refused(AdoptionRefusal::SealChanged {
                conversation: conversation.clone(),
            }));
        }
    }
    if schema::shape(connection)? != schema::fresh_shape()? {
        return Err(refused(AdoptionRefusal::SchemaMismatch));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
