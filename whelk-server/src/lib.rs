pub mod acp;
pub mod admin;
pub mod agents;
pub mod anchors;
pub mod anthropic_ingress;
pub mod anthropic_native;
pub mod anti_stall;
pub mod approval;
pub mod away;
pub mod backup;
pub mod brain;
pub mod brief;
pub mod cards;
pub mod certified;
pub mod changes;
pub mod checkpoint;
pub mod children;
pub mod config;
pub mod connector_grants;
pub mod connector_setup;
pub mod connectors;
pub mod context;
pub mod council;
pub mod decision_audit;
pub mod digest;
pub mod documents;
pub mod egress_sidecar;
pub mod engine;
pub mod enterprise;
pub mod fleet;
pub mod gate;
pub mod gateway_pool;
pub mod gateway_work;
pub mod git_lfs;
pub mod git_mirror;
pub mod git_workspace;
pub mod habits;
pub mod held_turn;
pub mod hooks;
pub mod http;
pub mod inbox_log;
pub mod ingress;
pub mod licensing;
pub mod live_output;
pub mod lock;
pub mod log;
pub mod macos_runner;
pub mod mail_relay;
pub mod managed_policy;
pub mod mcp_gateway;
pub mod mention;
pub mod model;
pub mod model_host;
pub mod model_store;
pub mod model_timeouts;
pub mod named_mcp;
pub mod oauth;
pub mod overlay;
pub mod pair;
pub mod permission_scope;
pub mod playbook_run;
pub mod plugin_admin;
pub mod plugin_approvals;
pub mod plugin_catalog;
pub mod plugin_install;
pub mod plugin_manager;
pub mod plugin_secrets;
pub mod product_runs;
pub mod product_secrets;
pub mod products;
pub mod prompt;
pub mod proxy;
pub mod pull;
pub mod push;
pub mod push_relay;
pub mod reachability;
pub mod redact;
pub mod request_log;
pub mod reversibility;
pub mod route_table;
pub mod rules;
pub mod session;
pub mod session_limits;
pub mod session_log;
pub mod sessions_tool;
pub mod settings;
pub mod skills;
pub mod ssh_key;
pub mod stack;
pub mod standing_instructions;
pub mod sync_store;
pub mod tool_result;
pub mod tool_review;
pub mod tool_routes;
pub mod tool_scope_hint;
pub mod tool_search;
pub mod trace;
pub mod trace_judge;
pub mod update_check;
pub mod upstream;
pub mod vault;
pub mod vitals;
pub mod vm_sandbox;

use std::sync::Arc;
use std::time::Duration;

use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener;

use crate::http::{handle, AppState};

const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);

pub async fn serve(state: Arc<AppState>, listener: TcpListener) {
    loop {
        let (stream, _peer) = match listener.accept().await {
            Ok(pair) => pair,
            Err(err) => {
                crate::log_warn!("accept error: {err}, continuing");
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                continue;
            }
        };
        // The address this connection reached, which is what /admin's exposure
        // is about: a server bound to 0.0.0.0 was reached on one interface.
        let reached_on = stream.local_addr().ok();
        let io = TokioIo::new(stream);
        let state = state.clone();
        tokio::spawn(async move {
            let service = service_fn(move |mut req: hyper::Request<hyper::body::Incoming>| {
                if let Some(addr) = reached_on {
                    req.extensions_mut().insert(crate::http::ReachedOn(addr));
                }
                handle(state.clone(), req)
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_READ_TIMEOUT)
                .serve_connection(io, service)
                .await;
        });
    }
}
