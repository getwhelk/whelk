use whelk_core::archive::{
    decode_archive, encode_archive, ArchiveProblem, ArchivedConversation, ArchivedEvent,
    ArchivedProject, ArchivedServer, RecordArchive, ARCHIVE_VERSION,
};

use crate::seal::SealFailure;
use crate::store::{Conversation, Project, Server, Store, StoreError};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImportCount {
    pub conversations: u32,
    pub servers: u32,
    pub projects: u32,
    pub keys_needed: u32,
    pub events_dropped: u32,
    pub conversation_ids: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ArchiveFailure {
    Record(String),
    Seal(SealFailure),
    Format(ArchiveProblem),
}

impl std::fmt::Display for ArchiveFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Record(_) => {
                f.write_str("Your record could not be read, so nothing was written.")
            }
            Self::Seal(failure) => failure.fmt(f),
            Self::Format(ArchiveProblem::Malformed) => {
                f.write_str("That archive could not be read, so nothing was imported.")
            }
            Self::Format(ArchiveProblem::UnsupportedVersion { .. }) => f.write_str(
                "This archive was written by a newer version of Whelk. Update the app to read it.",
            ),
        }
    }
}

impl std::error::Error for ArchiveFailure {}

pub const SECTION: &str = "Your record";
pub const FOOTER: &str = "An archive holds every chat, project and server, with the log \
                          behind each turn. It is encrypted with a passphrase you choose. API keys \
                          stay in the keyring and never go in the file.";
pub const EXPORT: &str = "Export your record";
pub const IMPORT: &str = "Import a record";
pub const EXPORT_TITLE: &str = "Choose a passphrase";
pub const EXPORT_WARNING: &str =
    "Nothing can open the archive without this passphrase, and nothing can recover it.";
pub const IMPORT_TITLE: &str = "Passphrase";
pub const IMPORT_MESSAGE: &str = "The passphrase this archive was written with.";
pub const PASSPHRASE: &str = "Passphrase";
pub const PASSPHRASE_AGAIN: &str = "Passphrase again";
pub const PASSPHRASE_REQUIRED: &str =
    "An archive needs a passphrase. Nothing else protects the file.";
pub const PASSPHRASE_MISMATCH: &str = "The two passphrases are different. Nothing was written.";
pub const EXPORT_DONE: &str = "Your record was written to that file.";
pub const EXPORT_WORKING: &str = "Writing your record…";
pub const IMPORT_WORKING: &str = "Opening that archive…";
pub const EXPORT_LOST: &str = "That export was interrupted, so nothing was written. Try it again.";
pub const UNREADABLE: &str = "That file could not be read, so nothing was imported.";
pub const IMPORT_FAILED: &str = "That archive could not be read, so nothing was imported.";
pub const IMPORT_EMPTY: &str = "That archive holds no chats, so nothing was added.";
pub const HEADING: &str = SECTION;

pub fn artifacts(store: &Store, untitled: String) -> Vec<whelk_core::artifact::ArtifactEntry> {
    whelk_core::artifact::fold_artifacts(logged_events(store, |_| true), untitled)
}

pub fn documents(
    store: &Store,
    conversation: Option<&str>,
) -> Vec<whelk_core::doc_artifact::DocumentArtifact> {
    whelk_core::doc_artifact::fold_documents(logged_events(store, |id| {
        conversation.is_none_or(|only| only == id)
    }))
}

pub fn board(store: &Store, project_id: &str) -> Vec<whelk_core::board::BoardCard> {
    let in_project = |id: &str| store.project_for(id).ok().flatten().as_deref() == Some(project_id);
    whelk_core::board::fold_board(logged_events(store, in_project))
}

pub fn board_note(store: &Store, conversation_id: &str) -> Option<String> {
    whelk_core::board::board_edit_note(logged_events(store, |id| id == conversation_id))
}

