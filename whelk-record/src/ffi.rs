use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use whelk_core::artifact::ArtifactEntry;
use whelk_core::board::BoardCard;
use whelk_core::doc_artifact::DocumentArtifact;
use whelk_core::export::SpeakerLabels;
use whelk_core::metrics::ModelMetrics;
use whelk_core::preset::SharedPreset;
use whelk_core::projection::TimedEvent;
use whelk_core::seal::{Seal, SealReport, SealedRow};
use whelk_core::waiting::{WaitingList, WaitingSession};

use crate::seal::{SealFailure, Wiped};
use crate::store::{AdoptionRefusal, Conversation, Origin, Store, StoreError};

pub mod observe;
pub mod rows;
#[cfg(test)]
mod tests;

pub use observe::{RecordChange, RecordObserver};
pub use rows::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RecordOrigin {
    Apple,
    Android,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum RecordError {
    KeyRejected,
    NewerThanThisBuild { record: i64, build: i64 },
    NoSpace,
    AdoptionRefused { reason: AdoptionRefusal },
    Sqlite { detail: String },
}

impl std::fmt::Display for RecordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for RecordError {}

impl From<StoreError> for RecordError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::KeyRejected => RecordError::KeyRejected,
            StoreError::NewerThanThisBuild { record, build } => {
                RecordError::NewerThanThisBuild { record, build }
            }
            StoreError::NoSpace => RecordError::NoSpace,
            StoreError::AdoptionRefused(reason) => RecordError::AdoptionRefused { reason },
            StoreError::Sqlite(error) => RecordError::Sqlite {
                detail: error.to_string(),
            },
        }
    }
}

impl From<rusqlite::Error> for RecordError {
    fn from(error: rusqlite::Error) -> Self {
        StoreError::from(error).into()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum RecordArchiveError {
    EmptyPassphrase,
    NotAnArchive,
    UnsupportedVersion { version: u32 },
    WrongPassphraseOrDamaged,
    Malformed,
    LogCannotBeRead,
    NoSpace,
    RecordFailed { detail: String },
}

impl std::fmt::Display for RecordArchiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for RecordArchiveError {}

impl From<crate::archive::ArchiveFailure> for RecordArchiveError {
    fn from(failure: crate::archive::ArchiveFailure) -> Self {
        use crate::archive::ArchiveFailure;
        use whelk_core::archive::ArchiveProblem;
        match failure {
            ArchiveFailure::Record(_) => RecordArchiveError::LogCannotBeRead,
            ArchiveFailure::Seal(SealFailure::EmptyPassphrase) => {
                RecordArchiveError::EmptyPassphrase
            }
            ArchiveFailure::Seal(SealFailure::NotAnArchive) => RecordArchiveError::NotAnArchive,
            ArchiveFailure::Seal(SealFailure::UnsupportedVersion(version)) => {
                RecordArchiveError::UnsupportedVersion {
                    version: version.into(),
                }
            }
            ArchiveFailure::Seal(SealFailure::WrongPassphraseOrDamaged) => {
                RecordArchiveError::WrongPassphraseOrDamaged
            }
            ArchiveFailure::Format(ArchiveProblem::Malformed) => RecordArchiveError::Malformed,
            ArchiveFailure::Format(ArchiveProblem::UnsupportedVersion { version }) => {
                RecordArchiveError::UnsupportedVersion { version }
            }
        }
    }
}

impl From<StoreError> for RecordArchiveError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NoSpace => RecordArchiveError::NoSpace,
            other => RecordArchiveError::RecordFailed {
                detail: other.to_string(),
            },
        }
    }
}

impl From<RecordError> for RecordArchiveError {
    fn from(error: RecordError) -> Self {
        match error {
            RecordError::NoSpace => RecordArchiveError::NoSpace,
            other => RecordArchiveError::RecordFailed {
                detail: other.to_string(),
            },
        }
    }
}

#[derive(uniffi::Object)]
pub struct Record {
    writer: Mutex<Store>,
    readers: Vec<Mutex<Store>>,
    next_reader: AtomicUsize,
    observer: Mutex<Option<Arc<dyn RecordObserver>>>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or_default()
}

