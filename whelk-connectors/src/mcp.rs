use std::sync::atomic::{AtomicBool, Ordering};

use rmcp::model::{CallToolRequestParams, CallToolResult, ContentBlock};
use rmcp::service::{RunningService, ServiceError};
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt};
use tokio::process::Command;
use tokio::runtime::Handle;

use whelk_sandbox::{Allowlist, CommandSpec};

/// The sandbox's egress answer, re-exported so a caller that spawns through
/// `sandboxed` can name it without depending on the sandbox crate itself.
pub use whelk_sandbox::Egress;

use crate::{Connector, ConnectorError, ConnectorTool};

pub enum FreeReads {
    Hinted,
    Named(std::collections::HashSet<String>),
}

impl FreeReads {
    fn covers(&self, tool: &rmcp::model::Tool) -> bool {
        match self {
            FreeReads::Hinted => tool
                .annotations
                .as_ref()
                .and_then(|annotations| annotations.read_only_hint)
                .unwrap_or(false),
            FreeReads::Named(names) => names.contains(tool.name.as_ref()),
        }
    }
}

pub struct McpConnector {
    id: String,
    badged: bool,
    tools: Vec<ConnectorTool>,
    service: RunningService<RoleClient, ()>,
    handle: Handle,
    dead: AtomicBool,
}

impl McpConnector {
    pub async fn connect(
        id: impl Into<String>,
        badged: bool,
        command: Command,
    ) -> Result<Self, ConnectorError> {
        Self::connect_with(id, badged, command, &FreeReads::Hinted).await
    }

    pub async fn connect_with(
        id: impl Into<String>,
        badged: bool,
        command: Command,
        free: &FreeReads,
    ) -> Result<Self, ConnectorError> {
        let transport = TokioChildProcess::new(command)
            .map_err(|e| ConnectorError::Failed(format!("couldn't start the MCP server: {e}")))?;
        let service = ()
            .serve(transport)
            .await
            .map_err(|e| ConnectorError::Failed(format!("MCP handshake failed: {e}")))?;
        let advertised = service
            .list_all_tools()
            .await
            .map_err(|e| ConnectorError::Failed(format!("MCP tools/list failed: {e}")))?;
        let tools = advertised
            .into_iter()
            .map(|tool| tool_from_mcp(tool, free))
            .collect();
        Ok(McpConnector {
            id: id.into(),
            badged,
            tools,
            service,
            handle: Handle::current(),
            dead: AtomicBool::new(false),
        })
    }

    pub fn opened_egress() -> Vec<String> {
        std::env::var("WHELK_MCP_STDIO_NETWORK")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_string)
            .collect()
    }

    pub fn egress_for(id: &str) -> Egress {
        if Self::opened_egress().iter().any(|opened| opened == id) {
            Egress::Allowed
        } else {
            Egress::Denied
        }
    }

    pub fn sandboxed(
        program: &str,
        args: &[String],
        workspace: &std::path::Path,
        egress: Egress,
        env: Vec<(String, String)>,
    ) -> Result<Command, ConnectorError> {
        let resolved = whelk_sandbox::which_on_env_path(program).ok_or_else(|| {
            ConnectorError::Failed(format!(
                "`{program}` was not found on this hub's PATH, so it cannot be \
                 started. A brought MCP server runs inside the sandbox, and the \
                 sandbox execs only what is allowlisted: the program you named, \
                 resolved where you installed it, plus the usual interpreters."
            ))
        })?;
        let spec = CommandSpec::new(&resolved, workspace)
            .args(args.to_vec())
            .allowlist(Allowlist::brought_program(&resolved))
            .egress(egress)
            .env(env);
        let confined = whelk_sandbox::default_sandbox()
            .command(&spec)
            .map_err(|why| {
                ConnectorError::Failed(format!(
                    "`{program}` could not be sandboxed, so it was not started: {why}"
                ))
            })?;
        Ok(Command::from(confined))
    }

    pub fn browser_driver(
        program: &str,
        args: &[String],
        workspace: &std::path::Path,
        env: Vec<(String, String)>,
    ) -> Result<Command, ConnectorError> {
        let resolved = whelk_sandbox::which_on_env_path(program).ok_or_else(|| {
            ConnectorError::Failed(format!(
                "`{program}` was not found on this server, so the browser connector \
                 cannot start. Install it, or put it on the server's PATH, then enable \
                 the connector again."
            ))
        })?;
        let mut command = Command::new(resolved);
        command
            .args(args)
            .current_dir(workspace)
            .env_clear()
            .envs(env);
        Ok(command)
    }

    pub fn configured_stdio() -> Vec<(String, String, Vec<String>)> {
        std::env::var("WHELK_MCP_STDIO_SERVERS")
            .unwrap_or_default()
            .split(',')
            .filter_map(|entry| {
                let (id, command) = entry.trim().split_once('=')?;
                let id = id.trim();
                let mut words = command.split_whitespace();
                let program = words.next()?;
                (!id.is_empty()).then(|| {
                    (
                        id.to_string(),
                        program.to_string(),
                        words.map(str::to_string).collect(),
                    )
                })
            })
            .collect()
    }

    pub(crate) async fn over(
        id: impl Into<String>,
        badged: bool,
        service: RunningService<RoleClient, ()>,
    ) -> Result<Self, ConnectorError> {
        let advertised = service
            .list_all_tools()
            .await
            .map_err(|e| ConnectorError::Failed(format!("MCP tools/list failed: {e}")))?;
        Ok(McpConnector {
            id: id.into(),
            badged,
            tools: advertised
                .into_iter()
                .map(|tool| tool_from_mcp(tool, &FreeReads::Hinted))
                .collect(),
            service,
            handle: Handle::current(),
            dead: AtomicBool::new(false),
        })
    }
}

