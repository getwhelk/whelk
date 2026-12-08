use crate::{get, probe_agent, HubStreamEnd};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Apns,
    UnifiedPush,
    Unknown,
}

impl DeviceKind {
    pub fn label(self) -> &'static str {
        match self {
            DeviceKind::Apns => "Apple device",
            DeviceKind::UnifiedPush => "Android or desktop device",
            DeviceKind::Unknown => "Device",
        }
    }

    fn from_wire(wire: &str) -> Self {
        match wire {
            "apns" => DeviceKind::Apns,
            "unified_push" => DeviceKind::UnifiedPush,
            _ => DeviceKind::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceSummary {
    pub kind: DeviceKind,
    pub bundle_id: String,
    pub registered_at: i64,
}

pub fn parse(body: &str) -> Option<Vec<DeviceSummary>> {
    Some(
        whelk_core::hub_wire::hub_devices(body.to_string())?
            .into_iter()
            .map(|device| DeviceSummary {
                kind: DeviceKind::from_wire(&device.kind),
                bundle_id: device.bundle_id,
                registered_at: device.registered_at,
            })
            .collect(),
    )
}

pub fn list(base_url: &str, token: Option<&str>) -> Result<Vec<DeviceSummary>, HubStreamEnd> {
    let body = get(&probe_agent(), base_url, token, "push/devices")?;
    parse(&body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_the_device_list_and_drops_the_token() {
        let body = r#"{"devices":[
            {"token":"abc123","kind":"apns","bundle_id":"app.whelk.Whelk","registered_at":1700000000},
            {"token":"https://ntfy.example/x","kind":"unified_push","bundle_id":"app.whelk","registered_at":1700000100}
        ]}"#;
        let devices = parse(body).expect("parses");
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].kind, DeviceKind::Apns);
        assert_eq!(devices[0].bundle_id, "app.whelk.Whelk");
        assert_eq!(devices[0].registered_at, 1_700_000_000);
        assert_eq!(devices[1].kind, DeviceKind::UnifiedPush);
    }

    #[test]
    fn an_empty_registry_is_an_empty_list() {
        assert_eq!(parse(r#"{"devices":[]}"#), Some(Vec::new()));
    }

    #[test]
    fn a_body_without_a_device_array_is_unreadable() {
        assert_eq!(parse("{}"), None);
    }
}
