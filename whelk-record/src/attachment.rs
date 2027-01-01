use std::path::Path;

use whelk_core::document::{classify, document_text, AttachedDocument, DocumentKind};

#[derive(Debug, Clone)]
pub struct Attachment {
    pub kind: DocumentKind,
    pub mime_type: String,
    pub filename: Option<String>,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentRefusal {
    TooLarge,
    Unsupported,
}

impl Attachment {
    pub fn from_path(path: &Path) -> Result<Result<Attachment, AttachmentRefusal>, std::io::Error> {
        let metadata = std::fs::metadata(path)?;
        if metadata.len() > MAX_ATTACHMENT_BYTES {
            return Ok(Err(AttachmentRefusal::TooLarge));
        }
        let bytes = std::fs::read(path)?;
        let mime = mime_for(path);
        let Some(kind) = classify(mime.as_deref(), &bytes) else {
            return Ok(Err(AttachmentRefusal::Unsupported));
        };
        Ok(Ok(Attachment {
            kind,
            mime_type: mime.unwrap_or_else(|| default_mime(kind).to_string()),
            filename: path
                .file_name()
                .map(|name| name.to_string_lossy().to_string()),
            bytes,
        }))
    }

    pub fn note(&self) -> Option<&'static str> {
        (self.kind == DocumentKind::Pdf).then_some("text not read")
    }

    pub fn as_document(&self) -> AttachedDocument {
        AttachedDocument {
            kind: self.kind,
            filename: self.filename.clone(),
            text: document_text(self.kind, &self.bytes),
        }
    }

    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime_type, base64(&self.bytes))
    }
}

pub use whelk_core::document_ingest::MAX_ATTACHMENT_BYTES;

fn mime_for(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_string_lossy().to_lowercase();
    let mime = match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "xml" => "application/xml",
        "yaml" | "yml" => "application/yaml",
        "toml" => "application/toml",
        "sh" => "application/x-sh",
        "md" | "markdown" => "text/markdown",
        "txt" | "log" | "csv" | "rs" | "py" | "js" | "ts" | "swift" | "kt" | "go" | "c" | "h"
        | "cpp" | "java" | "rb" | "css" | "html" | "sql" | "conf" | "ini" => "text/plain",
        _ => return None,
    };
    Some(mime.to_string())
}

fn default_mime(kind: DocumentKind) -> &'static str {
    match kind {
        DocumentKind::Image => "image/png",
        DocumentKind::Pdf => "application/pdf",
        DocumentKind::Text => "text/plain",
    }
}

pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_published_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn base64_carries_high_bytes() {
        assert_eq!(base64(&[0xff, 0xfe, 0xfd]), "//79");
        assert_eq!(base64(&[0x89, 0x50, 0x4e, 0x47]), "iVBORw==");
    }

    #[test]
    fn an_extension_names_the_media_type() {
        assert_eq!(
            mime_for(Path::new("/tmp/a.PNG")).as_deref(),
            Some("image/png")
        );
        assert_eq!(
            mime_for(Path::new("/tmp/report.pdf")).as_deref(),
            Some("application/pdf")
        );
        assert_eq!(
            mime_for(Path::new("/tmp/main.rs")).as_deref(),
            Some("text/plain")
        );
        assert_eq!(mime_for(Path::new("/tmp/README")), None);
        assert_eq!(mime_for(Path::new("/tmp/clip.mp4")), None);
    }

    #[test]
    fn a_pdf_chip_says_its_text_was_not_read() {
        let pdf = Attachment {
            kind: DocumentKind::Pdf,
            mime_type: "application/pdf".to_string(),
            filename: Some("r.pdf".to_string()),
            bytes: b"%PDF".to_vec(),
        };
        assert_eq!(pdf.note(), Some("text not read"));

        let text = Attachment {
            kind: DocumentKind::Text,
            mime_type: "text/plain".to_string(),
            filename: None,
            bytes: b"hello".to_vec(),
        };
        assert_eq!(text.note(), None);
    }

    #[test]
    fn a_file_reads_back_as_what_it_is() {
        let directory = std::env::temp_dir().join(format!("whelk-attach-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join("notes.txt");
        std::fs::write(&path, b"port = 8080").expect("write");

        let attachment = Attachment::from_path(&path)
            .expect("reads")
            .expect("is usable");
        assert_eq!(attachment.kind, DocumentKind::Text);
        assert_eq!(attachment.filename.as_deref(), Some("notes.txt"));
        assert_eq!(
            attachment.as_document().text.as_deref(),
            Some("port = 8080")
        );

        let other = directory.join("clip.mp4");
        std::fs::write(&other, b"\x00\x00\x00\x18ftyp").expect("write");
        assert_eq!(
            Attachment::from_path(&other).expect("reads").err(),
            Some(AttachmentRefusal::Unsupported)
        );

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_file_too_large_is_refused() {
        let directory =
            std::env::temp_dir().join(format!("whelk-attach-big-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join("big.txt");
        std::fs::write(&path, vec![b'a'; (MAX_ATTACHMENT_BYTES + 1) as usize]).expect("write");
        assert_eq!(
            Attachment::from_path(&path).expect("reads").err(),
            Some(AttachmentRefusal::TooLarge)
        );
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn an_image_becomes_a_data_url() {
        let image = Attachment {
            kind: DocumentKind::Image,
            mime_type: "image/png".to_string(),
            filename: Some("a.png".to_string()),
            bytes: b"foo".to_vec(),
        };
        assert_eq!(image.data_url(), "data:image/png;base64,Zm9v");
    }
}
