use std::path::{Path, PathBuf};

pub const SKIP_EXIT: i32 = 78;
pub const MASK: &str = "***";
const DIR: &str = "secrets";
const MAX_VALUE_BYTES: usize = 64 * 1024;
const LINE_CAP_BYTES: usize = 64 * 1024;

pub fn is_secret_name(text: &str) -> bool {
    let mut chars = text.chars();
    text.len() <= 128
        && matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn check_value(name: &str, value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err(format!(
            "the value for {name} is empty. Send the value, or remove the secret with `whelk server secret rm`."
        ));
    }
    if value.contains(['\n', '\r', '\0']) {
        return Err(format!(
            "the value for {name} holds a line break or a NUL byte. Send one line; encode a multi-line value, for example as base64."
        ));
    }
    if value.len() > MAX_VALUE_BYTES {
        return Err(format!(
            "the value for {name} is {} bytes. Send {MAX_VALUE_BYTES} bytes or fewer.",
            value.len()
        ));
    }
    Ok(())
}

pub struct Secrets {
    dir: PathBuf,
}

impl Secrets {
    pub fn of(product_dir: &Path) -> Secrets {
        Secrets {
            dir: product_dir.join(DIR),
        }
    }

    fn path(&self, name: &str) -> Result<PathBuf, String> {
        if !is_secret_name(name) {
            return Err(format!(
                "the secret name {name:?} is not usable. Use letters, digits and underscores, starting with a letter or an underscore."
            ));
        }
        Ok(self.dir.join(name))
    }

    pub fn set(&self, name: &str, value: &str) -> Result<(), String> {
        let path = self.path(name)?;
        check_value(name, value)?;
        std::fs::create_dir_all(&self.dir).map_err(|e| {
            format!(
                "could not make {}: {e}. Check that this server's user can write there.",
                self.dir.display()
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| format!("could not close {} to others: {e}.", self.dir.display()))?;
        }
        whelk_core::secret_file::write_private_file(&path, value)
    }

    pub fn remove(&self, name: &str) -> Result<bool, String> {
        match std::fs::remove_file(self.path(name)?) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(format!(
                "could not remove the secret {name}: {e}. Check that this server's user can write {}.",
                self.dir.display()
            )),
        }
    }

    pub fn is_set(&self, name: &str) -> bool {
        self.read(name).is_some()
    }

    pub fn read(&self, name: &str) -> Option<String> {
        let value = std::fs::read_to_string(self.path(name).ok()?).ok()?;
        check_value(name, &value).ok()?;
        Some(value)
    }

    pub fn gather(&self, declared: &[String]) -> (Injection, Vec<String>) {
        let mut values = Vec::new();
        let mut missing = Vec::new();
        for name in declared {
            match self.read(name) {
                Some(value) => values.push((name.clone(), value)),
                None => missing.push(name.clone()),
            }
        }
        (Injection { values }, missing)
    }

    pub fn for_lane(&self, product: &str, declared: &[String]) -> Result<Injection, LaneSkip> {
        match self.gather(declared) {
            (injection, missing) if missing.is_empty() => Ok(injection),
            (_, missing) => Err(LaneSkip {
                product: product.to_string(),
                missing: missing[0].clone(),
            }),
        }
    }
}

pub struct Injection {
    values: Vec<(String, String)>,
}

impl std::fmt::Debug for Injection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.names()).finish()
    }
}

