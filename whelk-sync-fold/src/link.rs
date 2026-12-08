use std::sync::Arc;
use std::time::{Duration, Instant};

use whelk_core::sync::{sync_link_new, SyncLink, SyncLinkError, SyncLinkRole};
use whelk_server_client::sync::{create_link, get_slot, put_slot};
use whelk_server_client::HubStreamEnd;

const POLL: Duration = Duration::from_millis(400);
const TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug)]
pub enum LinkError {
    Transport(HubStreamEnd),
    Crypto,
    OutOfOrder,
    TimedOut,
}

impl From<HubStreamEnd> for LinkError {
    fn from(end: HubStreamEnd) -> Self {
        LinkError::Transport(end)
    }
}

impl From<SyncLinkError> for LinkError {
    fn from(error: SyncLinkError) -> Self {
        match error {
            SyncLinkError::WrongRole | SyncLinkError::WrongStep => LinkError::OutOfOrder,
            SyncLinkError::BadKey | SyncLinkError::BadCommitment => LinkError::Crypto,
        }
    }
}

fn wait_for_slot(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    link: &str,
    slot: &str,
) -> Result<Vec<u8>, LinkError> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(data) = get_slot(base_url, token, member, link, slot)? {
            return Ok(data);
        }
        if Instant::now() >= deadline {
            return Err(LinkError::TimedOut);
        }
        std::thread::sleep(POLL);
    }
}

pub struct Holder {
    link: Arc<SyncLink>,
    id: String,
}

impl Holder {
    pub fn id(&self) -> &str {
        &self.id
    }
}

pub fn holder_offer(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
) -> Result<Holder, LinkError> {
    let link = sync_link_new(SyncLinkRole::Holder).ok_or(LinkError::Crypto)?;
    let id = create_link(base_url, token, member)?;
    Ok(Holder { link, id })
}

pub fn holder_code(
    holder: &Holder,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
) -> Result<String, LinkError> {
    let commitment = wait_for_slot(base_url, token, member, &holder.id, "commitment")?;
    let public = holder.link.public_key()?;
    put_slot(base_url, token, member, &holder.id, "holder", &public)?;
    let joiner_public = wait_for_slot(base_url, token, member, &holder.id, "joiner")?;
    Ok(holder.link.accept_joiner(joiner_public, commitment)?)
}

pub fn holder_deliver(
    holder: &Holder,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    sync_key: &[u8],
) -> Result<(), LinkError> {
    let wrapped = holder.link.wrap(sync_key.to_vec())?;
    put_slot(base_url, token, member, &holder.id, "wrapped", &wrapped)?;
    Ok(())
}

pub struct Joiner {
    link: Arc<SyncLink>,
    id: String,
}

pub fn joiner_begin(
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
    id: &str,
) -> Result<Joiner, LinkError> {
    let link = sync_link_new(SyncLinkRole::Joiner).ok_or(LinkError::Crypto)?;
    let commitment = link.commitment()?;
    put_slot(base_url, token, member, id, "commitment", &commitment)?;
    Ok(Joiner {
        link,
        id: id.to_string(),
    })
}

pub fn joiner_code(
    joiner: &Joiner,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
) -> Result<String, LinkError> {
    let holder_public = wait_for_slot(base_url, token, member, &joiner.id, "holder")?;
    let code = joiner.link.accept_holder(holder_public)?;
    let public = joiner.link.public_key()?;
    put_slot(base_url, token, member, &joiner.id, "joiner", &public)?;
    Ok(code)
}

pub fn joiner_receive(
    joiner: &Joiner,
    base_url: &str,
    token: Option<&str>,
    member: Option<&str>,
) -> Result<Vec<u8>, LinkError> {
    let wrapped = wait_for_slot(base_url, token, member, &joiner.id, "wrapped")?;
    Ok(joiner.link.unwrap(wrapped)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use whelk_server_client::fake::{Answer, FakeHub};

    const SLOTS: [&str; 4] = ["commitment", "holder", "joiner", "wrapped"];

    fn relay_hub() -> FakeHub {
        let links: Arc<Mutex<HashMap<String, [Option<String>; 4]>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let counter = Arc::new(Mutex::new(0u64));
        FakeHub::start(move |seen| {
            let route = seen.route().to_string();
            let parts: Vec<&str> = route.trim_matches('/').split('/').collect();
            let mut links = links.lock().unwrap();
            match (seen.method.as_str(), parts.as_slice()) {
                ("POST", ["sync", "links"]) => {
                    let mut c = counter.lock().unwrap();
                    let id = format!("L{c}");
                    *c += 1;
                    links.insert(id.clone(), Default::default());
                    Answer::Json(201, serde_json::json!({ "link": id }))
                }
                ("PUT", ["sync", "links", id, slot]) => {
                    let index = SLOTS.iter().position(|s| s == slot).unwrap();
                    let data = seen.json()["data"].as_str().unwrap().to_string();
                    match links.get_mut(*id) {
                        Some(slots) if slots[index].is_none() => {
                            slots[index] = Some(data);
                            Answer::Json(202, serde_json::json!({}))
                        }
                        Some(_) => Answer::Json(409, serde_json::json!({ "error": "written" })),
                        None => Answer::Json(404, serde_json::json!({ "error": "gone" })),
                    }
                }
                ("GET", ["sync", "links", id, slot]) => {
                    let index = SLOTS.iter().position(|s| s == slot).unwrap();
                    match links.get(*id) {
                        Some(slots) => {
                            Answer::Json(200, serde_json::json!({ "data": slots[index] }))
                        }
                        None => Answer::Json(404, serde_json::json!({ "error": "gone" })),
                    }
                }
                _ => Answer::Json(404, serde_json::json!({ "error": "no route" })),
            }
        })
    }

    #[test]
    fn two_devices_link_and_move_the_key_showing_one_code() {
        let hub = relay_hub();
        let base = hub.base_url().to_string();
        let sync_key = vec![9u8; 32];

        let holder = holder_offer(&base, Some("tok"), None).expect("offer");
        let id = holder.id().to_string();

        let joiner_base = base.clone();
        let joiner_thread = std::thread::spawn(move || {
            let joiner = joiner_begin(&joiner_base, Some("tok"), None, &id).expect("begin");
            let code = joiner_code(&joiner, &joiner_base, Some("tok"), None).expect("joiner code");
            (code, joiner)
        });

        let holder_code_value =
            holder_code(&holder, &base, Some("tok"), None).expect("holder code");
        let (joiner_code_value, joiner) = joiner_thread.join().expect("joiner");

        assert_eq!(
            holder_code_value, joiner_code_value,
            "both devices show one code"
        );
        assert_eq!(holder_code_value.len(), 6);

        holder_deliver(&holder, &base, Some("tok"), None, &sync_key).expect("deliver");
        let received = joiner_receive(&joiner, &base, Some("tok"), None).expect("receive");
        assert_eq!(received, sync_key, "the joiner recovers the exact sync key");
    }
}