impl Connector for McpConnector {
    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::NoHost
    }

    fn id(&self) -> &str {
        &self.id
    }

    fn badged(&self) -> bool {
        self.badged
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        self.tools.clone()
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        let mut params = CallToolRequestParams::new(tool.to_string());
        params.arguments = match args {
            serde_json::Value::Object(map) => Some(map.clone()),
            serde_json::Value::Null => None,
            _ => {
                return Err(ConnectorError::Failed(
                    "tool arguments must be a JSON object".to_string(),
                ))
            }
        };
        let result: CallToolResult = match self.handle.block_on(self.service.call_tool(params)) {
            Ok(result) => result,
            Err(e) => {
                if is_transport_failure(&e) {
                    self.dead.store(true, Ordering::Relaxed);
                    return Err(ConnectorError::Failed(format!(
                        "the {} server stopped responding and has been disconnected. Enable it again to restart it. ({e})",
                        self.id
                    )));
                }
                return Err(ConnectorError::Failed(format!(
                    "MCP tools/call failed: {e}"
                )));
            }
        };
        let text = render_content(&result.content);
        if result.is_error.unwrap_or(false) {
            return Err(ConnectorError::Failed(text));
        }
        Ok(text)
    }

    fn healthy(&self) -> bool {
        !self.dead.load(Ordering::Relaxed)
    }
}

fn is_transport_failure(error: &ServiceError) -> bool {
    matches!(
        error,
        ServiceError::TransportClosed
            | ServiceError::TransportSend(_)
            | ServiceError::Cancelled { .. }
    )
}

fn tool_from_mcp(tool: rmcp::model::Tool, free: &FreeReads) -> ConnectorTool {
    let armed = !free.covers(&tool);
    ConnectorTool {
        name: tool.name.to_string(),
        description: tool.description.map(|d| d.to_string()).unwrap_or_default(),
        parameters_schema: serde_json::Value::Object((*tool.input_schema).clone()),
        requires_permission: armed,
        reaches_third_party: armed,
        cost_micros: None,
    }
}