fn locked(store: &Mutex<Store>) -> MutexGuard<'_, Store> {
    store
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

const CONVERSATION: &[&str] = &["conversation"];
const LOG: &[&str] = &["event", "seal", "conversation"];

impl Record {
    fn assemble(mut writer: Store, readers: Vec<Store>, device_seed: Option<Vec<u8>>) -> Self {
        writer.set_notes_field_ledger(false);
        writer.adopt_device_key(device_seed);
        Self {
            writer: Mutex::new(writer),
            readers: readers.into_iter().map(Mutex::new).collect(),
            next_reader: AtomicUsize::new(0),
            observer: Mutex::new(None),
        }
    }

    pub(crate) fn write<T, E: From<StoreError>>(
        &self,
        body: impl FnOnce(&mut Store) -> Result<(T, RecordChange), E>,
    ) -> Result<T, E> {
        let (value, change) = {
            let mut store = locked(&self.writer);
            store
                .connection
                .execute_batch("BEGIN IMMEDIATE")
                .map_err(|error| E::from(error.into()))?;
            let outcome = body(&mut store).and_then(|done| {
                store
                    .connection
                    .execute_batch("COMMIT")
                    .map(|()| done)
                    .map_err(|error| E::from(error.into()))
            });
            if outcome.is_err() && !store.connection.is_autocommit() {
                store
                    .connection
                    .execute_batch("ROLLBACK")
                    .map_err(|error| E::from(error.into()))?;
            }
            outcome?
        };
        let observer = self
            .observer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(observer) = observer {
            observer.changed(change);
        }
        Ok(value)
    }

    pub(crate) fn read<T>(
        &self,
        body: impl FnOnce(&Store) -> Result<T, StoreError>,
    ) -> Result<T, RecordError> {
        if self.readers.is_empty() {
            return Ok(body(&locked(&self.writer))?);
        }
        let start = self.next_reader.fetch_add(1, Ordering::Relaxed);
        let count = self.readers.len();
        let free =
            (0..count).find_map(|offset| self.readers[(start + offset) % count].try_lock().ok());
        let store = free.unwrap_or_else(|| locked(&self.readers[start % count]));
        Ok(body(&store)?)
    }
}

fn rows_of(rows: Vec<crate::store::StoredRow>) -> Vec<TimedEvent> {
    rows.into_iter()
        .map(|row| TimedEvent {
            timestamp_ms: Some(row.timestamp),
            event_json: row.payload,
        })
        .collect()
}

#[uniffi::export]
impl Record {
    #[uniffi::constructor]
    pub fn open(
        path: String,
        passphrase: Vec<u8>,
        origin: RecordOrigin,
        device_seed: Option<Vec<u8>>,
    ) -> Result<Arc<Self>, RecordError> {
        let key = Wiped(passphrase);
        let path = std::path::Path::new(&path);
        let origin = match origin {
            RecordOrigin::Apple => Origin::Apple,
            RecordOrigin::Android => Origin::Android,
        };
        let writer = Store::open_keyed(path, &key.0, origin)?;
        let readers = vec![
            Store::open_reader(path, &key.0)?,
            Store::open_reader(path, &key.0)?,
        ];
        drop(key);
        Ok(Arc::new(Self::assemble(writer, readers, device_seed)))
    }

    #[uniffi::constructor]
    pub fn in_memory(device_seed: Option<Vec<u8>>) -> Result<Arc<Self>, RecordError> {
        Ok(Arc::new(Self::assemble(
            Store::open_in_memory()?,
            Vec::new(),
            device_seed,
        )))
    }

    pub fn set_observer(&self, observer: Option<Arc<dyn RecordObserver>>) {
        *self
            .observer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = observer;
    }

    pub fn conversations(&self) -> Result<Vec<ConversationRow>, RecordError> {
        self.read(|store| store.conversation_rows())
    }

    pub fn conversation(&self, id: String) -> Result<Option<ConversationRow>, RecordError> {
        self.read(|store| store.conversation_row(&id))
    }

    pub fn conversations_asking_permission(&self) -> Result<Vec<ConversationRow>, RecordError> {
        self.read(|store| store.conversations_asking_permission())
    }