impl Injection {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.values.iter().map(|(name, _)| name.as_str())
    }

    pub fn values(&self) -> &[(String, String)] {
        &self.values
    }

    pub fn redactor(&self) -> Redactor {
        Redactor::new(self.values.iter().map(|(_, value)| value.clone()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneSkip {
    pub product: String,
    pub missing: String,
}

impl LaneSkip {
    pub fn exit_code(&self) -> i32 {
        SKIP_EXIT
    }

    pub fn reason(&self) -> String {
        format!(
            "skipped: the secret {} is not set on this server. Set it with `whelk server secret set {} {}`.",
            self.missing, self.product, self.missing
        )
    }
}

#[derive(Clone, Default)]
pub struct Redactor {
    values: Vec<Vec<u8>>,
}

impl Redactor {
    pub fn new(values: impl IntoIterator<Item = String>) -> Redactor {
        let mut values: Vec<Vec<u8>> = values
            .into_iter()
            .filter(|v| !v.is_empty())
            .map(String::into_bytes)
            .collect();
        values.sort_by_key(|v| std::cmp::Reverse(v.len()));
        values.dedup();
        Redactor { values }
    }

    pub fn mask(&self, bytes: &[u8]) -> Vec<u8> {
        self.mask_until(bytes, bytes.len()).0
    }

    pub fn mask_text(&self, text: &str) -> String {
        String::from_utf8_lossy(&self.mask(text.as_bytes())).into_owned()
    }

    fn mask_until(&self, bytes: &[u8], limit: usize) -> (Vec<u8>, usize) {
        let mut out = Vec::with_capacity(limit);
        let mut at = 0;
        while at < limit {
            match self.values.iter().find(|v| bytes[at..].starts_with(v)) {
                Some(value) => {
                    out.extend_from_slice(MASK.as_bytes());
                    at += value.len();
                }
                None => {
                    out.push(bytes[at]);
                    at += 1;
                }
            }
        }
        (out, at)
    }

    pub fn stream(&self) -> MaskingStream {
        MaskingStream {
            redactor: self.clone(),
            pending: Vec::new(),
        }
    }
}

pub struct MaskingStream {
    redactor: Redactor,
    pending: Vec<u8>,
}

impl MaskingStream {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<u8> {
        if self.redactor.values.is_empty() {
            return bytes.to_vec();
        }
        self.pending.extend_from_slice(bytes);
        let line_end = self
            .pending
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |at| at + 1);
        let longest = self.redactor.values[0].len();
        let limit = if self.pending.len() - line_end > LINE_CAP_BYTES {
            line_end.max((self.pending.len() + 1).saturating_sub(longest))
        } else {
            line_end
        };
        let (out, used) = self.redactor.mask_until(&self.pending, limit);
        self.pending.drain(..used);
        out
    }

    pub fn finish(&mut self) -> Vec<u8> {
        let rest = std::mem::take(&mut self.pending);
        self.redactor.mask(&rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "whelk-secrets-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn a_secret_is_a_private_file_in_a_private_directory() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp("store");
        let secrets = Secrets::of(&dir);
        secrets.set("SMTP_PASSWORD", "hunter2-value").unwrap();
        let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(dir.join("secrets")), 0o700);
        assert_eq!(mode(dir.join("secrets/SMTP_PASSWORD")), 0o600);
        assert!(secrets.is_set("SMTP_PASSWORD"));
        assert!(secrets.remove("SMTP_PASSWORD").unwrap());
        assert!(!secrets.is_set("SMTP_PASSWORD"));
        assert!(!secrets.remove("SMTP_PASSWORD").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_or_a_value_that_could_escape_is_refused() {
        let dir = temp("refuse");
        let secrets = Secrets::of(&dir);
        assert!(secrets.set("../token", "x").unwrap_err().contains("name"));
        assert!(secrets.set("A", "").unwrap_err().contains("empty"));
        assert!(secrets.set("A", "a\nb").unwrap_err().contains("line break"));
        assert!(secrets
            .set("A", &"x".repeat(MAX_VALUE_BYTES + 1))
            .unwrap_err()
            .contains("bytes"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_declared_names_are_gathered() {
        let dir = temp("declared");
        let secrets = Secrets::of(&dir);
        secrets.set("DECLARED", "declared-value").unwrap();
        secrets.set("UNDECLARED", "undeclared-value").unwrap();
        let (injection, missing) = secrets.gather(&["DECLARED".into(), "ABSENT".into()]);
        assert_eq!(injection.names().collect::<Vec<_>>(), ["DECLARED"]);
        assert_eq!(missing, ["ABSENT"]);
        assert!(!format!("{injection:?}").contains("declared-value"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lane_with_a_missing_secret_is_skipped_with_exit_78() {
        let dir = temp("lane");
        let secrets = Secrets::of(&dir);
        secrets.set("MODEL_KEY", "model-key-value").unwrap();
        let ready = secrets
            .for_lane("scriptorium", &["MODEL_KEY".into()])
            .unwrap();
        assert_eq!(ready.values()[0].1, "model-key-value");
        let skip = secrets
            .for_lane("scriptorium", &["MODEL_KEY".into(), "ASC_KEY_ID".into()])
            .unwrap_err();
        assert_eq!(skip.exit_code(), 78);
        assert_eq!(skip.missing, "ASC_KEY_ID");
        assert!(skip
            .reason()
            .contains("whelk server secret set scriptorium ASC_KEY_ID"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_injected_value_is_masked_and_the_longest_wins() {
        let redactor = Redactor::new(["abc".to_string(), "abcdef".to_string(), String::new()]);
        assert_eq!(redactor.mask_text("x abcdef y abc z"), "x *** y *** z");
        assert_eq!(Redactor::default().mask_text("abc"), "abc");
    }

    #[test]
    fn a_value_cut_across_two_reads_is_still_masked() {
        let redactor = Redactor::new(["s3cr3t-token".to_string()]);
        let mut stream = redactor.stream();
        let mut out = stream.push(b"line one\nthe key is s3cr");
        out.extend(stream.push(b"3t-token now\nand a tail"));
        out.extend(stream.finish());
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "line one\nthe key is *** now\nand a tail"
        );
    }

    #[test]
    fn a_long_line_with_no_break_is_written_and_still_masked() {
        let value = "0123456789-secret";
        let redactor = Redactor::new([value.to_string()]);
        let mut stream = redactor.stream();
        let filler = "x".repeat(LINE_CAP_BYTES);
        let mut out = stream.push(filler.as_bytes());
        out.extend(stream.push(b"0123456789-sec"));
        assert!(!out.is_empty(), "an endless line is written as it comes");
        out.extend(stream.push(b"ret and more"));
        out.extend(stream.finish());
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains("secret"), "{}", &text[text.len() - 40..]);
        assert!(text.ends_with("x*** and more"));
    }
}
