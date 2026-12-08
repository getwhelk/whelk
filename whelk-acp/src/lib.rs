//! Not yet wired: no crate in this repository depends on `whelk_acp`, so
//! this API is checked by its own tests only until whelk-server links it (RD-865).
//! Do not grow it before then.
pub mod mapping;

pub use mapping::{map_permission, map_stop_reason, map_update, MappedEvent};