    pub fn create_conversation(&self, row: ConversationRow) -> Result<(), RecordError> {
        self.write(|store| {
            store.insert_conversation_row(&row)?;
            Ok((
                (),
                RecordChange::of(CONVERSATION)
                    .conversation(&row.id)
                    .listed(true),
            ))
        })
    }

    pub fn update_conversation(&self, row: ConversationRow) -> Result<bool, RecordError> {
        self.write(|store| {
            let changed = store.update_conversation_row(&row)?;
            Ok((
                changed,
                RecordChange::of(CONVERSATION)
                    .conversation(&row.id)
                    .listed(changed),
            ))
        })
    }

    pub fn update_conversation_settings(&self, row: ConversationRow) -> Result<bool, RecordError> {
        self.write(|store| {
            let Some(held) = store.conversation_row(&row.id)? else {
                return Ok((false, RecordChange::default()));
            };
            let id = row.id.clone();
            let changed = store.update_conversation_row(&ConversationRow {
                created_at: held.created_at,
                project_id: held.project_id,
                agent_cursor: held.agent_cursor,
                draft: held.draft,
                reasoning_effort: None,
                preset_connector_ids: held.preset_connector_ids,
                pi_cursor: held.pi_cursor,
                ..row
            })?;
            Ok((
                changed,
                RecordChange::of(CONVERSATION)
                    .conversation(&id)
                    .listed(changed),
            ))
        })
    }

    pub fn delete_conversation(&self, id: String) -> Result<(), RecordError> {
        self.write(|store| {
            store.remove_conversation(&id)?;
            Ok((
                (),
                RecordChange::of(&["conversation", "event", "seal", "attachment"])
                    .conversation(&id)
                    .listed(true),
            ))
        })
    }

    pub fn prune_conversations_before(&self, cutoff_ms: i64) -> Result<Vec<String>, RecordError> {
        self.write(|store| {
            let pruned = store.prune_conversations_before(cutoff_ms)?;
            let change = match pruned.is_empty() {
                true => RecordChange::default(),
                false => {
                    RecordChange::of(&["conversation", "event", "seal", "attachment"]).listed(true)
                }
            };
            Ok((pruned, change))
        })
    }

    pub fn set_pinned(&self, id: String, pinned: bool) -> Result<(), RecordError> {
        self.write(|store| {
            store.set_pinned(&id, pinned)?;
            Ok((
                (),
                RecordChange::of(CONVERSATION)
                    .conversation(&id)
                    .listed(true),
            ))
        })
    }

    pub fn set_title(&self, id: String, title: String) -> Result<(), RecordError> {
        self.write(|store| {
            store.rename_conversation(&id, &title)?;
            Ok((
                (),
                RecordChange::of(CONVERSATION)
                    .conversation(&id)
                    .listed(true),
            ))
        })
    }

    pub fn set_model_id(&self, id: String, model_id: Option<String>) -> Result<(), RecordError> {
        self.write(|store| {
            store.set_model_id(&id, model_id.as_deref())?;
            Ok((
                (),
                RecordChange::of(CONVERSATION)
                    .conversation(&id)
                    .listed(true),
            ))
        })
    }

    pub fn set_reasoning_effort(
        &self,
        id: String,
        reasoning_effort: Option<String>,
    ) -> Result<(), RecordError> {
        self.write(|store| {
            store.set_reasoning_effort(&id, reasoning_effort.as_deref())?;
            Ok((
                (),
                RecordChange::of(CONVERSATION)
                    .conversation(&id)
                    .listed(true),
            ))
        })
    }

    pub fn link_to_project(
        &self,
        id: String,
        project_id: Option<String>,
    ) -> Result<(), RecordError> {
        self.write(|store| {
            store.set_project(&id, project_id.as_deref())?;
            Ok((
                (),
                RecordChange::of(CONVERSATION)
                    .conversation(&id)
                    .listed(true),
            ))
        })
    }

    pub fn save_draft(&self, id: String, draft: Option<String>) -> Result<(), RecordError> {
        self.write(|store| {
            store.set_draft(&id, draft.as_deref())?;
            Ok(((), RecordChange::of(CONVERSATION).conversation(&id)))
        })
    }

