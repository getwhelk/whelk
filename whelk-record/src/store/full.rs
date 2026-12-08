use rusqlite::{params, OptionalExtension};

use super::{Store, StoreError, EVENT_SCHEMA_VERSION};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConversationRow {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub pinned: bool,
    pub server_id: Option<String>,
    pub model_id: Option<String>,
    pub system_prompt: Option<String>,
    pub project_id: Option<String>,
    pub agent_session_id: Option<String>,
    pub agent_harness: Option<String>,
    pub agent_host: Option<String>,
    pub agent_workspace: Option<String>,
    pub agent_cursor: Option<i64>,
    pub draft: Option<String>,
    pub preset_connector_ids: String,
    pub pi_cursor: Option<String>,
    pub reasoning_effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StoredRow {
    pub id: i64,
    pub conversation_id: String,
    pub seq: i64,
    pub timestamp: i64,
    pub schema_version: i64,
    pub type_tag: String,
    pub payload: String,
    pub chain: String,
    pub device: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EventCursor {
    pub seq: i64,
    pub device: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NewEvent {
    pub type_tag: String,
    pub payload: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TimedNewEvent {
    pub timestamp: i64,
    pub type_tag: String,
    pub payload: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServerUsage {
    pub conversations: u32,
    pub armed: u32,
}

const CONVERSATION_COLUMNS: &str = "id, title, createdAt, updatedAt, pinned, serverId, modelId, \
    systemPrompt, projectId, agentSessionId, agentHarness, agentHost, agentWorkspace, \
    agentCursor, draft, presetConnectorIds, piCursor, reasoningEffort";

const ROW_COLUMNS: &str =
    "id, conversationId, seq, timestamp, schemaVersion, type, payload, chain, device";

const ORDERED: &str = "ORDER BY seq, device";

fn conversation_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ConversationRow> {
    Ok(ConversationRow {
        id: row.get(0)?,
        title: row.get(1)?,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
        pinned: row.get::<_, i64>(4)? != 0,
        server_id: row.get(5)?,
        model_id: row.get(6)?,
        system_prompt: row.get(7)?,
        project_id: row.get(8)?,
        agent_session_id: row.get(9)?,
        agent_harness: row.get(10)?,
        agent_host: row.get(11)?,
        agent_workspace: row.get(12)?,
        agent_cursor: row.get(13)?,
        draft: row.get(14)?,
        preset_connector_ids: row.get(15)?,
        pi_cursor: row.get(16)?,
        reasoning_effort: row.get(17)?,
    })
}

fn stored_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredRow> {
    Ok(StoredRow {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        seq: row.get(2)?,
        timestamp: row.get(3)?,
        schema_version: row.get(4)?,
        type_tag: row.get(5)?,
        payload: row.get(6)?,
        chain: row.get(7)?,
        device: row.get(8)?,
    })
}

fn present(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|it| !it.trim().is_empty())
}

impl Store {
    pub fn conversation_rows(&self) -> Result<Vec<ConversationRow>, StoreError> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {CONVERSATION_COLUMNS} FROM conversation ORDER BY pinned DESC, updatedAt DESC"
        ))?;
        let rows = statement.query_map([], conversation_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn conversation_row(&self, id: &str) -> Result<Option<ConversationRow>, StoreError> {
        Ok(self
            .connection
            .query_row(
                &format!("SELECT {CONVERSATION_COLUMNS} FROM conversation WHERE id = ?1"),
                [id],
                conversation_row,
            )
            .optional()?)
    }

    pub fn conversations_asking_permission(&self) -> Result<Vec<ConversationRow>, StoreError> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {CONVERSATION_COLUMNS} FROM conversation WHERE id IN \
             (SELECT conversationId FROM event WHERE type = 'permission_request')"
        ))?;
        let rows = statement.query_map([], conversation_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn insert_conversation_row(&self, row: &ConversationRow) -> Result<(), StoreError> {
        self.connection.execute(
            &format!(
                "INSERT INTO conversation ({CONVERSATION_COLUMNS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)"
            ),
            params![
                row.id,
                row.title,
                row.created_at,
                row.updated_at,
                row.pinned as i64,
                row.server_id,
                row.model_id,
                row.system_prompt,
                row.project_id,
                present(&row.agent_session_id),
                present(&row.agent_harness),
                present(&row.agent_host),
                present(&row.agent_workspace),
                row.agent_cursor,
                row.draft,
                row.preset_connector_ids,
                row.pi_cursor,
                row.reasoning_effort,
            ],
        )?;
        Ok(())
    }

    pub fn update_conversation_row(&self, row: &ConversationRow) -> Result<bool, StoreError> {
        let changed = self.connection.execute(
            "UPDATE conversation SET title = ?2, createdAt = ?3, updatedAt = ?4, pinned = ?5,
                 serverId = ?6, modelId = ?7, systemPrompt = ?8, projectId = ?9,
                 agentSessionId = ?10, agentHarness = ?11, agentHost = ?12, agentWorkspace = ?13,
                 agentCursor = ?14, draft = ?15, presetConnectorIds = ?16, piCursor = ?17,
                 reasoningEffort = ?18
             WHERE id = ?1",
            params![
                row.id,
                row.title,
                row.created_at,
                row.updated_at,
                row.pinned as i64,
                row.server_id,
                row.model_id,
                row.system_prompt,
                row.project_id,
                present(&row.agent_session_id),
                present(&row.agent_harness),
                present(&row.agent_host),
                present(&row.agent_workspace),
                row.agent_cursor,
                row.draft,
                row.preset_connector_ids,
                row.pi_cursor,
                row.reasoning_effort,
            ],
        )?;
        Ok(changed > 0)
    }

    pub fn set_model_id(&self, id: &str, model: Option<&str>) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE conversation SET modelId = ?2 WHERE id = ?1",
            params![id, model],
        )?;
        Ok(())
    }

    pub fn set_reasoning_effort(&self, id: &str, effort: Option<&str>) -> Result<bool, StoreError> {
        let changed = self.connection.execute(
            "UPDATE conversation SET reasoningEffort = ?2 WHERE id = ?1",
            params![id, effort],
        )?;
        Ok(changed > 0)
    }

    pub fn set_draft(&self, id: &str, draft: Option<&str>) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE conversation SET draft = ?2 WHERE id = ?1",
            params![id, draft.filter(|it| !it.is_empty())],
        )?;
        Ok(())
    }

    pub fn set_pi_cursor(&self, id: &str, cursor: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE conversation SET piCursor = ?2 WHERE id = ?1",
            params![id, cursor],
        )?;
        Ok(())
    }

    pub fn clear_agent_cursor(&self, id: &str) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE conversation SET agentCursor = NULL WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn server_usage(&self, server_id: &str) -> Result<ServerUsage, StoreError> {
        Ok(self.connection.query_row(
            "SELECT COUNT(*), COALESCE(SUM(CASE WHEN agentHarness IS NOT NULL THEN 1 ELSE 0 END), 0)
             FROM conversation WHERE serverId = ?1",
            [server_id],
            |row| {
                Ok(ServerUsage {
                    conversations: row.get(0)?,
                    armed: row.get(1)?,
                })
            },
        )?)
    }

    pub fn append_rows(
        &mut self,
        conversation_id: &str,
        timestamp: i64,
        events: &[NewEvent],
        agent_cursor: Option<i64>,
    ) -> Result<Vec<StoredRow>, StoreError> {
        let timed: Vec<TimedNewEvent> = events
            .iter()
            .map(|event| TimedNewEvent {
                timestamp,
                type_tag: event.type_tag.clone(),
                payload: event.payload.clone(),
            })
            .collect();
        let touches = whelk_core::event::touches_conversation(
            events.iter().map(|event| event.type_tag.as_str()),
        );
        self.write_rows(
            conversation_id,
            &timed,
            touches.then_some(timestamp),
            agent_cursor,
        )
    }

    pub fn import_rows(
        &mut self,
        conversation_id: &str,
        events: &[TimedNewEvent],
    ) -> Result<Vec<StoredRow>, StoreError> {
        let Some(last) = events.last() else {
            return Ok(Vec::new());
        };
        self.write_rows(conversation_id, events, Some(last.timestamp), None)
    }

    fn write_rows(
        &mut self,
        conversation_id: &str,
        events: &[TimedNewEvent],
        touched_at: Option<i64>,
        agent_cursor: Option<i64>,
    ) -> Result<Vec<StoredRow>, StoreError> {
        let device_key = self.device_key.clone();
        let device = Self::local_device_id(device_key.as_ref());
        let transaction = self.connection.savepoint()?;
        let first: i64 = transaction.query_row(
            "SELECT COALESCE(MAX(seq), -1) + 1 FROM event WHERE conversationId = ?1",
            params![conversation_id],
            |row| row.get(0),
        )?;
        let mut written = Vec::with_capacity(events.len());
        for (seq, event) in (first..).zip(events) {
            let chain = Self::chain_after(
                &transaction,
                conversation_id,
                &device,
                seq,
                event.timestamp,
                &event.type_tag,
                &event.payload,
            )?;
            transaction.execute(
                "INSERT INTO event
                    (conversationId, seq, timestamp, schemaVersion, type, payload, chain, device)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    conversation_id,
                    seq,
                    event.timestamp,
                    EVENT_SCHEMA_VERSION,
                    event.type_tag,
                    event.payload,
                    chain,
                    device,
                ],
            )?;
            Self::seal_in(
                &transaction,
                device_key.as_ref(),
                conversation_id,
                seq,
                &event.type_tag,
                &chain,
            )?;
            written.push(StoredRow {
                id: transaction.last_insert_rowid(),
                conversation_id: conversation_id.to_string(),
                seq,
                timestamp: event.timestamp,
                schema_version: EVENT_SCHEMA_VERSION,
                type_tag: event.type_tag.clone(),
                payload: event.payload.clone(),
                chain,
                device: device.clone(),
            });
        }
        if let Some(at) = touched_at {
            transaction.execute(
                "UPDATE conversation SET updatedAt = ?1 WHERE id = ?2",
                params![at, conversation_id],
            )?;
        }
        if let Some(cursor) = agent_cursor {
            transaction.execute(
                "UPDATE conversation SET agentCursor = ?2
                 WHERE id = ?1 AND (agentCursor IS NULL OR agentCursor < ?2)",
                params![conversation_id, cursor],
            )?;
        }
        transaction.commit()?;
        Ok(written)
    }

    pub fn stored_rows(
        &self,
        conversation_id: &str,
        after: Option<&EventCursor>,
    ) -> Result<Vec<StoredRow>, StoreError> {
        let (seq, device) = after
            .map(|cursor| (cursor.seq, cursor.device.as_str()))
            .unwrap_or((i64::MIN, ""));
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {ROW_COLUMNS} FROM event WHERE conversationId = ?1
               AND (seq > ?2 OR (seq = ?2 AND device > ?3)) {ORDERED}"
        ))?;
        let rows = statement.query_map(params![conversation_id, seq, device], stored_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn rows_to_push(
        &self,
        conversation_id: &str,
        device: &str,
        after: i64,
    ) -> Result<Vec<StoredRow>, StoreError> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {ROW_COLUMNS} FROM event
             WHERE conversationId = ?1 AND device = ?2 AND seq > ?3 ORDER BY seq"
        ))?;
        let rows = statement.query_map(params![conversation_id, device, after], stored_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn all_rows(&self) -> Result<Vec<StoredRow>, StoreError> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {ROW_COLUMNS} FROM event ORDER BY conversationId, seq, device"
        ))?;
        let rows = statement.query_map([], stored_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn live_tail(&self, conversation_id: &str) -> Result<Vec<StoredRow>, StoreError> {
        let last_done = self
            .connection
            .query_row(
                "SELECT seq, device FROM event WHERE conversationId = ?1 AND type = 'done'
                 ORDER BY seq DESC, device DESC LIMIT 1",
                [conversation_id],
                |row| {
                    Ok(EventCursor {
                        seq: row.get(0)?,
                        device: row.get(1)?,
                    })
                },
            )
            .optional()?;
        self.stored_rows(conversation_id, last_done.as_ref())
    }

    pub fn conversations_with_queued_prompts(&self) -> Result<Vec<String>, StoreError> {
        let mut statement = self
            .connection
            .prepare("SELECT DISTINCT conversationId FROM event WHERE type = 'prompt_queued'")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn queue_payloads(&self, conversation_id: &str) -> Result<Vec<String>, StoreError> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT payload FROM event WHERE conversationId = ?1
               AND type IN ('prompt_queued', 'prompt_dequeued', 'context_snapshot') {ORDERED}"
        ))?;
        let rows = statement.query_map([conversation_id], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn finished_turn_count(&self) -> Result<i64, StoreError> {
        Ok(self.connection.query_row(
            "SELECT COUNT(*) FROM event WHERE type = 'message_end'",
            [],
            |row| row.get(0),
        )?)
    }

    pub fn last_event_row(&self) -> Result<i64, StoreError> {
        Ok(self
            .connection
            .query_row("SELECT COALESCE(MAX(rowid), 0) FROM event", [], |row| {
                row.get(0)
            })?)
    }

    pub fn put_seal(
        &self,
        conversation_id: &str,
        seal: &whelk_core::seal::Seal,
    ) -> Result<(), StoreError> {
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
        Ok(())
    }

    pub fn attachment_bytes(&self, id: &str) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self
            .connection
            .query_row("SELECT data FROM attachment WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()?)
    }

    pub fn attachments_for_message(
        &self,
        conversation_id: Option<&str>,
        message_id: &str,
    ) -> Result<Vec<super::Attachment>, StoreError> {
        let mut statement = self.connection.prepare(
            "SELECT id, conversationId, messageId, kind, mimeType, filename, data, createdAt
             FROM attachment WHERE messageId = ?2 AND (?1 IS NULL OR conversationId = ?1)
             ORDER BY createdAt, rowid",
        )?;
        let rows =
            statement.query_map(params![conversation_id, message_id], Self::attachment_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn replace_attachments(
        &mut self,
        conversation_id: &str,
        message_id: &str,
        attachments: &[super::Attachment],
    ) -> Result<(), StoreError> {
        let transaction = self.connection.savepoint()?;
        transaction.execute(
            "DELETE FROM attachment WHERE conversationId = ?1 AND messageId = ?2",
            params![conversation_id, message_id],
        )?;
        for attachment in attachments {
            Self::insert_attachment(&transaction, attachment)?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn add_attachments(&mut self, attachments: &[super::Attachment]) -> Result<(), StoreError> {
        let transaction = self.connection.savepoint()?;
        for attachment in attachments {
            Self::insert_attachment(&transaction, attachment)?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn record_preset_stamp(
        &self,
        id: &str,
        stamp: &whelk_core::preset::SharedPreset,
    ) -> Result<(), StoreError> {
        self.connection.execute(
            "UPDATE preset
                SET origin = ?2, fingerprint = ?3, signedBy = ?4, signature = ?5, exportedAt = ?6
              WHERE id = ?1",
            params![
                id,
                stamp.origin,
                stamp.fingerprint,
                stamp.signed_by,
                stamp.signature,
                stamp.exported_at
            ],
        )?;
        self.note_sync_fields()
    }

    pub fn repair_interrupted(
        &mut self,
        cut_off: &str,
        no_reply: &str,
        limited_to: Option<&[String]>,
        now: i64,
    ) -> Result<Vec<String>, StoreError> {
        if limited_to.is_some_and(|scope| scope.is_empty()) {
            return Ok(Vec::new());
        }
        let resting = whelk_core::log_repair::RESTING_TAILS
            .iter()
            .map(|tag| format!("'{tag}'"))
            .collect::<Vec<_>>()
            .join(", ");
        let scoped = limited_to
            .map(|scope| {
                let marks = vec!["?"; scope.len()].join(", ");
                format!("AND conversationId IN ({marks})")
            })
            .unwrap_or_default();
        let dangling: Vec<String> = {
            let mut statement = self.connection.prepare(&format!(
                "SELECT conversationId FROM event AS latest
                 WHERE seq = (SELECT MAX(seq) FROM event WHERE conversationId = latest.conversationId)
                   AND device = (
                     SELECT MAX(device) FROM event
                     WHERE conversationId = latest.conversationId AND seq = latest.seq
                   )
                   AND type NOT IN ({resting})
                   AND conversationId NOT IN (
                     SELECT id FROM conversation
                     WHERE agentHarness = 'whelk_daemon' AND agentSessionId IS NOT NULL
                   )
                   {scoped}"
            ))?;
            let rows = statement.query_map(
                rusqlite::params_from_iter(limited_to.unwrap_or_default()),
                |row| row.get::<_, String>(0),
            )?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let mut unrepaired = Vec::new();
        for conversation_id in dangling {
            let rows = self.stored_rows(&conversation_id, None)?;
            let decoded: Option<Vec<whelk_core::event::SessionEvent>> = rows
                .iter()
                .map(|row| serde_json::from_str(&row.payload).ok())
                .collect();
            let Some(events) = decoded else {
                unrepaired.push(conversation_id);
                continue;
            };
            let state = whelk_core::projection::reduce(&events);
            let terminal: Vec<NewEvent> =
                whelk_core::log_repair::terminal_events(&state, cut_off, no_reply)
                    .iter()
                    .filter_map(|event| {
                        Some(NewEvent {
                            type_tag: event.type_tag().to_string(),
                            payload: serde_json::to_string(event).ok()?,
                        })
                    })
                    .collect();
            let last_activity = rows.iter().map(|row| row.timestamp).max().unwrap_or(now);
            self.append_rows(&conversation_id, last_activity, &terminal, None)?;
        }
        Ok(unrepaired)
    }
}