fn render_content(content: &[ContentBlock]) -> String {
    content
        .iter()
        .filter_map(|block| block.as_text().map(|t| t.text.as_str()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, read_only: Option<bool>) -> rmcp::model::Tool {
        let mut tool = rmcp::model::Tool::new(
            name.to_string(),
            "a tool",
            std::sync::Arc::new(serde_json::Map::new()),
        );
        tool.annotations = read_only.map(|hint| {
            let mut annotations = rmcp::model::ToolAnnotations::default();
            annotations.read_only_hint = Some(hint);
            annotations
        });
        tool
    }

    fn armed(tool: rmcp::model::Tool, free: &FreeReads) -> (bool, bool) {
        let converted = tool_from_mcp(tool, free);
        (converted.requires_permission, converted.reaches_third_party)
    }

    #[test]
    fn a_named_tool_is_free_and_every_other_tool_stays_armed() {
        let free = FreeReads::Named(
            ["take_snapshot", "take_screenshot"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        );
        assert_eq!(armed(tool("take_snapshot", None), &free), (false, false));
        assert_eq!(armed(tool("take_screenshot", None), &free), (false, false));
        assert_eq!(
            armed(tool("evaluate_script", None), &free),
            (true, true),
            "an action tool not in the free set is armed"
        );
        assert_eq!(
            armed(tool("navigate_page", Some(true)), &free),
            (true, true),
            "a named set ignores the server's own hint"
        );
    }

    #[test]
    fn a_tool_the_server_marks_read_only_is_a_free_read() {
        let free = FreeReads::Hinted;
        assert_eq!(armed(tool("task_read", Some(true)), &free), (false, false));
        assert_eq!(armed(tool("task_update", Some(false)), &free), (true, true));
        assert_eq!(
            armed(tool("task_claim", None), &free),
            (true, true),
            "a tool with no hint stays armed"
        );
    }

    #[test]
    fn render_joins_text_blocks_with_newlines() {
        let content = vec![
            ContentBlock::text("line one"),
            ContentBlock::text("line two"),
        ];
        assert_eq!(render_content(&content), "line one\nline two");
    }

    #[test]
    fn render_of_no_content_is_empty() {
        assert_eq!(render_content(&[]), "");
    }

    #[test]
    fn a_server_side_error_leaves_the_connector_alive() {
        let error = ServiceError::McpError(rmcp::model::ErrorData::invalid_params("nope", None));
        assert!(!is_transport_failure(&error));
    }

    #[test]
    fn losing_the_server_retires_the_connector() {
        assert!(is_transport_failure(&ServiceError::TransportClosed));
        assert!(is_transport_failure(&ServiceError::Cancelled {
            reason: Some("task torn down".into())
        }));
    }

    #[test]
    fn one_unexpected_response_does_not_retire_the_connector() {
        assert!(!is_transport_failure(&ServiceError::UnexpectedResponse));
    }

    #[test]
    fn an_mcp_error_is_matched_by_variant_not_by_fallthrough() {
        assert!(!is_transport_failure(&ServiceError::McpError(
            rmcp::model::ErrorData::internal_error("server said no", None)
        )));
    }

    #[test]
    fn a_timeout_does_not_retire_the_connector() {
        assert!(!is_transport_failure(&ServiceError::Timeout {
            timeout: std::time::Duration::from_secs(30)
        }));
    }

    #[test]
    fn configured_stdio_reads_commands_and_skips_what_it_cannot() {
        unsafe { std::env::remove_var("WHELK_MCP_STDIO_SERVERS") };
        assert!(McpConnector::configured_stdio().is_empty());

        unsafe {
            std::env::set_var(
                "WHELK_MCP_STDIO_SERVERS",
                " notes=npx -y @acme/notes-mcp , plain=/usr/local/bin/thing ",
            );
        }
        assert_eq!(
            McpConnector::configured_stdio(),
            vec![
                (
                    "notes".to_string(),
                    "npx".to_string(),
                    vec!["-y".to_string(), "@acme/notes-mcp".to_string()]
                ),
                (
                    "plain".to_string(),
                    "/usr/local/bin/thing".to_string(),
                    vec![]
                ),
            ]
        );

        unsafe {
            std::env::set_var(
                "WHELK_MCP_STDIO_SERVERS",
                " good=thing --flag , nocommand= , =nameless , noequals ",
            );
        }
        assert_eq!(
            McpConnector::configured_stdio(),
            vec![(
                "good".to_string(),
                "thing".to_string(),
                vec!["--flag".to_string()]
            )]
        );
        unsafe { std::env::remove_var("WHELK_MCP_STDIO_SERVERS") };
    }

    #[test]
    fn egress_is_denied_unless_the_operator_named_the_server() {
        unsafe { std::env::remove_var("WHELK_MCP_STDIO_NETWORK") };
        assert_eq!(McpConnector::egress_for("notes"), Egress::Denied);

        unsafe { std::env::set_var("WHELK_MCP_STDIO_NETWORK", " notes , weather ") };
        assert_eq!(McpConnector::egress_for("notes"), Egress::Allowed);
        assert_eq!(McpConnector::egress_for("weather"), Egress::Allowed);
        assert_eq!(McpConnector::egress_for("plain"), Egress::Denied);

        unsafe { std::env::set_var("WHELK_MCP_STDIO_NETWORK", " , , ") };
        assert!(McpConnector::opened_egress().is_empty());
        assert_eq!(McpConnector::egress_for(""), Egress::Denied);

        unsafe { std::env::remove_var("WHELK_MCP_STDIO_NETWORK") };
    }

    #[test]
    fn a_server_this_hub_cannot_find_is_refused_rather_than_run_loose() {
        let failure = McpConnector::sandboxed(
            "definitely-not-installed-anywhere",
            &[],
            std::path::Path::new("/tmp"),
            Egress::Denied,
            Vec::new(),
        )
        .unwrap_err();
        let ConnectorError::Failed(why) = failure else {
            panic!("expected a refusal");
        };
        assert!(why.contains("PATH"), "{why}");
        assert!(why.contains("sandbox"), "{why}");
    }

    #[test]
    fn a_program_the_operator_installed_off_the_sandbox_path_is_still_found() {
        let dir = std::env::temp_dir().join("whelk-brought-mcp-probe");
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("acme-mcp");
        std::fs::write(&program, "#!/bin/sh\nexit 0\n").unwrap();
        let kept = std::env::var("PATH").unwrap_or_default();
        unsafe { std::env::set_var("PATH", format!("{}:{kept}", dir.display())) };
        let resolved = whelk_sandbox::which_on_env_path("acme-mcp");
        unsafe { std::env::set_var("PATH", kept) };
        let _ = std::fs::remove_file(&program);
        assert_eq!(resolved.as_deref(), Some(program.as_path()));
        assert!(
            whelk_sandbox::which("acme-mcp").is_none(),
            "the sandbox's own four directories must not have found it"
        );
    }

    #[test]
    fn render_skips_non_text_blocks() {
        let content = vec![
            ContentBlock::text("before"),
            ContentBlock::image("ZGF0YQ==", "image/png"),
            ContentBlock::text("after"),
        ];
        assert_eq!(render_content(&content), "before\nafter");
    }
}