    pub fn clear_agent_cursor(&self, id: String) -> Result<(), RecordError> {
        self.write(|store| {
            store.clear_agent_cursor(&id)?;
            Ok(((), RecordChange::of(CONVERSATION).conversation(&id)))
        })
    }

    pub fn server_usage(&self, server_id: String) -> Result<ServerUsage, RecordError> {
        self.read(|store| store.server_usage(&server_id))
    }

    pub fn fork_conversation(
        &self,
        parent_id: String,
        after_message: String,
        title: Option<String>,
    ) -> Result<ForkOutcome, RecordError> {
        self.write(|store| {
            let Some(parent) = store.conversation_row(&parent_id)? else {
                return Ok((
                    ForkOutcome {
                        conversation: None,
                        refusal: None,
                    },
                    RecordChange::default(),
                ));
            };
            Ok(fork(store, parent, &after_message, title)?)
        })
    }

    pub fn start_sealed_copy(
        &self,
        conversation_id: String,
        title: Option<String>,
    ) -> Result<ForkOutcome, RecordError> {
        self.write(|store| {
            let Some(parent) = store.conversation_row(&conversation_id)? else {
                return Ok((
                    ForkOutcome {
                        conversation: None,
                        refusal: None,
                    },
                    RecordChange::default(),
                ));
            };
            let payloads = store
                .events(&conversation_id)?
                .into_iter()
                .map(|row| row.payload)
                .collect();
            let Some(cut) = whelk_core::seal::seal_recovery_cut(payloads) else {
                return Ok((
                    ForkOutcome {
                        conversation: None,
                        refusal: Some(whelk_core::fork::ForkRefusal::TurnUnfinished),
                    },
                    RecordChange::default(),
                ));
            };
            Ok(fork(store, parent, &cut, title)?)
        })
    }

    pub fn append(
        &self,
        conversation_id: String,
        events: Vec<NewEvent>,
    ) -> Result<Vec<StoredRow>, RecordError> {
        self.append_with_cursor(conversation_id, events, None)
    }

    pub fn append_from_agent(
        &self,
        conversation_id: String,
        events: Vec<NewEvent>,
        cursor: Option<i64>,
    ) -> Result<Vec<StoredRow>, RecordError> {
        self.append_with_cursor(conversation_id, events, cursor)
    }

    pub fn append_updating(
        &self,
        conversation_id: String,
        events: Vec<NewEvent>,
        update: ConversationUpdate,
    ) -> Result<Vec<StoredRow>, RecordError> {
        self.write(|store| {
            let rows = store.append_rows(&conversation_id, now_ms(), &events, None)?;
            if let Some(binding) = &update.binding {
                store.arm_conversation(
                    &conversation_id,
                    binding.session_id.as_deref().unwrap_or_default(),
                    binding.harness.as_deref().unwrap_or_default(),
                    binding.host.as_deref().unwrap_or_default(),
                    binding.workspace.as_deref().unwrap_or_default(),
                )?;
            }
            if let Some(cursor) = &update.pi_cursor {
                store.set_pi_cursor(&conversation_id, cursor)?;
            }
            let touches = update.binding.is_some()
                || whelk_core::event::touches_conversation(
                    events.iter().map(|event| event.type_tag.as_str()),
                );
            Ok((
                rows,
                RecordChange::of(LOG)
                    .conversation(&conversation_id)
                    .listed(touches),
            ))
        })
    }

    pub fn import_events(
        &self,
        conversation_id: String,
        events: Vec<TimedNewEvent>,
    ) -> Result<Vec<StoredRow>, RecordError> {
        self.write(|store| {
            let rows = store.import_rows(&conversation_id, &events)?;
            let listed = !rows.is_empty();
            Ok((
                rows,
                RecordChange::of(LOG)
                    .conversation(&conversation_id)
                    .listed(listed),
            ))
        })
    }

    pub fn apply_remote_events(&self, events: Vec<RemoteEventRow>) -> Result<u32, RecordError> {
        self.write(|store| {
            let events: Vec<crate::store::RemoteEvent> =
                events.into_iter().map(Into::into).collect();
            let inserted = store.apply_remote_events(&events)?;
            let change = RecordChange::of(&["event", "conversation"])
                .conversations(events.iter().map(|event| event.conversation_id.as_str()))
                .listed(inserted > 0);
            Ok((inserted as u32, change))
        })
    }

