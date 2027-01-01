#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum IngestKind {
    Image,
    Pdf,
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IngestRule {
    pub kind: IngestKind,
    pub mime_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PromptDocument {
    pub name: Option<String>,
    pub text: Option<String>,
}

pub const MAX_ATTACHMENT_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum IngestRefusal {
    TooLarge,
    Unsupported,
}

const TEXT_TYPES: [&str; 8] = [
    "application/json",
    "application/xml",
    "application/javascript",
    "application/x-yaml",
    "application/yaml",
    "application/toml",
    "application/x-sh",
    "application/sql",
];

fn text_shaped(mime: &str) -> bool {
    mime.starts_with("text/")
        || TEXT_TYPES.contains(&mime)
        || mime.ends_with("+json")
        || mime.ends_with("+xml")
}

#[uniffi::export]
pub fn attachment_limit_bytes() -> u64 {
    MAX_ATTACHMENT_BYTES
}

#[uniffi::export]
pub fn ingest_refusal(mime_type: Option<String>, bytes: Vec<u8>) -> Option<IngestRefusal> {
    if bytes.len() as u64 > MAX_ATTACHMENT_BYTES {
        return Some(IngestRefusal::TooLarge);
    }
    ingest_rule(mime_type, bytes)
        .is_none()
        .then_some(IngestRefusal::Unsupported)
}

#[uniffi::export]
pub fn ingest_rule(mime_type: Option<String>, bytes: Vec<u8>) -> Option<IngestRule> {
    if bytes.len() as u64 > MAX_ATTACHMENT_BYTES {
        return None;
    }
    let mime = mime_type.map(|it| {
        it.to_lowercase()
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_string()
    });
    let kind = match mime.as_deref() {
        Some(it) if it.starts_with("image/") => IngestKind::Image,
        Some("application/pdf") => IngestKind::Pdf,
        Some(it) if text_shaped(it) => IngestKind::Text,
        None if !bytes.is_empty() && std::str::from_utf8(&bytes).is_ok() => IngestKind::Text,
        _ => return None,
    };
    let fallback = match kind {
        IngestKind::Image => "image/jpeg",
        IngestKind::Pdf => "application/pdf",
        IngestKind::Text => "text/plain",
    };
    Some(IngestRule {
        kind,
        mime_type: mime.unwrap_or_else(|| fallback.to_string()),
    })
}

#[uniffi::export]
pub fn ingest_text(bytes: Vec<u8>) -> Option<String> {
    String::from_utf8(bytes)
        .ok()
        .filter(|it| !it.trim().is_empty())
}

#[uniffi::export]
pub fn prompt_with_documents(text: String, documents: Vec<PromptDocument>) -> String {
    if documents.is_empty() {
        return text;
    }
    let blocks: Vec<String> = documents
        .into_iter()
        .map(|document| {
            let name = document.name.unwrap_or_else(|| "attachment".into());
            match document.text {
                Some(body) => format!("Attached file \"{name}\":\n{body}"),
                None => format!("Attached file \"{name}\" (no extractable text)."),
            }
        })
        .collect();
    let documents = blocks.join("\n\n");
    if text.is_empty() {
        documents
    } else {
        format!("{text}\n\n{documents}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_over_the_limit_is_too_large() {
        let bytes = vec![b'a'; (MAX_ATTACHMENT_BYTES + 1) as usize];
        assert_eq!(
            ingest_refusal(Some("text/plain".into()), bytes.clone()),
            Some(IngestRefusal::TooLarge)
        );
        assert!(ingest_rule(Some("text/plain".into()), bytes).is_none());
    }

    #[test]
    fn a_file_of_a_kind_that_cannot_be_attached_is_unsupported() {
        assert_eq!(
            ingest_refusal(Some("video/mp4".into()), b"\x00\x00\x00\x18ftyp".to_vec()),
            Some(IngestRefusal::Unsupported)
        );
    }

    #[test]
    fn an_allowed_file_has_no_refusal() {
        assert_eq!(
            ingest_refusal(Some("text/plain".into()), b"hello".to_vec()),
            None
        );
        assert_eq!(
            ingest_refusal(Some("image/png".into()), vec![1, 2, 3]),
            None
        );
    }

    #[test]
    fn the_limit_is_the_same_number_for_each_client() {
        assert_eq!(attachment_limit_bytes(), MAX_ATTACHMENT_BYTES);
    }
}
