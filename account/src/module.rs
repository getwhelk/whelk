pub const PLATFORMS: [&str; 3] = ["linux-x86_64", "linux-aarch64", "macos-aarch64"];
pub const LATEST: &str = "latest";
const SIGNATURE_SUFFIX: &str = ".sig";
const MOST_VERSION_BYTES: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub platform: &'static str,
    pub signature: bool,
}

pub fn download_of(rest: &str) -> Option<Download> {
    let (name, signature) = match rest.strip_suffix(SIGNATURE_SUFFIX) {
        Some(name) => (name, true),
        None => (rest, false),
    };
    let platform = PLATFORMS.into_iter().find(|known| *known == name)?;
    Some(Download {
        platform,
        signature,
    })
}

pub fn version_of(text: Option<&str>) -> Option<&str> {
    let Some(text) = text else {
        return Some(LATEST);
    };
    let fits = !text.is_empty()
        && text.len() <= MOST_VERSION_BYTES
        && text.as_bytes()[0].is_ascii_digit()
        && !text.contains("..")
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    fits.then_some(text)
}

impl Download {
    pub fn key(&self, version: &str) -> String {
        let suffix = if self.signature { SIGNATURE_SUFFIX } else { "" };
        format!("enterprise/{version}/{}{suffix}", self.platform)
    }

    pub fn file_name(&self) -> String {
        let suffix = if self.signature { SIGNATURE_SUFFIX } else { "" };
        format!("whelk-enterprise-{}{suffix}", self.platform)
    }

    pub fn content_type(&self) -> &'static str {
        match self.signature {
            true => "application/json",
            false => "application/octet-stream",
        }
    }
}