    pub fn events(
        &self,
        conversation_id: String,
        after: Option<EventCursor>,
    ) -> Result<Vec<StoredRow>, RecordError> {
        self.read(|store| store.stored_rows(&conversation_id, after.as_ref()))
    }

    pub fn event_count(&self, conversation_id: String) -> Result<u64, RecordError> {
        self.read(|store| {
            store
                .event_count(&conversation_id)
                .map(|count| count as u64)
        })
    }

    pub fn events_to_push(
        &self,
        conversation_id: String,
        device: String,
        after: i64,
    ) -> Result<Vec<StoredRow>, RecordError> {
        self.read(|store| store.rows_to_push(&conversation_id, &device, after))
    }

    pub fn all_events(&self) -> Result<Vec<StoredRow>, RecordError> {
        self.read(|store| store.all_rows())
    }

    pub fn live_tail(&self, conversation_id: String) -> Result<Vec<StoredRow>, RecordError> {
        self.read(|store| store.live_tail(&conversation_id))
    }

    pub fn conversations_with_queued_prompts(&self) -> Result<Vec<String>, RecordError> {
        self.read(|store| store.conversations_with_queued_prompts())
    }

    pub fn queue_payloads(&self, conversation_id: String) -> Result<Vec<String>, RecordError> {
        self.read(|store| store.queue_payloads(&conversation_id))
    }

    pub fn finished_turn_count(&self) -> Result<i64, RecordError> {
        self.read(|store| store.finished_turn_count())
    }

    pub fn last_event_row(&self) -> Result<i64, RecordError> {
        self.read(|store| store.last_event_row())
    }

    pub fn repair_interrupted(
        &self,
        cut_off: String,
        no_reply: String,
        limited_to: Option<Vec<String>>,
    ) -> Result<Vec<String>, RecordError> {
        self.write(|store| {
            let before = store.last_event_row()?;
            let unrepaired =
                store.repair_interrupted(&cut_off, &no_reply, limited_to.as_deref(), now_ms())?;
            let repaired: Vec<String> = store
                .all_rows()?
                .into_iter()
                .filter(|row| row.id > before)
                .map(|row| row.conversation_id)
                .collect();
            let listed = !repaired.is_empty();
            let change = RecordChange::of(LOG)
                .conversations(repaired.iter().map(String::as_str))
                .listed(listed);
            Ok((unrepaired, change))
        })
    }

    pub fn sealed_rows(&self, conversation_id: String) -> Result<Vec<SealedRow>, RecordError> {
        self.read(|store| store.sealed_rows(&conversation_id))
    }

    pub fn record_seal(&self, conversation_id: String) -> Result<Option<Seal>, RecordError> {
        self.read(|store| Ok(store.seals(&conversation_id)?.pop()))
    }

    pub fn put_seal(&self, conversation_id: String, seal: Seal) -> Result<(), RecordError> {
        self.write(|store| {
            store.put_seal(&conversation_id, &seal)?;
            Ok((
                (),
                RecordChange::of(&["seal"]).conversation(&conversation_id),
            ))
        })
    }

    pub fn seal_conversation(
        &self,
        conversation_id: String,
        secret_key: Vec<u8>,
    ) -> Result<Option<Seal>, RecordError> {
        self.write(|store| {
            let seal = store.seal_conversation(&conversation_id, &secret_key)?;
            Ok((
                seal,
                RecordChange::of(&["seal"]).conversation(&conversation_id),
            ))
        })
    }

    pub fn seal_report(&self, conversation_id: String) -> Result<SealReport, RecordError> {
        self.read(|store| store.seal_report(&conversation_id))
    }

    pub fn artifacts(&self, untitled: String) -> Result<Vec<ArtifactEntry>, RecordError> {
        self.read(|store| Ok(crate::archive::artifacts(store, untitled)))
    }

    pub fn documents(
        &self,
        conversation_id: Option<String>,
    ) -> Result<Vec<DocumentArtifact>, RecordError> {
        self.read(|store| Ok(crate::archive::documents(store, conversation_id.as_deref())))
    }

