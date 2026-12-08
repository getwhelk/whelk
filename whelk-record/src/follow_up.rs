use rusqlite::params;
use whelk_core::event::{
    PromptDequeued, PromptQueued, QueueId, QueueOutcome, QueueReason, SessionEvent,
};
use whelk_core::outbox::{follow_up_sent, OutboxState};
use whelk_core::projection::QueuedPrompt;

use crate::attachment::Attachment as Draft;
use crate::store::{Attachment, Store, StoreError};

pub fn status(prompt: &QueuedPrompt) -> &'static str {
    match prompt.state {
        OutboxState::Failed => "Not sent. Your server didn't take it.",
        OutboxState::Delivered => "Your server holds it. It runs after this turn.",
        OutboxState::Queued => "Queued. It goes next.",
    }
}

impl Store {
    pub fn queue_follow_up(
        &mut self,
        conversation_id: &str,
        text: String,
        files: &[Draft],
        now: i64,
    ) -> Result<String, StoreError> {
        let queue_id = crate::mint_id("q");
        let queued = SessionEvent::PromptQueued(PromptQueued {
            queue_id: QueueId::from(queue_id.as_str()),
            text,
            reason: QueueReason::FollowUp,
            not_before: None,
        });
        self.append_lines(conversation_id, now, vec![line(&queued)])?;
        for (index, file) in files.iter().enumerate() {
            self.add_attachment(&Attachment {
                id: format!("att-{queue_id}-{index}"),
                conversation_id: conversation_id.to_string(),
                message_id: queue_id.clone(),
                kind: file.kind.wire().to_string(),
                mime_type: file.mime_type.clone(),
                filename: file.filename.clone(),
                data: file.bytes.clone(),
                created_at: now,
            })?;
        }
        Ok(queue_id)
    }

    pub fn image_urls(&self, conversation_id: &str, message_id: &str) -> Vec<String> {
        let rows = self
            .attachments_for(conversation_id, message_id)
            .unwrap_or_default();
        rows.iter()
            .filter(|row| row.kind == "image")
            .map(|row| {
                format!(
                    "data:{};base64,{}",
                    row.mime_type,
                    crate::attachment::base64(&row.data)
                )
            })
            .collect()
    }

    pub fn mention_follow_up(
        &mut self,
        conversation_id: &str,
        queue_id: &str,
        text: &str,
        snapshots: Vec<whelk_core::event::ContextSnapshot>,
        now: i64,
    ) -> String {
        let stamped: Vec<_> = snapshots
            .into_iter()
            .map(|mut snapshot| {
                snapshot.message_id = whelk_core::event::MessageId::from(queue_id);
                snapshot
            })
            .collect();
        let lines = stamped
            .iter()
            .map(|it| line(&SessionEvent::ContextSnapshot(it.clone())))
            .collect();
        let _ = self.append_lines(conversation_id, now, lines);
        whelk_core::mention::prompt_with_mentions(text, &stamped)
    }

    pub fn settle_follow_up(
        &mut self,
        conversation_id: &str,
        queue_id: &str,
        outcome: QueueOutcome,
        now: i64,
    ) -> Result<(), StoreError> {
        let settled = SessionEvent::PromptDequeued(PromptDequeued {
            queue_id: QueueId::from(queue_id),
            outcome,
        });
        self.append_lines(conversation_id, now, vec![line(&settled)])
    }

    pub fn deliver_follow_up(
        &mut self,
        conversation_id: &str,
        queue_id: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        let lines = self.with_follow_ups(conversation_id, vec![line(&follow_up_sent(queue_id))])?;
        self.append_lines(conversation_id, now, lines)
    }

    pub fn with_follow_ups(
        &self,
        conversation_id: &str,
        incoming: Vec<String>,
    ) -> Result<Vec<String>, StoreError> {
        if !incoming.iter().any(|line| line.contains("prompt_dequeued")) {
            return Ok(incoming);
        }
        let mut statement = self.connection.prepare(&format!(
            "SELECT payload FROM event WHERE conversationId = ?1 \
             AND type IN ('prompt_queued', 'prompt_dequeued', 'context_snapshot') ORDER BY {}",
            whelk_core::merge::MERGE_ORDER_SQL
        ))?;
        let recorded = statement
            .query_map(params![conversation_id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(whelk_core::outbox::deliver_follow_ups(recorded, incoming))
    }

    fn append_lines(
        &mut self,
        conversation_id: &str,
        now: i64,
        lines: Vec<String>,
    ) -> Result<(), StoreError> {
        let rows: Vec<(String, String)> = lines
            .into_iter()
            .filter_map(|line| {
                let value: serde_json::Value = serde_json::from_str(&line).ok()?;
                Some((value.get("type")?.as_str()?.to_string(), line))
            })
            .collect();
        self.append_batch(conversation_id, now, &rows)
    }
}

fn line(event: &SessionEvent) -> String {
    serde_json::to_string(event).unwrap_or_default()
}
