use serde_json::{json, Value};

use crate::codec::{base64_decode, Alphabet};
use crate::openai_chat::{header, WireRequest};

pub const IMAGE_GENERATION_SECONDS: u32 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ImageWireDialect {
    OpenaiCompatible,
    Automatic1111,
}

#[uniffi::export]
pub fn image_dialect_wire(dialect: ImageWireDialect) -> String {
    match dialect {
        ImageWireDialect::OpenaiCompatible => "openai_compatible",
        ImageWireDialect::Automatic1111 => "automatic1111",
    }
    .to_string()
}

#[uniffi::export]
pub fn image_dialect_from_wire(wire: Option<String>) -> ImageWireDialect {
    match wire.as_deref() {
        Some("automatic1111") => ImageWireDialect::Automatic1111,
        _ => ImageWireDialect::OpenaiCompatible,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImageAsk {
    pub prompt: String,
    pub model: Option<String>,
    pub width: u32,
    pub height: u32,
}

#[uniffi::export]
pub fn image_request(
    base_url: String,
    dialect: ImageWireDialect,
    api_key: Option<String>,
    ask: ImageAsk,
) -> WireRequest {
    let (path, body) = match dialect {
        ImageWireDialect::OpenaiCompatible => {
            let mut body = json!({
                "prompt": ask.prompt,
                "n": 1,
                "size": format!("{}x{}", ask.width, ask.height),
                "response_format": "b64_json",
            });
            if let Some(model) = ask.model {
                body["model"] = model.into();
            }
            ("v1/images/generations", body)
        }
        ImageWireDialect::Automatic1111 => (
            "sdapi/v1/txt2img",
            json!({
                "prompt": ask.prompt,
                "width": ask.width,
                "height": ask.height,
                "batch_size": 1,
            }),
        ),
    };
    let mut headers = vec![header("Content-Type", "application/json")];
    if let Some(key) = api_key.filter(|it| !it.is_empty()) {
        headers.push(header("Authorization", &format!("Bearer {key}")));
    }
    WireRequest {
        url: format!("{}/{path}", base_url.trim_end_matches('/')),
        method: "POST".into(),
        headers,
        body: Some(body.to_string()),
    }
}

#[uniffi::export]
pub fn image_decode(dialect: ImageWireDialect, body: String) -> Option<Vec<u8>> {
    let value: Value = serde_json::from_str(&body).ok()?;
    let encoded = match dialect {
        ImageWireDialect::OpenaiCompatible => {
            value.get("data")?.get(0)?.get("b64_json")?.as_str()?
        }
        ImageWireDialect::Automatic1111 => value.get("images")?.get(0)?.as_str()?,
    };
    let payload = match (encoded.starts_with("data:"), encoded.find(',')) {
        (true, Some(comma)) => &encoded[comma + 1..],
        _ => encoded,
    };
    base64_decode(payload, Alphabet::Standard).filter(|it| !it.is_empty())
}

#[uniffi::export]
pub fn image_mime_type(bytes: Vec<u8>) -> String {
    let starts = |prefix: &[u8]| bytes.starts_with(prefix);
    if starts(&[0x89, 0x50, 0x4E, 0x47]) {
        "image/png"
    } else if starts(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if starts(&[0x47, 0x49, 0x46]) {
        "image/gif"
    } else if bytes.len() > 12 && starts(&[0x52, 0x49, 0x46, 0x46]) && bytes[8..12] == *b"WEBP" {
        "image/webp"
    } else {
        "image/png"
    }
    .to_string()
}

#[uniffi::export]
pub fn image_generation_seconds() -> u32 {
    IMAGE_GENERATION_SECONDS
}