    pub fn board(&self, project_id: String) -> Result<Vec<BoardCard>, RecordError> {
        self.read(|store| Ok(crate::archive::board(store, &project_id)))
    }

    pub fn board_note(&self, conversation_id: String) -> Result<Option<String>, RecordError> {
        self.read(|store| Ok(crate::archive::board_note(store, &conversation_id)))
    }

    pub fn waiting_for_you(&self) -> Result<WaitingList, RecordError> {
        self.read(|store| {
            let sessions = store
                .conversations_asking_permission()?
                .into_iter()
                .map(|conversation| {
                    Ok(WaitingSession {
                        events: rows_of(store.stored_rows(&conversation.id, None)?),
                        conversation_id: conversation.id,
                        title: conversation.title,
                    })
                })
                .collect::<Result<Vec<_>, StoreError>>()?;
            Ok(whelk_core::waiting::waiting_for_you(sessions))
        })
    }

    pub fn usage_metrics(&self) -> Result<Option<Vec<ModelMetrics>>, RecordError> {
        self.read(|store| {
            Ok(whelk_core::metrics::fold_metrics(rows_of(
                store.all_rows()?,
            )))
        })
    }

    pub fn search(&self, query: String) -> Result<SearchResultRows, RecordError> {
        self.read(|store| {
            let results = crate::search::search(store, &query)?;
            Ok(SearchResultRows {
                hits: results
                    .hits
                    .into_iter()
                    .map(|hit| SearchHitRow {
                        conversation_id: hit.conversation_id,
                        conversation_title: hit.conversation_title,
                        when_ms: hit.when_ms,
                        role: hit.role.wire().to_string(),
                        snippet: hit.snippet,
                    })
                    .collect(),
                truncated: results.truncated,
            })
        })
    }

    pub fn export_markdown(
        &self,
        conversation_id: String,
        title: String,
        labels: SpeakerLabels,
    ) -> Result<String, RecordError> {
        self.read(|store| {
            let payloads = store
                .events(&conversation_id)?
                .into_iter()
                .map(|row| row.payload)
                .collect();
            Ok(whelk_core::export::export_markdown(payloads, title, labels))
        })
    }

    pub fn export_json(
        &self,
        conversation_id: String,
        title: String,
    ) -> Result<String, RecordError> {
        self.read(|store| {
            let payloads = store
                .events(&conversation_id)?
                .into_iter()
                .map(|row| row.payload)
                .collect();
            Ok(whelk_core::export::export_json(payloads, title))
        })
    }

    pub fn add_attachments(&self, attachments: Vec<AttachmentRow>) -> Result<(), RecordError> {
        self.write(|store| {
            let change = RecordChange::of(&["attachment"])
                .conversations(attachments.iter().map(|row| row.conversation_id.as_str()));
            let rows: Vec<crate::store::Attachment> =
                attachments.into_iter().map(Into::into).collect();
            store.add_attachments(&rows)?;
            Ok(((), change))
        })
    }

    pub fn replace_attachments(
        &self,
        conversation_id: String,
        message_id: String,
        attachments: Vec<AttachmentRow>,
    ) -> Result<(), RecordError> {
        self.write(|store| {
            let rows: Vec<crate::store::Attachment> =
                attachments.into_iter().map(Into::into).collect();
            store.replace_attachments(&conversation_id, &message_id, &rows)?;
            Ok((
                (),
                RecordChange::of(&["attachment"]).conversation(&conversation_id),
            ))
        })
    }

    pub fn delete_attachments(
        &self,
        conversation_id: String,
        message_id: String,
    ) -> Result<(), RecordError> {
        self.replace_attachments(conversation_id, message_id, Vec::new())
    }

    pub fn attachments_for_message(
        &self,
        conversation_id: Option<String>,
        message_id: String,
    ) -> Result<Vec<AttachmentRow>, RecordError> {
        self.read(|store| {
            Ok(store
                .attachments_for_message(conversation_id.as_deref(), &message_id)?
                .into_iter()
                .map(Into::into)
                .collect())
        })
    }

