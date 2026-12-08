#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentKind {
    Image,
    Pdf,
    Text,
}

impl DocumentKind {
    pub fn wire(self) -> &'static str {
        match self {
            DocumentKind::Image => "image",
            DocumentKind::Pdf => "pdf",
            DocumentKind::Text => "text",
        }
    }

    pub fn is_image_part(self) -> bool {
        self == DocumentKind::Image
    }
}

pub fn classify(mime_type: Option<&str>, bytes: &[u8]) -> Option<DocumentKind> {
    let mime = mime_type.map(|value| {
        value
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_lowercase()
    });
    match mime.as_deref() {
        Some(mime) if mime.starts_with("image/") => Some(DocumentKind::Image),
        Some("application/pdf") => Some(DocumentKind::Pdf),
        Some(mime) if is_text_shaped(mime) => Some(DocumentKind::Text),
        None if looks_like_text(bytes) => Some(DocumentKind::Text),
        _ => None,
    }
}

fn looks_like_text(bytes: &[u8]) -> bool {
    !bytes.is_empty() && !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok()
}

fn is_text_shaped(mime: &str) -> bool {
    mime.starts_with("text/")
        || matches!(
            mime,
            "application/json"
                | "application/xml"
                | "application/yaml"
                | "application/x-yaml"
                | "application/toml"
                | "application/javascript"
                | "application/x-sh"
                | "application/sql"
        )
        || mime.ends_with("+json")
        || mime.ends_with("+xml")
}

pub fn document_text(kind: DocumentKind, bytes: &[u8]) -> Option<String> {
    match kind {
        DocumentKind::Image | DocumentKind::Pdf => None,
        DocumentKind::Text => {
            let text = std::str::from_utf8(bytes).ok()?;
            (!text.trim().is_empty()).then(|| text.to_string())
        }
    }
}

pub struct AttachedDocument {
    pub kind: DocumentKind,
    pub filename: Option<String>,
    pub text: Option<String>,
}

pub fn prompt_with_documents(prompt: &str, documents: &[AttachedDocument]) -> String {
    let mut blocks: Vec<String> = Vec::new();
    for document in documents {
        if document.kind.is_image_part() {
            continue;
        }
        let name = document.filename.as_deref().unwrap_or("attachment");
        match &document.text {
            Some(text) => blocks.push(format!("Attached file \"{name}\":\n{text}")),
            None => blocks.push(format!("Attached file \"{name}\" (no extractable text).")),
        }
    }
    if blocks.is_empty() {
        return prompt.to_string();
    }
    let joined = blocks.join("\n\n");
    if prompt.trim().is_empty() {
        joined
    } else {
        format!("{prompt}\n\n{joined}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_media_type_decides_the_kind() {
        assert_eq!(classify(Some("image/png"), b""), Some(DocumentKind::Image));
        assert_eq!(
            classify(Some("image/jpeg; charset=binary"), b""),
            Some(DocumentKind::Image)
        );
        assert_eq!(
            classify(Some("application/pdf"), b""),
            Some(DocumentKind::Pdf)
        );
        assert_eq!(
            classify(Some("text/markdown"), b"hello"),
            Some(DocumentKind::Text)
        );
        assert_eq!(
            classify(Some("application/json"), b"{}"),
            Some(DocumentKind::Text)
        );
        assert_eq!(classify(Some("IMAGE/PNG"), b""), Some(DocumentKind::Image));
    }

    #[test]
    fn bytes_decide_when_nothing_is_declared() {
        assert_eq!(classify(None, b"plain words"), Some(DocumentKind::Text));
        assert_eq!(classify(None, &[0xff, 0xfe, 0x00]), None);
    }

    #[test]
    fn binary_bytes_that_happen_to_decode_are_not_text() {
        assert_eq!(classify(None, b"\x00\x00\x00\x18ftypisom"), None);
        assert_eq!(classify(None, b"header\x00body"), None);
    }

    #[test]
    fn an_unusable_type_is_refused() {
        assert_eq!(classify(Some("application/zip"), b"PK"), None);
        assert_eq!(classify(Some("video/mp4"), b""), None);
    }

    #[test]
    fn a_pdf_yields_no_text() {
        assert_eq!(document_text(DocumentKind::Pdf, b"%PDF-1.7"), None);
        assert_eq!(document_text(DocumentKind::Image, b"\x89PNG"), None);
    }

    #[test]
    fn a_text_file_yields_its_contents() {
        assert_eq!(
            document_text(DocumentKind::Text, b"port = 8080"),
            Some("port = 8080".to_string())
        );
        assert_eq!(document_text(DocumentKind::Text, b"   \n  "), None);
        assert_eq!(document_text(DocumentKind::Text, &[0xff, 0xfe]), None);
    }

    #[test]
    fn documents_are_folded_into_the_prompt_under_their_names() {
        let out = prompt_with_documents(
            "what port?",
            &[AttachedDocument {
                kind: DocumentKind::Text,
                filename: Some("config.toml".to_string()),
                text: Some("port = 8080".to_string()),
            }],
        );
        assert!(out.starts_with("what port?"), "{out}");
        assert!(out.contains("Attached file \"config.toml\":"), "{out}");
        assert!(out.contains("port = 8080"), "{out}");
    }

    #[test]
    fn a_document_with_no_text_is_still_named() {
        let out = prompt_with_documents(
            "summarize this",
            &[AttachedDocument {
                kind: DocumentKind::Pdf,
                filename: Some("report.pdf".to_string()),
                text: None,
            }],
        );
        assert!(
            out.contains("Attached file \"report.pdf\" (no extractable text)."),
            "{out}"
        );
    }

    #[test]
    fn the_block_is_the_other_clients_spelling() {
        let read = prompt_with_documents(
            "what port?",
            &[AttachedDocument {
                kind: DocumentKind::Text,
                filename: Some("config.toml".to_string()),
                text: Some("port = 8080".to_string()),
            }],
        );
        assert_eq!(
            read,
            "what port?\n\nAttached file \"config.toml\":\nport = 8080"
        );

        let unread = prompt_with_documents(
            "",
            &[AttachedDocument {
                kind: DocumentKind::Pdf,
                filename: Some("report.pdf".to_string()),
                text: None,
            }],
        );
        assert_eq!(
            unread,
            "Attached file \"report.pdf\" (no extractable text)."
        );
    }

    #[test]
    fn a_suffixed_text_type_is_text() {
        for mime in [
            "application/ld+json",
            "application/vnd.api+json",
            "application/sql",
        ] {
            assert_eq!(
                classify(Some(mime), b"anything"),
                Some(DocumentKind::Text),
                "{mime} was refused"
            );
        }

        assert_eq!(
            classify(Some("image/svg+xml"), b"<svg/>"),
            Some(DocumentKind::Image)
        );
    }

    #[test]
    fn an_empty_file_is_not_text() {
        assert_eq!(classify(None, b""), None);
        assert_eq!(classify(None, b"hello"), Some(DocumentKind::Text));
    }

    #[test]
    fn an_image_is_not_inlined() {
        let out = prompt_with_documents(
            "what is this?",
            &[AttachedDocument {
                kind: DocumentKind::Image,
                filename: Some("shot.png".to_string()),
                text: None,
            }],
        );
        assert_eq!(out, "what is this?");
    }

    #[test]
    fn an_empty_prompt_is_just_the_documents() {
        let out = prompt_with_documents(
            "  ",
            &[AttachedDocument {
                kind: DocumentKind::Text,
                filename: None,
                text: Some("body".to_string()),
            }],
        );
        assert_eq!(out, "Attached file \"attachment\":\nbody");
    }
}
