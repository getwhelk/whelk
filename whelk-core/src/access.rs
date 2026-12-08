use crate::event::{ContextSnapshot, Role, SessionEvent};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

pub const OPEN: &str = "open";
pub const WORKSPACE: &str = "workspace";

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Record)]
pub struct AccessLabel {
    pub label: String,
    pub rank: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DerivedOutput {
    pub text: String,
    pub access: Option<AccessLabel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RedactionReason {
    Unrecorded,
    NotCleared,
}

impl RedactionReason {
    pub fn wire(self) -> &'static str {
        match self {
            RedactionReason::Unrecorded => "unrecorded",
            RedactionReason::NotCleared => "not_cleared",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum AccessView {
    Shown {
        text: String,
    },
    Redacted {
        reason: RedactionReason,
        label: Option<String>,
    },
}

pub fn lenient<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<AccessLabel>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value
        .and_then(|value| serde_json::from_value::<AccessLabel>(value).ok())
        .filter(|label| !label.label.is_empty()))
}

#[uniffi::export]
pub fn access_view(output: DerivedOutput, viewer: Vec<String>) -> AccessView {
    match output.access.filter(|access| !access.label.is_empty()) {
        None => AccessView::Redacted {
            reason: RedactionReason::Unrecorded,
            label: None,
        },
        Some(access) if viewer.contains(&access.label) => AccessView::Shown { text: output.text },
        Some(access) => AccessView::Redacted {
            reason: RedactionReason::NotCleared,
            label: Some(access.label),
        },
    }
}

#[uniffi::export]
pub fn access_highest(labels: Vec<AccessLabel>) -> Option<AccessLabel> {
    labels
        .into_iter()
        .max_by(|a, b| (a.rank, &a.label).cmp(&(b.rank, &b.label)))
}

pub fn access_of(event: &SessionEvent) -> Option<&AccessLabel> {
    match event {
        SessionEvent::MessageStart(start) => start.access.as_ref(),
        SessionEvent::ToolCallStart(start) => start.access.as_ref(),
        SessionEvent::ContextSnapshot(snapshot) => snapshot.access.as_ref(),
        _ => None,
    }
}

pub fn access_high_water<'a>(
    events: impl IntoIterator<Item = &'a SessionEvent>,
) -> Option<AccessLabel> {
    access_highest(events.into_iter().filter_map(access_of).cloned().collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPolicy {
    labels: Vec<String>,
    sources: BTreeMap<String, String>,
    seats: BTreeMap<String, String>,
}

impl Default for AccessPolicy {
    fn default() -> Self {
        AccessPolicy {
            labels: vec![OPEN.to_string()],
            sources: BTreeMap::new(),
            seats: BTreeMap::new(),
        }
    }
}

impl AccessPolicy {
    pub fn parse(
        labels: Option<&str>,
        sources: Option<&str>,
        seats: Option<&str>,
    ) -> (AccessPolicy, Vec<String>) {
        let mut warnings = Vec::new();
        let mut declared: Vec<String> = Vec::new();
        for name in labels.unwrap_or_default().split(',').map(str::trim) {
            if name.is_empty() {
                continue;
            }
            if declared.iter().any(|it| it == name) {
                warnings.push(format!(
                    "WHELK_SERVER_ACCESS_LABELS names \"{name}\" twice. The first place is its rank. Remove the second."
                ));
                continue;
            }
            declared.push(name.to_string());
        }
        if declared.is_empty() {
            declared.push(OPEN.to_string());
        }
        let sources = pairs(
            "WHELK_SERVER_ACCESS_SOURCES",
            sources,
            &declared,
            &mut warnings,
        );
        let seats = pairs("WHELK_SERVER_ACCESS_SEATS", seats, &declared, &mut warnings);
        (
            AccessPolicy {
                labels: declared,
                sources,
                seats,
            },
            warnings,
        )
    }

    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    fn at(&self, rank: usize) -> AccessLabel {
        AccessLabel {
            label: self.labels[rank].clone(),
            rank: rank as u32,
        }
    }

    fn named(&self, name: &str) -> Option<AccessLabel> {
        self.labels
            .iter()
            .position(|it| it == name)
            .map(|rank| self.at(rank))
    }

    pub fn floor(&self) -> AccessLabel {
        self.at(0)
    }

    pub fn top(&self) -> AccessLabel {
        self.at(self.labels.len() - 1)
    }

    pub fn source_label(&self, source: &str) -> AccessLabel {
        self.sources
            .get(source)
            .and_then(|name| self.named(name))
            .unwrap_or_else(|| self.top())
    }

    pub fn seat_access(&self, sub: &str) -> Vec<String> {
        let clearance = self
            .seats
            .get(sub)
            .and_then(|name| self.named(name))
            .unwrap_or_else(|| self.floor());
        self.labels[..=clearance.rank as usize].to_vec()
    }

    pub fn operator_access(&self) -> Vec<String> {
        self.labels.clone()
    }

    pub fn access_for(&self, sub: Option<&str>) -> Vec<String> {
        sub.map_or_else(|| self.operator_access(), |sub| self.seat_access(sub))
    }

    pub fn clearance(&self, sub: Option<&str>) -> AccessLabel {
        self.at(self.access_for(sub).len() - 1)
    }

    pub fn label(&self, name: &str) -> Option<AccessLabel> {
        self.named(name)
    }
}

fn pairs(
    setting: &str,
    value: Option<&str>,
    declared: &[String],
    warnings: &mut Vec<String>,
) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for entry in value.unwrap_or_default().split(',').map(str::trim) {
        if entry.is_empty() {
            continue;
        }
        let Some((key, label)) = entry
            .rsplit_once(':')
            .map(|(key, label)| (key.trim(), label.trim()))
            .filter(|(key, label)| !key.is_empty() && !label.is_empty())
        else {
            warnings.push(format!(
                "{setting} entry \"{entry}\" is not name:label, so it is ignored and the strictest default applies. Write it as name:label."
            ));
            continue;
        };
        if !declared.iter().any(|it| it == label) {
            warnings.push(format!(
                "{setting} gives \"{key}\" the label \"{label}\", which WHELK_SERVER_ACCESS_LABELS does not declare, so the strictest default applies. Declare the label or correct the name."
            ));
            continue;
        }
        if map.insert(key.to_string(), label.to_string()).is_some() {
            warnings.push(format!(
                "{setting} names \"{key}\" twice. The last entry is used. Remove the other."
            ));
        }
    }
    map
}

#[derive(Debug, Clone, Default)]
pub struct AccessTracker {
    policy: std::sync::Arc<AccessPolicy>,
    mark: Option<AccessLabel>,
    bound: BTreeMap<String, AccessLabel>,
}

impl AccessTracker {
    pub fn new(policy: std::sync::Arc<AccessPolicy>) -> Self {
        AccessTracker {
            policy,
            mark: None,
            bound: BTreeMap::new(),
        }
    }

    pub fn bind_source(&mut self, source: &str, label: AccessLabel) {
        self.bound.insert(source.to_string(), label);
    }

    pub fn resume<'a>(&mut self, log: impl IntoIterator<Item = &'a SessionEvent>) {
        self.mark = access_high_water(log);
    }

    pub fn mark(&self) -> AccessLabel {
        self.mark.clone().unwrap_or_else(|| self.policy.floor())
    }

    fn observe(&mut self, label: AccessLabel) -> AccessLabel {
        let raised = access_highest(vec![self.mark(), label]).unwrap_or_else(|| self.policy.top());
        self.mark = Some(raised.clone());
        raised
    }

    pub fn stamp(&mut self, event: SessionEvent) -> SessionEvent {
        match event {
            SessionEvent::MessageStart(mut start) if start.role == Role::Assistant => {
                start.access = Some(self.mark());
                SessionEvent::MessageStart(start)
            }
            SessionEvent::ToolCallStart(mut start) => {
                let source = start
                    .source
                    .as_ref()
                    .map_or(WORKSPACE, |source| source.connector_id.as_str());
                let own = if start.name == crate::brain::REMEMBER {
                    self.policy.floor()
                } else {
                    self.bound
                        .get(source)
                        .cloned()
                        .unwrap_or_else(|| self.policy.source_label(source))
                };
                start.access = Some(self.observe(own));
                SessionEvent::ToolCallStart(start)
            }
            SessionEvent::ContextSnapshot(snapshot) => {
                SessionEvent::ContextSnapshot(self.stamp_snapshot(snapshot))
            }
            other => other,
        }
    }

    pub fn stamp_snapshot(&mut self, mut snapshot: ContextSnapshot) -> ContextSnapshot {
        let own = self.policy.source_label(WORKSPACE);
        self.observe(own.clone());
        snapshot.access = Some(own);
        snapshot
    }
}