    pub fn attachments_in(
        &self,
        conversation_id: String,
        with_bytes: bool,
    ) -> Result<Vec<AttachmentRow>, RecordError> {
        self.read(|store| {
            Ok(store
                .attachments_in(&conversation_id)?
                .into_iter()
                .map(|attachment| {
                    let mut row = AttachmentRow::from(attachment);
                    if !with_bytes {
                        row.data = Vec::new();
                    }
                    row
                })
                .collect())
        })
    }

    pub fn attachment_bytes(&self, id: String) -> Result<Option<Vec<u8>>, RecordError> {
        self.read(|store| store.attachment_bytes(&id))
    }

    pub fn projects(&self) -> Result<Vec<ProjectRow>, RecordError> {
        self.read(|store| Ok(store.projects()?.into_iter().map(Into::into).collect()))
    }

    pub fn project(&self, id: String) -> Result<Option<ProjectRow>, RecordError> {
        self.read(|store| Ok(store.project_by_id(&id)?.map(Into::into)))
    }

    pub fn save_project(&self, project: ProjectRow) -> Result<(), RecordError> {
        self.write(|store| {
            store.upsert_project(&project.into())?;
            Ok(((), RecordChange::of(&["project"])))
        })
    }

    pub fn delete_project(&self, id: String) -> Result<(), RecordError> {
        self.write(|store| {
            store.remove_project(&id)?;
            Ok((
                (),
                RecordChange::of(&["project", "projectFile", "conversation"]).listed(true),
            ))
        })
    }

    pub fn project_files(&self, project_id: String) -> Result<Vec<ProjectFileRow>, RecordError> {
        self.read(|store| {
            Ok(store
                .project_files(&project_id)?
                .into_iter()
                .map(Into::into)
                .collect())
        })
    }

    pub fn add_project_file(&self, file: ProjectFileRow) -> Result<(), RecordError> {
        self.write(|store| {
            store.add_project_file(&file.into())?;
            Ok(((), RecordChange::of(&["projectFile"])))
        })
    }

    pub fn remove_project_file(&self, id: String) -> Result<(), RecordError> {
        self.write(|store| {
            store.remove_project_file(&id)?;
            Ok(((), RecordChange::of(&["projectFile"])))
        })
    }

    pub fn servers(&self) -> Result<Vec<ServerRow>, RecordError> {
        self.read(|store| Ok(store.servers()?.into_iter().map(Into::into).collect()))
    }

    pub fn server(&self, id: String) -> Result<Option<ServerRow>, RecordError> {
        self.read(|store| Ok(store.server_by_id(&id)?.map(Into::into)))
    }

    pub fn save_server(&self, server: ServerRow) -> Result<(), RecordError> {
        self.write(|store| {
            store.upsert_server(&server.into())?;
            Ok(((), RecordChange::of(&["server"])))
        })
    }

    pub fn delete_server(&self, id: String) -> Result<(), RecordError> {
        self.write(|store| {
            store.remove_server(&id)?;
            Ok(((), RecordChange::of(&["server"])))
        })
    }

    pub fn presets(&self) -> Result<Vec<PresetRow>, RecordError> {
        self.read(|store| Ok(store.presets()?.into_iter().map(Into::into).collect()))
    }

    pub fn preset(&self, id: String) -> Result<Option<PresetRow>, RecordError> {
        self.read(|store| {
            Ok(store
                .presets()?
                .into_iter()
                .find(|preset| preset.id == id)
                .map(Into::into))
        })
    }

    pub fn save_preset(&self, preset: PresetRow) -> Result<(), RecordError> {
        self.write(|store| {
            store.upsert_preset(&preset.into())?;
            Ok(((), RecordChange::of(&["preset"])))
        })
    }

    pub fn delete_preset(&self, id: String) -> Result<(), RecordError> {
        self.write(|store| {
            store.remove_preset(&id)?;
            Ok(((), RecordChange::of(&["preset"])))
        })
    }

    pub fn record_preset_stamp(&self, id: String, stamp: SharedPreset) -> Result<(), RecordError> {
        self.write(|store| {
            store.record_preset_stamp(&id, &stamp)?;
            Ok(((), RecordChange::of(&["preset"])))
        })
    }

