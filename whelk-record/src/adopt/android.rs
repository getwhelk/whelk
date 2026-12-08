use super::Plan;
use crate::store::{AdoptionRefusal, Origin, StoreError, DATABASE_VERSION};

const LAST_ANDROID_VERSION: i64 = 14;

const DAEMON_SESSIONS: &str = "UPDATE conversation
    SET agentSessionId = NULL, agentHarness = NULL,
        agentHost = NULL, agentWorkspace = NULL
    WHERE agentHarness = 'whelk_daemon' AND agentSessionId IS NOT NULL";

const HARNESS_SPELLINGS: [&str; 4] = [
    "UPDATE conversation SET agentHarness = 'whelk_daemon' WHERE agentHarness = 'Whelk daemon'",
    "UPDATE conversation SET agentHarness = 'opencode' WHERE agentHarness = 'OpenCode'",
    "UPDATE conversation
    SET agentSessionId = NULL, agentHarness = NULL,
        agentHost = NULL, agentWorkspace = NULL,
        agentCursor = NULL
    WHERE agentHarness = 'whelk_daemon' AND agentSessionId IS NOT NULL",
    "UPDATE conversation
    SET agentSessionId = NULL, agentHarness = NULL,
        agentHost = NULL, agentWorkspace = NULL,
        agentCursor = NULL
    WHERE agentHarness = 'opencode'
      AND agentSessionId IS NOT NULL
      AND agentCursor IS NULL",
];

pub(super) fn plan(version: i64) -> Result<Plan, StoreError> {
    if version > LAST_ANDROID_VERSION {
        return Err(StoreError::NewerThanThisBuild {
            record: version,
            build: DATABASE_VERSION,
        });
    }
    if version < 1 {
        return Err(StoreError::AdoptionRefused(AdoptionRefusal::SchemaMismatch));
    }
    let mut fixes = Vec::new();
    if version < 3 {
        fixes.push(DAEMON_SESSIONS);
    }
    if version < 4 {
        fixes.extend(HARNESS_SPELLINGS);
    }
    Ok(Plan {
        origin: Origin::Android,
        fixes,
    })
}