pub fn edit_card(
    store: &mut Store,
    card: &whelk_core::board::BoardCard,
    item: u32,
    value: String,
    now_ms: i64,
) -> Result<(), String> {
    let edit = whelk_core::event::SessionEvent::CardEdit(whelk_core::event::CardEdit {
        card_id: card.card_id.clone(),
        item,
        value,
    });
    let payload = serde_json::to_string(&edit).map_err(|e| e.to_string())?;
    store
        .append(&card.conversation_id, edit.type_tag(), now_ms, &payload)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn logged_events(
    store: &Store,
    keep: impl Fn(&str) -> bool,
) -> Vec<whelk_core::artifact::LoggedEvent> {
    let Ok(conversations) = store.conversations() else {
        return Vec::new();
    };
    let mut events: Vec<whelk_core::artifact::LoggedEvent> = Vec::new();
    for conversation in conversations.into_iter().filter(|it| keep(&it.id)) {
        let Ok(rows) = store.events(&conversation.id) else {
            continue;
        };
        events.extend(
            rows.into_iter()
                .map(|row| whelk_core::artifact::LoggedEvent {
                    conversation_id: conversation.id.clone(),
                    timestamp_ms: row.timestamp,
                    event_json: row.payload,
                }),
        );
    }
    events
}

pub fn archive_of(store: &Store, now_ms: i64) -> Result<RecordArchive, String> {
    let projects = store.projects().map_err(|e| e.to_string())?;
    let servers = store.servers().map_err(|e| e.to_string())?;
    let conversations = store.conversations().map_err(|e| e.to_string())?;

    let archived_projects: Vec<ArchivedProject> = projects
        .iter()
        .map(|project| ArchivedProject {
            name: project.name.clone(),
            system_prompt: (!project.system_prompt.is_empty())
                .then(|| project.system_prompt.clone()),
            created_at_ms: project.created_at,
        })
        .collect();

    let archived_servers: Vec<ArchivedServer> = servers
        .iter()
        .map(|server| ArchivedServer {
            name: server.name.clone(),
            base_url: server.base_url.clone(),
            kind: server.kind.clone(),
            dialect: server.dialect.clone(),
            default_model: server.default_model.clone(),
            needs_key: server.has_api_key,
        })
        .collect();

    let mut archived_conversations = Vec::with_capacity(conversations.len());
    for conversation in &conversations {
        let rows = store
            .events(&conversation.id)
            .map_err(|_| format!("The log of \"{}\" could not be read.", conversation.title))?;
        let project = store
            .project_for(&conversation.id)
            .ok()
            .flatten()
            .and_then(|id| projects.iter().position(|project| project.id == id))
            .map(|index| index as u32);
        archived_conversations.push(ArchivedConversation {
            title: conversation.title.clone(),
            created_at_ms: conversation.created_at,
            updated_at_ms: conversation.updated_at,
            pinned: conversation.pinned,
            model_id: conversation.model_id.clone(),
            system_prompt: conversation.system_prompt.clone(),
            project,
            events: rows
                .iter()
                .map(|row| ArchivedEvent {
                    timestamp_ms: row.timestamp,
                    event_json: row.payload.clone(),
                })
                .collect(),
        });
    }

    Ok(RecordArchive {
        version: ARCHIVE_VERSION,
        written_at_ms: now_ms,
        projects: archived_projects,
        servers: archived_servers,
        conversations: archived_conversations,
    })
}

pub fn plaintext(store: &Store, now_ms: i64) -> Result<Vec<u8>, ArchiveFailure> {
    let archive = archive_of(store, now_ms).map_err(ArchiveFailure::Record)?;
    Ok(encode_archive(archive).into_bytes())
}

pub fn write(
    store: &mut Store,
    plaintext: &[u8],
    mint_id: &dyn Fn(&str) -> String,
) -> Result<ImportCount, ArchiveFailure> {
    let archive = archive_from(plaintext)?;
    let rows = rows_of(&archive, mint_id);
    store
        .import_archive(&rows.projects, &rows.servers, &rows.conversations)
        .map_err(|error| ArchiveFailure::Record(error.to_string()))?;
    let held: usize = archive
        .conversations
        .iter()
        .map(|conversation| conversation.events.len())
        .sum();
    let kept: usize = rows
        .conversations
        .iter()
        .map(|(_, _, events)| events.len())
        .sum();
    Ok(ImportCount {
        events_dropped: (held - kept) as u32,
        conversation_ids: rows
            .conversations
            .iter()
            .map(|(conversation, _, _)| conversation.id.clone())
            .collect(),
        conversations: rows.conversations.len() as u32,
        servers: rows.servers.len() as u32,
        projects: rows.projects.len() as u32,
        keys_needed: archive
            .servers
            .iter()
            .filter(|server| server.needs_key)
            .count() as u32,
    })
}

pub fn export(store: &Store, passphrase: &str, now_ms: i64) -> Result<Vec<u8>, ArchiveFailure> {
    let bytes = plaintext(store, now_ms)?;
    crate::seal::seal(&bytes, passphrase).map_err(ArchiveFailure::Seal)
}

pub fn import(
    store: &mut Store,
    sealed: &[u8],
    passphrase: &str,
    mint_id: &dyn Fn(&str) -> String,
) -> Result<ImportCount, ArchiveFailure> {
    let plaintext = crate::seal::open(sealed, passphrase).map_err(ArchiveFailure::Seal)?;
    write(store, &plaintext, mint_id)
}

fn archive_from(plaintext: &[u8]) -> Result<RecordArchive, ArchiveFailure> {
    let read = decode_archive(String::from_utf8_lossy(plaintext).to_string());
    if let Some(problem) = read.problem {
        return Err(ArchiveFailure::Format(problem));
    }
    read.archive
        .ok_or(ArchiveFailure::Format(ArchiveProblem::Malformed))
}

struct Rows {
    projects: Vec<Project>,
    servers: Vec<Server>,
    #[allow(clippy::type_complexity)]
    conversations: Vec<(Conversation, Option<usize>, Vec<(String, String, i64)>)>,
}

fn rows_of(archive: &RecordArchive, mint_id: &dyn Fn(&str) -> String) -> Rows {
    let projects: Vec<Project> = archive
        .projects
        .iter()
        .map(|project| Project {
            id: mint_id("prj"),
            name: project.name.clone(),
            system_prompt: project.system_prompt.clone().unwrap_or_default(),
            created_at: project.created_at_ms,
            workspace: None,
        })
        .collect();

    let servers: Vec<Server> = archive
        .servers
        .iter()
        .map(|server| Server {
            id: mint_id("srv"),
            name: server.name.clone(),
            base_url: server.base_url.clone(),
            kind: server.kind.clone(),
            dialect: server.dialect.clone(),
            default_model: server.default_model.clone(),
            has_api_key: false,
            workspace: None,
            cached_models_json: None,
            created_at: archive.written_at_ms,
            shared_from: None,
        })
        .collect();

    let conversations = archive
        .conversations
        .iter()
        .map(|conversation| {
            let row = Conversation {
                id: mint_id("cnv"),
                title: conversation.title.clone(),
                created_at: conversation.created_at_ms,
                updated_at: conversation.updated_at_ms,
                pinned: conversation.pinned,
                server_id: None,
                model_id: conversation.model_id.clone(),
                system_prompt: conversation.system_prompt.clone(),
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            };
            let events = conversation
                .events
                .iter()
                .filter_map(|event| {
                    let decoded =
                        serde_json::from_str::<whelk_core::event::SessionEvent>(&event.event_json)
                            .ok()?;
                    Some((
                        decoded.type_tag().to_string(),
                        event.event_json.clone(),
                        event.timestamp_ms,
                    ))
                })
                .collect();
            let project = conversation
                .project
                .map(|index| index as usize)
                .filter(|index| *index < projects.len());
            (row, project, events)
        })
        .collect();

    Rows {
        projects,
        servers,
        conversations,
    }
}

pub fn import_sentence(count: &ImportCount) -> String {
    if count.conversations == 0 {
        return IMPORT_EMPTY.to_string();
    }
    let conversations = plural(count.conversations, "conversation", "conversations");
    let projects = plural(count.projects, "project", "projects");
    let servers = plural(count.servers, "server", "servers");
    let mut sentence = format!("{conversations}, {projects} and {servers} were added.");
    if count.keys_needed == 1 {
        sentence.push_str(
            " 1 of those servers needs its API key again, because keys never travel in an \
             archive.",
        );
    } else if count.keys_needed > 1 {
        sentence.push_str(&format!(
            " {} of those servers need their API key again, because keys never travel in an \
             archive.",
            count.keys_needed
        ));
    }
    sentence
}

fn plural(count: u32, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

pub fn stamped_name(stamp: &str) -> String {
    format!("whelk-record-{stamp}.whelkarchive")
}

pub fn store_failure(error: StoreError) -> ArchiveFailure {
    ArchiveFailure::Record(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("whelk-archive-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("archive-{unique}.sqlite"));
        let _ = std::fs::remove_file(&path);
        Store::open(&path, "test-key").expect("opens")
    }

    fn conversation(id: &str, title: &str) -> Conversation {
        Conversation {
            id: id.to_string(),
            title: title.to_string(),
            created_at: 100,
            updated_at: 200,
            pinned: false,
            server_id: None,
            model_id: Some("a-model".to_string()),
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        }
    }

    fn server(id: &str, url: &str) -> Server {
        Server {
            id: id.to_string(),
            name: "Studio".to_string(),
            base_url: url.to_string(),
            kind: "openai_compat".to_string(),
            dialect: "generic".to_string(),
            default_model: None,
            has_api_key: true,
            workspace: None,
            cached_models_json: None,
            created_at: 0,
            shared_from: None,
        }
    }

    fn ids() -> impl Fn(&str) -> String {
        let counter = std::cell::Cell::new(0);
        move |prefix: &str| {
            counter.set(counter.get() + 1);
            format!("{prefix}-{}", counter.get())
        }
    }

    #[test]
    fn a_record_survives_a_round_trip() {
        let mut source = store();
        source
            .create_conversation_with_events(
                &conversation("c1", "A talk"),
                &[("done".to_string(), r#"{"type":"done"}"#.to_string(), 150)],
            )
            .expect("written");

        let sealed = export(&source, "correct horse", 1_800_000_000_000).expect("seals");

        let mut target = store();
        let count = import(&mut target, &sealed, "correct horse", &ids()).expect("opens");
        assert_eq!(count.conversations, 1);

        let restored = target.conversations().expect("list");
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].title, "A talk");
        assert_eq!(restored[0].model_id.as_deref(), Some("a-model"));
        assert_eq!(restored[0].created_at, 100);
        let events = target.events(&restored[0].id).expect("events");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].payload, r#"{"type":"done"}"#);
        assert_eq!(events[0].timestamp, 150);
        assert_eq!(count.events_dropped, 0);
    }

    #[test]
    fn an_archive_written_by_the_shipped_format_still_imports() {
        let mut target = store();
        let count = import(&mut target, PINNED_ARCHIVE, PINNED_PASSPHRASE, &ids())
            .expect("the pinned archive opens with its passphrase");

        assert_eq!(
            count.conversations, 1,
            "the pinned archive carries one conversation"
        );
        assert_eq!(count.servers, 1, "and one server");
        assert_eq!(count.projects, 1, "and one project");
        assert_eq!(
            count.keys_needed, 1,
            "the pinned server held a key, so the reader must ask for it again"
        );

        let restored = target.conversations().expect("list");
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].title, "Pinned talk");
        assert_eq!(restored[0].model_id.as_deref(), Some("pinned-model"));
        assert_eq!(restored[0].created_at, 100_000);
        assert_eq!(restored[0].updated_at, 200_000);
        assert_eq!(
            count.events_dropped, 1,
            "the pinned event carries no message id, so no client can decode it"
        );
        assert!(target.events(&restored[0].id).expect("events").is_empty());

        let projects = target.projects().expect("projects");
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "Pinned project");

        let servers = target.servers().expect("servers");
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].base_url, "https://chat.local:1234");
        assert!(
            !servers[0].has_api_key,
            "a key never travels in an archive, so the imported row asks for it again"
        );
    }

    #[test]
    fn the_pinned_archive_is_the_current_envelope_and_encoding() {
        let opened =
            crate::seal::open(PINNED_ARCHIVE, PINNED_PASSPHRASE).expect("the pinned archive opens");
        let read = decode_archive(String::from_utf8_lossy(&opened).to_string());
        assert!(
            read.problem.is_none(),
            "the shipped encoding must still decode: {:?}",
            read.problem
        );
        let archive = read.archive.expect("an archive");
        assert_eq!(archive.version, ARCHIVE_VERSION);

        let mut source = store();
        source
            .upsert_project(&Project {
                id: "p1".to_string(),
                name: "Pinned project".to_string(),
                system_prompt: String::new(),
                created_at: 0,
                workspace: None,
            })
            .expect("project");
        source
            .create_conversation_with_events(
                &Conversation {
                    id: "c1".to_string(),
                    title: "Pinned talk".to_string(),
                    created_at: 100_000,
                    updated_at: 200_000,
                    pinned: false,
                    server_id: None,
                    model_id: Some("pinned-model".to_string()),
                    system_prompt: None,
                    reasoning_effort: None,
                    preset_connector_ids: Vec::new(),
                },
                &[(
                    "message_start".to_string(),
                    r#"{"type":"message_start"}"#.to_string(),
                    150_000,
                )],
            )
            .expect("conversation");
        source
            .upsert_server(&server("s1", "https://chat.local:1234"))
            .expect("server");
        let today = encode_archive(archive_of(&source, archive.written_at_ms).expect("built"));
        assert_eq!(
            today.as_bytes(),
            opened.as_slice(),
            "the current encoder must reproduce the pinned plaintext byte for byte, or the format \
             moved and an older archive would stop importing"
        );
    }

    #[test]
    fn an_imported_server_asks_for_its_key_again() {
        let source = store();
        source
            .upsert_server(&server("s1", "https://chat.local:1234"))
            .expect("stored");

        let archive = archive_of(&source, 0).expect("built");
        assert!(
            archive.servers[0].needs_key,
            "the archive records that one was held"
        );

        let sealed = export(&source, "correct horse", 0).expect("seals");
        let mut target = store();
        import(&mut target, &sealed, "correct horse", &ids()).expect("opens");
        let restored = target.servers().expect("list");
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].base_url, "https://chat.local:1234");
        assert!(
            !restored[0].has_api_key,
            "a row claiming a key this device does not hold sends every turn out without one"
        );
    }

    #[test]
    fn importing_the_same_archive_twice_makes_two_copies() {
        let mut source = store();
        source
            .create_conversation_with_events(&conversation("c1", "A talk"), &[])
            .expect("written");
        let sealed = export(&source, "correct horse", 0).expect("seals");

        let mut target = store();
        let mint = ids();
        import(&mut target, &sealed, "correct horse", &mint).expect("first");
        import(&mut target, &sealed, "correct horse", &mint).expect("second");
        assert_eq!(target.conversations().expect("list").len(), 2);
    }

    #[test]
    fn a_wrong_passphrase_writes_nothing() {
        let mut source = store();
        source
            .create_conversation_with_events(&conversation("c1", "A talk"), &[])
            .expect("written");
        let sealed = export(&source, "correct horse", 0).expect("seals");

        let mut target = store();
        assert_eq!(
            import(&mut target, &sealed, "wrong horse", &ids()),
            Err(ArchiveFailure::Seal(SealFailure::WrongPassphraseOrDamaged))
        );
        assert!(target.conversations().expect("list").is_empty());
    }

    #[test]
    fn the_sentence_counts_what_landed_and_what_needs_a_key() {
        assert_eq!(
            import_sentence(&ImportCount {
                conversations: 1,
                projects: 1,
                servers: 1,
                keys_needed: 0,
                ..Default::default()
            }),
            "1 conversation, 1 project and 1 server were added."
        );
        assert_eq!(
            import_sentence(&ImportCount {
                conversations: 3,
                projects: 0,
                servers: 2,
                keys_needed: 0,
                ..Default::default()
            }),
            "3 conversations, 0 projects and 2 servers were added."
        );
    }

    #[test]
    fn only_the_servers_that_held_a_key_are_named() {
        let none = import_sentence(&ImportCount {
            conversations: 1,
            projects: 0,
            servers: 3,
            keys_needed: 0,
            ..Default::default()
        });
        assert!(
            !none.contains("API key"),
            "a roster that never held a key must not send somebody looking: {none}"
        );
        let one = import_sentence(&ImportCount {
            conversations: 1,
            projects: 0,
            servers: 3,
            keys_needed: 1,
            ..Default::default()
        });
        assert!(
            one.contains("1 of those servers needs its API key again"),
            "{one}"
        );
        let many = import_sentence(&ImportCount {
            conversations: 1,
            projects: 0,
            servers: 3,
            keys_needed: 2,
            ..Default::default()
        });
        assert!(
            many.contains("2 of those servers need their API key again"),
            "{many}"
        );
    }

    #[test]
    fn an_empty_archive_says_so() {
        assert_eq!(import_sentence(&ImportCount::default()), IMPORT_EMPTY);
    }

    #[test]
    fn a_refusal_partway_leaves_nothing_behind() {
        let mut source = store();
        for (id, title) in [("c1", "First"), ("c2", "Second")] {
            source
                .create_conversation_with_events(&conversation(id, title), &[])
                .expect("written");
        }
        source
            .upsert_server(&server("s1", "https://chat.local:1234"))
            .expect("stored");
        let sealed = export(&source, "correct horse", 0).expect("seals");

        let mut target = store();
        let fixed = |prefix: &str| format!("{prefix}-same");
        assert!(
            import(&mut target, &sealed, "correct horse", &fixed).is_err(),
            "a colliding id must refuse the import"
        );
        assert!(
            target.conversations().expect("list").is_empty(),
            "a partial restore is a different record"
        );
        assert!(
            target.servers().expect("list").is_empty(),
            "the server landed before the conversation refused, and must not survive it"
        );
    }

    #[test]
    fn the_stamped_name_is_the_shared_shape() {
        assert_eq!(
            stamped_name("20260822"),
            "whelk-record-20260822.whelkarchive"
        );
    }

    #[test]
    fn the_copy_matches_the_other_clients() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the crate sits inside the repository")
            .join("android/app/src/main/res/values/strings.xml");
        let text = std::fs::read_to_string(path).expect("Android's strings");
        let android = |name: &str| -> String {
            let open = format!("<string name=\"{name}\">");
            let start = text.find(&open).unwrap_or_else(|| panic!("no {name}")) + open.len();
            let end = start + text[start..].find("</string>").expect("closed");
            text[start..end].replace("\\'", "'")
        };

        for (ours, key) in [
            (SECTION, "archive_section"),
            (EXPORT, "archive_export"),
            (IMPORT, "archive_import"),
            (EXPORT_TITLE, "archive_export_title"),
            (EXPORT_WARNING, "archive_export_warning"),
            (IMPORT_TITLE, "archive_import_title"),
            (IMPORT_MESSAGE, "archive_import_message"),
            (PASSPHRASE, "archive_passphrase"),
            (PASSPHRASE_AGAIN, "archive_passphrase_again"),
            (PASSPHRASE_REQUIRED, "archive_passphrase_required"),
            (PASSPHRASE_MISMATCH, "archive_passphrase_mismatch"),
            (EXPORT_DONE, "archive_export_done"),
            (EXPORT_LOST, "archive_export_lost"),
            (UNREADABLE, "archive_import_unreadable"),
            (IMPORT_FAILED, "archive_import_failed"),
            (IMPORT_EMPTY, "archive_import_empty"),
        ] {
            assert_eq!(ours, android(key), "{key}");
        }

        assert_eq!(
            FOOTER,
            android("archive_footer").replace("keystore", "keyring"),
            "the footer differs only in the store's name"
        );

        assert_eq!(
            SealFailure::NotAnArchive.to_string(),
            android("archive_import_not_an_archive")
        );
        assert_eq!(
            SealFailure::WrongPassphraseOrDamaged.to_string(),
            android("archive_import_wrong_passphrase")
        );
        assert_eq!(
            ArchiveFailure::Format(ArchiveProblem::UnsupportedVersion { version: 9 }).to_string(),
            android("archive_import_newer_build")
        );
        assert_eq!(
            ArchiveFailure::Record(String::new()).to_string(),
            android("archive_export_failed")
        );
    }

    const PINNED_PASSPHRASE: &str = "correct horse battery staple";
    const PINNED_ARCHIVE: &[u8] = include_bytes!("../tests/fixtures/pinned-record.whelkarchive");
}