    pub fn mention_grants(&self) -> Result<Vec<MentionGrantRow>, RecordError> {
        self.read(|store| {
            Ok(store
                .mention_grants()?
                .into_iter()
                .map(Into::into)
                .collect())
        })
    }

    pub fn add_mention_grant(&self, grant: MentionGrantRow) -> Result<(), RecordError> {
        self.write(|store| {
            store.add_mention_grant(&grant.into())?;
            Ok(((), RecordChange::of(&["mentionGrant"])))
        })
    }

    pub fn remove_mention_grant(&self, id: String) -> Result<(), RecordError> {
        self.write(|store| {
            store.remove_mention_grant(&id)?;
            Ok(((), RecordChange::of(&["mentionGrant"])))
        })
    }

    pub fn export_archive(&self, passphrase: String) -> Result<Vec<u8>, RecordArchiveError> {
        self.read(|store| Ok(crate::archive::export(store, &passphrase, now_ms())))?
            .map_err(RecordArchiveError::from)
    }

    pub fn import_archive(
        &self,
        sealed: Vec<u8>,
        passphrase: String,
        cut_off: String,
        no_reply: String,
    ) -> Result<ArchiveImportSummary, RecordArchiveError> {
        let plaintext = crate::seal::open(&sealed, &passphrase).map_err(|failure| {
            RecordArchiveError::from(crate::archive::ArchiveFailure::Seal(failure))
        })?;
        self.write(|store| {
            let count = crate::archive::write(store, &plaintext, &crate::mint_id)?;
            let unrepaired = store.repair_interrupted(
                &cut_off,
                &no_reply,
                Some(&count.conversation_ids),
                now_ms(),
            )?;
            let change = RecordChange::of(&["project", "server", "conversation", "event", "seal"])
                .conversations(count.conversation_ids.iter().map(String::as_str))
                .listed(true);
            Ok((
                ArchiveImportSummary {
                    conversations: count.conversations,
                    projects: count.projects,
                    servers: count.servers,
                    servers_needing_keys: count.keys_needed,
                    events_dropped: count.events_dropped,
                    unrepaired,
                },
                change,
            ))
        })
    }
}

impl Record {
    fn append_with_cursor(
        &self,
        conversation_id: String,
        events: Vec<NewEvent>,
        cursor: Option<i64>,
    ) -> Result<Vec<StoredRow>, RecordError> {
        self.write(|store| {
            let rows = store.append_rows(&conversation_id, now_ms(), &events, cursor)?;
            let touches = whelk_core::event::touches_conversation(
                events.iter().map(|event| event.type_tag.as_str()),
            );
            Ok((
                rows,
                RecordChange::of(LOG)
                    .conversation(&conversation_id)
                    .listed(touches),
            ))
        })
    }
}

fn fork(
    store: &mut Store,
    parent: ConversationRow,
    after_message: &str,
    title: Option<String>,
) -> Result<(ForkOutcome, RecordChange), StoreError> {
    let now = now_ms();
    let branch = Conversation {
        id: crate::mint_id("cnv"),
        title: title.unwrap_or_else(|| parent.title.clone()),
        created_at: now,
        updated_at: now,
        pinned: false,
        server_id: parent.server_id.clone(),
        model_id: parent.model_id.clone(),
        system_prompt: parent.system_prompt.clone(),
        reasoning_effort: parent.reasoning_effort.clone(),
        preset_connector_ids: Vec::new(),
    };
    if let Some(refusal) = store.fork_conversation(&parent.id, after_message, &branch)? {
        return Ok((
            ForkOutcome {
                conversation: None,
                refusal: Some(refusal),
            },
            RecordChange::default(),
        ));
    }
    store.set_project(&branch.id, parent.project_id.as_deref())?;
    let Some(conversation) = store.conversation_row(&branch.id)? else {
        return Ok((
            ForkOutcome {
                conversation: None,
                refusal: None,
            },
            RecordChange::default(),
        ));
    };
    let change = RecordChange::of(LOG).conversation(&branch.id).listed(true);
    Ok((
        ForkOutcome {
            conversation: Some(conversation),
            refusal: None,
        },
        change,
    ))
}
