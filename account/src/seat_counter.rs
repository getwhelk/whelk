use serde_json::{json, Value};

use crate::text::{js_string, or_value, truthy};

pub const CLAIM: &str = "claim";
pub const RELEASE: &str = "release";

#[allow(async_fn_in_trait)]
pub trait Storage {
    async fn get(&self, key: &str) -> Result<Option<Value>, String>;
    async fn put(&self, key: &str, value: Value) -> Result<(), String>;
    async fn delete(&self, key: &str) -> Result<(), String>;
}

pub fn parse(body: &[u8]) -> Result<Value, (u16, Value)> {
    serde_json::from_slice(body).map_err(|_| (400, json!({"error": "expected a JSON body"})))
}

pub async fn answer(storage: &impl Storage, body: &Value) -> Result<(u16, Value), String> {
    let op = body.get("op");
    let key = || js_string(Some(or_value(body.get("key")).unwrap_or(&json!(""))));
    match op.and_then(Value::as_str) {
        Some(CLAIM) => {
            let key = key();
            if key.is_empty() {
                return Ok((400, json!({"error": "key is required"})));
            }
            let slot = format!("claim:{key}");
            if truthy(storage.get(&slot).await?.as_ref()) {
                return Ok((200, json!({"claimed": false})));
            }
            storage.put(&slot, json!(1)).await?;
            Ok((200, json!({"claimed": true})))
        }
        Some(RELEASE) => {
            let key = key();
            if key.is_empty() {
                return Ok((400, json!({"error": "key is required"})));
            }
            storage.delete(&format!("claim:{key}")).await?;
            Ok((200, json!({"released": true})))
        }
        _ => Ok((
            400,
            json!({"error": format!("unknown op {}", js_string(op))}),
        )),
    }
}
