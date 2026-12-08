use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Usage {
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub cache_read_input_tokens: Option<i64>,
    pub cache_creation_input_tokens: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MessageStartBody {
    pub message: StartMessage,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StartMessage {
    pub id: Option<String>,
    pub model: Option<String>,
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ContentBlockStart {
    pub index: i64,
    pub content_block: Block,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Block {
    #[serde(rename = "type")]
    pub type_: String,
    pub id: Option<String>,
    pub name: Option<String>,
    pub data: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ContentBlockDelta {
    pub index: i64,
    pub delta: BlockDelta,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BlockDelta {
    #[serde(rename = "type")]
    pub type_: String,
    pub text: Option<String>,
    pub thinking: Option<String>,
    pub partial_json: Option<String>,
    pub signature: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ContentBlockStop {
    pub index: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MessageDeltaBody {
    pub delta: StopDelta,
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StopDelta {
    pub stop_reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ErrorEvent {
    pub error: ErrorBody,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ErrorBody {
    #[serde(rename = "type")]
    pub type_: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone)]
pub enum AnthropicEvent {
    MessageStart(MessageStartBody),
    ContentBlockStart(ContentBlockStart),
    ContentBlockDelta(ContentBlockDelta),
    ContentBlockStop,
    MessageDelta(MessageDeltaBody),
    MessageStop,
    Error(ErrorEvent),
    Ignored,
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(rename = "type")]
    type_: String,
}

pub fn decode(data: &str) -> Option<AnthropicEvent> {
    let envelope: Envelope = serde_json::from_str(data).ok()?;
    Some(match envelope.type_.as_str() {
        "message_start" => AnthropicEvent::MessageStart(serde_json::from_str(data).ok()?),
        "content_block_start" => {
            AnthropicEvent::ContentBlockStart(serde_json::from_str(data).ok()?)
        }
        "content_block_delta" => {
            AnthropicEvent::ContentBlockDelta(serde_json::from_str(data).ok()?)
        }
        "content_block_stop" => {
            serde_json::from_str::<ContentBlockStop>(data).ok()?;
            AnthropicEvent::ContentBlockStop
        }
        "message_delta" => AnthropicEvent::MessageDelta(serde_json::from_str(data).ok()?),
        "message_stop" => AnthropicEvent::MessageStop,
        "error" => AnthropicEvent::Error(serde_json::from_str(data).ok()?),
        _ => AnthropicEvent::Ignored,
    })
}
