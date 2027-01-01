pub mod access;
pub mod address;
pub mod anthropic_chat;
pub mod anthropic_mapper;
pub mod anthropic_wire;
pub mod appearance;
pub mod approvals;
pub mod archive;
pub mod artifact;
pub mod board;
pub mod brain;
pub mod catalog;
pub mod change_set;
pub mod chat_mapper;
pub mod chat_resume;
pub mod client_failure;
pub mod codec;
pub mod composer;
pub mod composer_drop;
pub mod connector_egress;
pub mod connector_intent;
pub mod conversation_banner;
pub mod conversation_grouping;
pub mod conversation_title;
pub mod dataset;
pub mod diff;
pub mod diff_palette;
pub mod discovery;
pub mod doc_artifact;
pub mod document;
pub mod document_ingest;
pub mod engine_hints;
pub mod envelope;
pub mod event;
pub mod export;
pub mod exposure;
pub mod field_sync;
pub mod first_answer;
pub mod fork;
pub mod highlight;
pub mod hub_wire;
pub mod image_generation;
pub mod licensing;
pub mod link;
pub mod log_repair;
pub mod managed_policy;
pub mod mark;
pub mod markdown;
pub mod meeting;
pub mod mention;
pub mod merge;
pub mod metrics;
pub mod openai_chat;
pub mod openai_wire;
pub mod opencode;
pub mod outbox;
pub mod overlay;
pub mod pairing;
pub mod pi;
pub mod platform;
pub mod playbook;
pub mod plugin;
pub mod policy;
pub mod preset;
pub mod pricing;
pub mod projection;
pub mod provenance;
pub mod qr;
pub mod reasoning;
pub mod replay;
pub mod retry;
pub mod route_continuity;
pub mod routing;
pub mod seal;
pub mod search;
pub mod seat;
pub mod seat_invite;
pub mod seat_report;
pub mod secret_file;
pub mod server_kind;
pub mod server_log;
pub mod server_readiness;
pub mod server_wire;
pub mod session_archive;
pub mod session_mode;
pub mod session_panes;
pub mod session_tail;
pub mod setup_flow;
pub mod sha256;
pub mod signature;
pub mod spend;
pub mod sse;
pub mod stream_decoder;
pub mod sync;
pub mod sync_realtime;
pub mod sync_status;
pub mod system_prompt;
pub mod task_heuristic;
pub mod text_tool_calls;
pub mod tool_schema;
pub mod tool_summary;
pub mod transcript;
pub mod typed_path;
pub mod unit_system;
pub mod voice;
pub mod waiting;
pub mod watch_link;
pub mod work_turn;
pub mod workspace_path;

pub use anthropic_mapper::*;
pub use anthropic_wire::*;
pub use artifact::*;
pub use chat_mapper::*;
pub use event::*;
pub use fork::*;
pub use meeting::*;
pub use openai_wire::*;
pub use outbox::*;
pub use overlay::*;
pub use projection::*;
pub use retry::*;
pub use routing::*;
pub use session_tail::*;
pub use sse::*;
pub use stream_decoder::*;
pub use transcript::*;
pub use voice::*;
pub use waiting::*;

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

uniffi::setup_scaffolding!();

#[uniffi::export]
pub fn whelk_core_version() -> String {
    version().to_string()
}

#[cfg(debug_assertions)]
#[used]
#[no_mangle]
pub static WHELK_CORE_BUILD: [u8; 23] = *b"whelk-core build: debug";

#[cfg(not(debug_assertions))]
#[used]
#[no_mangle]
pub static WHELK_CORE_BUILD: [u8; 25] = *b"whelk-core build: release";
