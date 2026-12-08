use std::path::{Path, PathBuf};

const MAX_BYTES: usize = 16 * 1024;

pub fn path() -> PathBuf {
    let home = std::env::var("HOME")
        .ok()
        .filter(|home| !home.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".whelk").join("standing-instructions.md")
}

pub fn read() -> String {
    read_at(&path())
}

pub fn read_at(file: &Path) -> String {
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .trim()
        .to_string()
}

pub fn write(text: &str) -> Result<(), String> {
    write_at(&path(), text)
}

pub fn write_at(file: &Path, text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.len() > MAX_BYTES {
        return Err(format!(
            "the standing instructions are longer than {MAX_BYTES} bytes. Shorten them."
        ));
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(file, text).map_err(|e| e.to_string())
}

pub fn block(instructions: &str) -> Option<String> {
    let instructions = instructions.trim();
    if instructions.is_empty() {
        return None;
    }
    Some(format!(
        "The operator set these standing instructions for this agent. Follow them unless a later message overrides one:\n\n{instructions}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!("whelk-soul-{}-{n}/standing.md", std::process::id()))
    }

    #[test]
    fn write_then_read_round_trips_trimmed() {
        let file = temp();
        write_at(&file, "  Prefer the rebase workflow.\n").unwrap();
        assert_eq!(read_at(&file), "Prefer the rebase workflow.");
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_block_is_built_only_from_non_empty_instructions() {
        assert_eq!(block("   "), None);
        let built = block("Always run the tests.").expect("a block");
        assert!(built.contains("standing instructions"));
        assert!(built.contains("Always run the tests."));
    }

    #[test]
    fn instructions_over_the_cap_are_refused() {
        let file = temp();
        let big = "x".repeat(MAX_BYTES + 1);
        assert!(write_at(&file, &big).is_err());
    }

    #[test]
    fn a_missing_file_reads_as_empty() {
        assert_eq!(read_at(&temp()), "");
    }
}
