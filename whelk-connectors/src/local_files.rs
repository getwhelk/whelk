use std::path::PathBuf;

use crate::{Connector, ConnectorError, ConnectorTool};

pub struct LocalFiles {
    root: PathBuf,
}

impl LocalFiles {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        LocalFiles { root: root.into() }
    }
}

impl Connector for LocalFiles {
    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::NoHost
    }

    fn id(&self) -> &str {
        "local_files"
    }

    fn badged(&self) -> bool {
        false
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        whelk_tools::read_tools()
            .iter()
            .map(|t| ConnectorTool {
                name: t.name().to_string(),
                description: t.description().to_string(),
                parameters_schema: t.parameters_schema(),
                requires_permission: t.requires_permission(),
                reaches_third_party: false,
                cost_micros: None,
            })
            .collect()
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        if !whelk_tools::read_tools().iter().any(|t| t.name() == tool) {
            return Err(ConnectorError::UnknownTool(format!("local_files.{tool}")));
        }
        whelk_tools::execute(tool, args, &self.root)
            .map_err(|e| ConnectorError::Failed(e.to_string()))
    }
}
