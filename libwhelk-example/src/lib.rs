//! A minimal Rust consumer of libwhelk.
//!
//! It links libwhelk as an ordinary cargo dependency: no C ABI, no FFI, and no
//! prebuilt shared library. It drives a remote coding run through the native
//! `whelk::server` API and reads the models the server serves. A product builds
//! its own software factory on Whelk the same way, by pinning this crate.

use whelk::server::{Model, RunResult, Server, ServerError};

/// The models the server serves, routes included.
pub fn discover_models(base_url: &str, token: Option<String>) -> Result<Vec<Model>, ServerError> {
    Server::new(base_url, token).models()
}

/// Start a remote coding run, wait for it to finish, and return the diff, the
/// stop reason and the metering. The server clones a repository, runs its agent
/// in a sandbox, and never pushes.
pub fn run_to_result(
    base_url: &str,
    token: Option<String>,
    config: &serde_json::Value,
) -> Result<RunResult, ServerError> {
    Server::new(base_url, token)
        .start_run(config)?
        .into_result()
}
