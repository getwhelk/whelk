use std::path::{Component, Path, PathBuf};

use crate::event::{ContextSnapshot, MessageId, SnapshotFile, SnapshotLimit};

pub const MAX_SNAPSHOT_BYTES: u64 = 256 * 1024;

pub const NEVER_WALKED: &[&str] = &[".git", ".hg", ".svn", "node_modules", "target", ".venv"];

pub const SNIFF_BYTES: usize = 8192;

pub const MAX_SNAPSHOT_FILES: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub path: String,
    pub text: String,
    pub binary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub message_id: String,
    pub mention: String,
    pub root: Option<String>,
    pub excluded_any: bool,
}

pub fn snapshot(resolution: Resolution, candidates: Vec<Candidate>) -> ContextSnapshot {
    let mut text = String::new();
    let mut files = Vec::new();
    let mut spent: u64 = 0;
    let mut hit_bytes = false;
    let mut hit_files = false;
    let mut hit_binary = false;

    for candidate in candidates {
        if candidate.binary {
            hit_binary = true;
            continue;
        }
        if files.len() == MAX_SNAPSHOT_FILES {
            hit_files = true;
            break;
        }
        let room = MAX_SNAPSHOT_BYTES.saturating_sub(spent);
        let whole = candidate.text.len() as u64;
        if whole <= room {
            spent += whole;
            text.push_str(&candidate.text);
            files.push(SnapshotFile {
                path: candidate.path,
                bytes: whole,
                truncated: false,
            });
            continue;
        }
        let mut cut = room as usize;
        while cut > 0 && !candidate.text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.push_str(&candidate.text[..cut]);
        files.push(SnapshotFile {
            path: candidate.path,
            bytes: cut as u64,
            truncated: true,
        });
        hit_bytes = true;
        break;
    }

    let limit = if hit_binary {
        SnapshotLimit::Binary
    } else if hit_bytes {
        SnapshotLimit::Bytes
    } else if hit_files {
        SnapshotLimit::Files
    } else if resolution.excluded_any {
        SnapshotLimit::Excluded
    } else {
        SnapshotLimit::None
    };

    ContextSnapshot {
        message_id: MessageId(resolution.message_id),
        mention: resolution.mention,
        root: resolution.root,
        text,
        files,
        limit,
        access: None,
    }
}

#[uniffi::export]
pub fn mention_max_bytes() -> u64 {
    MAX_SNAPSHOT_BYTES
}

#[uniffi::export]
pub fn mention_max_files() -> u32 {
    MAX_SNAPSHOT_FILES as u32
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JailError {
    Outside(String),
    Io(String),
}

impl std::fmt::Display for JailError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JailError::Outside(path) => write!(
                f,
                "{path} is outside the folder this may read, so it was not read. \
                 Name a path inside that folder."
            ),
            JailError::Io(why) => write!(f, "Filesystem error: {why}"),
        }
    }
}

impl std::error::Error for JailError {}

pub fn resolve_within(root: &Path, relative: &str) -> Result<PathBuf, JailError> {
    let rel = Path::new(relative);
    if rel.is_absolute() {
        return Err(JailError::Outside(relative.to_string()));
    }

    let mut stack: Vec<Component> = Vec::new();
    for component in rel.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if stack.pop().is_none() {
                    return Err(JailError::Outside(relative.to_string()));
                }
            }
            Component::Normal(c) => stack.push(Component::Normal(c)),
            Component::RootDir | Component::Prefix(_) => {
                return Err(JailError::Outside(relative.to_string()))
            }
        }
    }
    let mut lexical = root.to_path_buf();
    for c in stack {
        lexical.push(c.as_os_str());
    }

    let root = root
        .canonicalize()
        .map_err(|e| JailError::Io(e.to_string()))?;

    // A symlink is followed only when its target can be proven inside the
    // root. A dangling link proves nothing, and a write through it lands
    // wherever the link points — outside the workspace, in a home directory,
    // in a config file — behind a preview that reads as a new file. It is
    // refused as outside rather than trusted as empty.
    if is_symlink(&lexical) {
        return match lexical.canonicalize() {
            Ok(canonical) if canonical.starts_with(&root) => Ok(canonical),
            _ => Err(JailError::Outside(relative.to_string())),
        };
    }

    if let Ok(canonical) = lexical.canonicalize() {
        return if canonical.starts_with(&root) {
            Ok(canonical)
        } else {
            Err(JailError::Outside(relative.to_string()))
        };
    }

    let mut ancestor = lexical.parent();
    while let Some(dir) = ancestor {
        // The same rule for a directory on the way down: a dangling link there
        // would have `create_dir_all` build the rest of the path wherever it
        // points.
        if is_symlink(dir) && dir.canonicalize().is_err() {
            return Err(JailError::Outside(relative.to_string()));
        }
        if let Ok(canonical) = dir.canonicalize() {
            return if canonical.starts_with(&root) {
                Ok(lexical)
            } else {
                Err(JailError::Outside(relative.to_string()))
            };
        }
        ancestor = dir.parent();
    }
    Ok(lexical)
}

fn is_symlink(path: &Path) -> bool {
    path.symlink_metadata()
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false)
}

#[uniffi::export]
pub fn mention_walks_into(name: String) -> bool {
    !NEVER_WALKED.contains(&name.as_str())
}

#[uniffi::export]
pub fn mention_sniff_bytes() -> u32 {
    SNIFF_BYTES as u32
}

#[uniffi::export]
pub fn mention_grant_named(mention: String, grant_names: Vec<String>) -> Option<String> {
    let first = mention.split('/').next().unwrap_or_default();
    if first.is_empty() {
        return None;
    }
    grant_names.into_iter().find(|name| name == first)
}

#[uniffi::export]
pub fn mention_under_grant(mention: String, grant_name: String) -> String {
    mention
        .strip_prefix(&grant_name)
        .map(|rest| rest.trim_start_matches('/').to_string())
        .unwrap_or(mention)
}

pub fn resolve_local(
    root: &Path,
    message_id: &str,
    mention: &str,
) -> Result<ContextSnapshot, JailError> {
    let target = resolve_within(root, mention)?;

    let canonical = root.canonicalize();
    let base = canonical.as_deref().unwrap_or(root);

    let mut candidates = Vec::new();
    let mut excluded_any = false;
    collect(&target, base, &mut candidates, &mut excluded_any);

    Ok(snapshot(
        Resolution {
            message_id: message_id.to_string(),
            mention: mention.to_string(),
            root: Some(base.display().to_string()),
            excluded_any,
        },
        candidates,
    ))
}

pub fn local_candidates(root: &Path, prefix: &str) -> Candidates {
    let canonical = root.canonicalize();
    let base = canonical.as_deref().unwrap_or(root);
    let (directory, needle) = match prefix.rsplit_once('/') {
        Some((directory, needle)) => (directory, needle),
        None => ("", prefix),
    };
    let Ok(listing) = resolve_within(base, directory) else {
        return Candidates::default();
    };
    let Ok(entries) = std::fs::read_dir(&listing) else {
        return Candidates::default();
    };
    let mut found: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !mention_walks_into(name.clone()) {
                return None;
            }
            if !needle.is_empty() && crate::search::find_ignoring_case(&name, needle).is_none() {
                return None;
            }
            let is_directory = entry.file_type().map(|it| it.is_dir()).unwrap_or(false);
            let shown = if directory.is_empty() {
                name
            } else {
                format!("{directory}/{name}")
            };
            Some(if is_directory {
                format!("{shown}/")
            } else {
                shown
            })
        })
        .collect();
    found.sort();
    let total = found.len();
    found.truncate(MAX_CANDIDATES);
    Candidates {
        names: found,
        total,
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Candidates {
    pub names: Vec<String>,
    pub total: usize,
}

pub const MAX_CANDIDATES: usize = 100;

#[uniffi::export]
pub fn mention_max_candidates() -> u32 {
    MAX_CANDIDATES as u32
}

fn read_capped(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut buffer = vec![0u8; MAX_SNAPSHOT_BYTES as usize];
    let read = file.read(&mut buffer)?;
    buffer.truncate(read);
    if mention_is_binary(buffer.iter().take(SNIFF_BYTES).copied().collect()) {
        return Ok(String::new());
    }
    let mut text = String::from_utf8_lossy(&buffer).into_owned();
    while !text.is_empty() && !text.is_char_boundary(text.len()) {
        text.pop();
    }
    Ok(text)
}

fn collect(path: &Path, root: &Path, out: &mut Vec<Candidate>, excluded_any: &mut bool) {
    if out.len() > MAX_SNAPSHOT_FILES {
        return;
    }
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.is_file() {
        if meta.len() > MAX_SNAPSHOT_BYTES {
            let Ok(text) = read_capped(path) else {
                return;
            };
            let relative = path
                .strip_prefix(root)
                .unwrap_or(path)
                .display()
                .to_string();
            out.push(Candidate {
                path: relative,
                text,
                binary: false,
            });
            return;
        }
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let relative = path
            .strip_prefix(root)
            .unwrap_or(path)
            .display()
            .to_string();
        let binary = mention_is_binary(bytes.iter().take(SNIFF_BYTES).copied().collect());
        out.push(Candidate {
            path: relative,
            text: if binary {
                String::new()
            } else {
                String::from_utf8_lossy(&bytes).into_owned()
            },
            binary,
        });
        return;
    }
    if !meta.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for child in paths {
        let name = child
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !mention_walks_into(name) {
            *excluded_any = true;
            continue;
        }
        collect(&child, root, out, excluded_any);
    }
}

#[uniffi::export]
pub fn mention_is_binary(sniffed: Vec<u8>) -> bool {
    sniffed.iter().take(SNIFF_BYTES).any(|byte| *byte == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolution() -> Resolution {
        Resolution {
            message_id: "m1".to_string(),
            mention: "docs".to_string(),
            root: Some("/src/whelk".to_string()),
            excluded_any: false,
        }
    }

    fn file(path: &str, text: &str) -> Candidate {
        Candidate {
            path: path.to_string(),
            text: text.to_string(),
            binary: false,
        }
    }

    #[test]
    fn a_walk_refuses_the_directories_no_mention_ever_means() {
        for name in NEVER_WALKED {
            assert!(
                !mention_walks_into(name.to_string()),
                "{name} is on the list and must not be walked into"
            );
        }
        assert!(mention_walks_into("src".to_string()));
        assert!(mention_walks_into("docs".to_string()));
        assert!(mention_walks_into("my-target".to_string()));
        assert!(mention_walks_into(".gitignore".to_string()));
    }

    fn grants() -> Vec<String> {
        vec!["notes".to_string(), "src".to_string()]
    }

    #[test]
    fn a_mention_that_starts_with_a_grant_name_reads_the_device() {
        assert_eq!(
            mention_grant_named("notes/plan.md".to_string(), grants()),
            Some("notes".to_string())
        );
        assert_eq!(
            mention_under_grant("notes/plan.md".to_string(), "notes".to_string()),
            "plan.md"
        );
    }

    #[test]
    fn a_mention_of_the_grant_itself_is_its_root() {
        assert_eq!(
            mention_grant_named("notes".to_string(), grants()),
            Some("notes".to_string())
        );
        assert_eq!(
            mention_under_grant("notes".to_string(), "notes".to_string()),
            ""
        );
        assert_eq!(
            mention_under_grant("notes/".to_string(), "notes".to_string()),
            ""
        );
    }

    #[test]
    fn a_mention_naming_no_grant_is_the_hubs() {
        assert_eq!(
            mention_grant_named("docs/plan.md".to_string(), grants()),
            None
        );
        assert_eq!(mention_grant_named(String::new(), grants()), None);
        assert_eq!(
            mention_grant_named("notes/plan.md".to_string(), Vec::new()),
            None
        );
    }

    #[test]
    fn a_prefix_of_a_grant_name_does_not_reach_it() {
        assert_eq!(mention_grant_named("no".to_string(), grants()), None);
        assert_eq!(mention_grant_named("notesy/a".to_string(), grants()), None);
    }

    #[test]
    fn a_grant_wins_a_name_the_hub_also_has() {
        assert_eq!(
            mention_grant_named("src/main.rs".to_string(), grants()),
            Some("src".to_string())
        );
    }

    #[test]
    fn a_nul_in_the_sniffed_block_is_what_makes_a_file_binary() {
        assert!(!mention_is_binary(b"plain text".to_vec()));
        assert!(mention_is_binary(vec![b'P', b'N', b'G', 0, 26]));
        assert!(mention_is_binary(vec![0]));
        assert!(!mention_is_binary(Vec::new()));
    }

    #[test]
    fn a_nul_past_the_sniffed_block_does_not_change_the_answer() {
        let mut long = vec![b'a'; SNIFF_BYTES];
        long.push(0);
        assert!(!mention_is_binary(long));
        assert_eq!(mention_sniff_bytes() as usize, SNIFF_BYTES);
    }

    #[test]
    fn everything_that_fits_goes_in_whole_and_in_the_callers_order() {
        let snapshot = snapshot(
            resolution(),
            vec![file("a.md", "first "), file("b.md", "second")],
        );

        assert_eq!(snapshot.text, "first second");
        assert_eq!(
            snapshot
                .files
                .iter()
                .map(|f| f.path.as_str())
                .collect::<Vec<_>>(),
            vec!["a.md", "b.md"]
        );
        assert!(snapshot.files.iter().all(|f| !f.truncated));
        assert_eq!(snapshot.limit, SnapshotLimit::None);
    }

    #[test]
    fn the_file_that_does_not_fit_is_cut_rather_than_dropped() {
        let big = "x".repeat(MAX_SNAPSHOT_BYTES as usize);
        let snapshot = snapshot(resolution(), vec![file("a.md", "ab"), file("b.md", &big)]);

        assert_eq!(snapshot.files.len(), 2);
        assert!(!snapshot.files[0].truncated);
        assert!(snapshot.files[1].truncated);
        assert_eq!(snapshot.files[1].bytes, MAX_SNAPSHOT_BYTES - 2);
        assert_eq!(snapshot.text.len() as u64, MAX_SNAPSHOT_BYTES);
        assert_eq!(snapshot.limit, SnapshotLimit::Bytes);
    }

    #[test]
    fn a_cut_never_lands_inside_a_character() {
        let filler = "x".repeat(MAX_SNAPSHOT_BYTES as usize - 1);
        let snapshot = snapshot(
            resolution(),
            vec![file("a.md", &filler), file("b.md", "日本語")],
        );

        assert_eq!(
            snapshot.files[1].bytes, 0,
            "one byte of room fits no character"
        );
        assert!(snapshot.files[1].truncated);
        assert!(snapshot.text.is_char_boundary(snapshot.text.len()));
    }

    #[test]
    fn a_file_the_budget_never_reached_is_still_recorded_at_zero() {
        let big = "x".repeat(MAX_SNAPSHOT_BYTES as usize);
        let snapshot = snapshot(
            resolution(),
            vec![file("a.md", &big), file("b.md", "never reached")],
        );

        assert_eq!(snapshot.files.len(), 2);
        assert_eq!(snapshot.files[1].bytes, 0);
        assert!(snapshot.files[1].truncated);
    }

    #[test]
    fn the_file_count_bounds_what_bytes_do_not() {
        let many: Vec<Candidate> = (0..MAX_SNAPSHOT_FILES + 5)
            .map(|index| file(&format!("f{index}.md"), "x"))
            .collect();
        let snapshot = snapshot(resolution(), many);

        assert_eq!(snapshot.files.len(), MAX_SNAPSHOT_FILES);
        assert_eq!(snapshot.limit, SnapshotLimit::Files);
    }

    #[test]
    fn a_file_the_caller_calls_binary_is_left_out_and_said() {
        let snapshot = snapshot(
            resolution(),
            vec![
                file("a.md", "text"),
                Candidate {
                    path: "logo.png".to_string(),
                    text: String::new(),
                    binary: true,
                },
            ],
        );

        assert_eq!(snapshot.files.len(), 1);
        assert_eq!(snapshot.limit, SnapshotLimit::Binary);
    }

    #[test]
    fn an_exclusion_the_caller_made_is_recorded_when_nothing_else_bit() {
        let mut asked = resolution();
        asked.excluded_any = true;
        let snapshot = snapshot(asked, vec![file("a.md", "text")]);

        assert_eq!(snapshot.limit, SnapshotLimit::Excluded);
    }

    #[test]
    fn only_the_first_reason_is_recorded() {
        let big = "x".repeat(MAX_SNAPSHOT_BYTES as usize + 1);
        let mut asked = resolution();
        asked.excluded_any = true;
        let snapshot = snapshot(
            asked,
            vec![
                Candidate {
                    path: "logo.png".to_string(),
                    text: String::new(),
                    binary: true,
                },
                file("a.md", &big),
            ],
        );

        assert_eq!(snapshot.limit, SnapshotLimit::Binary);
    }

    #[test]
    fn a_mention_that_found_nothing_is_an_empty_snapshot_rather_than_no_event() {
        let snapshot = snapshot(resolution(), Vec::new());

        assert!(snapshot.text.is_empty());
        assert!(snapshot.files.is_empty());
        assert_eq!(snapshot.limit, SnapshotLimit::None);
        assert_eq!(snapshot.mention, "docs");
    }

    #[test]
    fn the_exported_bounds_are_the_ones_enforced() {
        assert_eq!(mention_max_bytes(), MAX_SNAPSHOT_BYTES);
        assert_eq!(mention_max_files() as usize, MAX_SNAPSHOT_FILES);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Mention {
    pub target: String,
    pub at: u32,
    pub end: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MentionEdit {
    pub text: String,
    pub caret: u32,
}

#[uniffi::export]
pub fn mention_being_typed(text: String, caret: u32) -> Option<Mention> {
    let caret = (caret as usize).min(text.len());
    if !text.is_char_boundary(caret) {
        return None;
    }
    let at = text[..caret].rfind('@')?;
    let starts_a_word = text[..at]
        .chars()
        .next_back()
        .map(|before| before.is_whitespace())
        .unwrap_or(true);
    if !starts_a_word {
        return None;
    }
    let after = at + 1;
    if text[after..caret].contains(char::is_whitespace) {
        return None;
    }
    let end = text[after..]
        .find(char::is_whitespace)
        .map(|offset| after + offset)
        .unwrap_or(text.len());
    Some(Mention {
        target: text[after..end].to_string(),
        at: at as u32,
        end: end as u32,
    })
}

#[uniffi::export]
pub fn apply_mention(text: String, mention: Mention, chosen: String) -> MentionEdit {
    let at = (mention.at as usize).min(text.len());
    let end = (mention.end as usize).clamp(at, text.len());
    if !text.is_char_boundary(at) || !text.is_char_boundary(end) {
        let caret = text.len() as u32;
        return MentionEdit { text, caret };
    }
    let needs_space = !text[end..].starts_with(char::is_whitespace);
    let inserted = if needs_space {
        format!("@{chosen} ")
    } else {
        format!("@{chosen}")
    };
    let caret = (at + inserted.len()) as u32;
    let mut edited = String::with_capacity(text.len() + inserted.len());
    edited.push_str(&text[..at]);
    edited.push_str(&inserted);
    edited.push_str(&text[end..]);
    MentionEdit {
        text: edited,
        caret,
    }
}

#[uniffi::export]
pub fn parse_mentions(text: String) -> Vec<Mention> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = 0usize;
    while at < bytes.len() {
        if bytes[at] != b'@' {
            at += 1;
            continue;
        }
        let starts_a_word = text[..at]
            .chars()
            .next_back()
            .map(|before| before.is_whitespace())
            .unwrap_or(true);
        if !starts_a_word {
            at += 1;
            continue;
        }
        let after = at + 1;
        let mut end = text[after..]
            .find(char::is_whitespace)
            .map(|offset| after + offset)
            .unwrap_or(bytes.len());
        while end > after && matches!(bytes[end - 1], b',' | b'.' | b';' | b':' | b'!' | b'?') {
            end -= 1;
        }
        if end > after {
            found.push(Mention {
                target: text[after..end].to_string(),
                at: at as u32,
                end: end as u32,
            });
        }
        at = end.max(after);
    }
    found
}

#[cfg(test)]
mod parse_tests {
    use super::*;

    fn targets(line: &str) -> Vec<String> {
        parse_mentions(line.to_string())
            .into_iter()
            .map(|it| it.target)
            .collect()
    }

    #[test]
    fn a_mention_at_the_start_of_a_line_is_one() {
        assert_eq!(targets("@docs what is in here"), vec!["docs"]);
    }

    #[test]
    fn a_mention_after_a_space_is_one() {
        assert_eq!(targets("look at @src/main.rs please"), vec!["src/main.rs"]);
    }

    #[test]
    fn an_email_address_is_not_a_mention() {
        assert!(targets("mail me at someone@example.com").is_empty());
        assert!(targets("you@home is where I am").is_empty());
    }

    #[test]
    fn a_bare_at_is_not_a_mention() {
        assert!(targets("@").is_empty());
        assert!(targets("say @ then stop").is_empty());
    }

    #[test]
    fn the_punctuation_that_ends_a_clause_is_not_part_of_the_path() {
        assert_eq!(targets("look at @docs, then @src."), vec!["docs", "src"]);
    }

    #[test]
    fn several_mentions_come_back_in_the_order_they_were_typed() {
        assert_eq!(targets("@a and @b and @c"), vec!["a", "b", "c"]);
    }

    #[test]
    fn the_span_covers_the_at_and_the_target_and_nothing_else() {
        let line = "look at @docs, then";
        let found = parse_mentions(line.to_string());
        assert_eq!(found.len(), 1);
        let span = &line[found[0].at as usize..found[0].end as usize];
        assert_eq!(span, "@docs");
    }

    #[test]
    fn a_multi_byte_line_gives_offsets_that_slice_it() {
        let line = "日本語 @docs 日本語";
        let found = parse_mentions(line.to_string());
        assert_eq!(found.len(), 1);
        assert_eq!(&line[found[0].at as usize..found[0].end as usize], "@docs");
    }

    #[test]
    fn a_multi_byte_target_does_not_panic_the_scan() {
        for line in [
            "@\u{e0}.md",
            "@\u{160}ablona",
            "@notes\u{2020}",
            "@\u{2605}",
            "@docs\u{a0}",
            "look at @caf\u{e9}/menu.md now",
        ] {
            for mention in parse_mentions(line.to_string()) {
                let span = &line[mention.at as usize..mention.end as usize];
                assert!(span.starts_with('@'), "{line}: {span}");
            }
        }
    }

    #[test]
    fn a_target_with_an_accent_comes_back_whole() {
        assert_eq!(targets("@caf\u{e9}/menu.md"), vec!["caf\u{e9}/menu.md"]);
    }

    #[test]
    fn whitespace_this_scan_used_to_miss_still_ends_a_mention() {
        assert_eq!(targets("@docs\u{3000}next"), vec!["docs"]);
    }

    #[test]
    fn a_non_breaking_space_ends_a_mention_rather_than_joining_it() {
        assert_eq!(targets("@docs\u{a0}next"), vec!["docs"]);
    }

    #[test]
    fn an_ordinary_message_holds_no_mentions() {
        assert!(targets("what is a whelk").is_empty());
    }
}

#[cfg(test)]
mod picker_tests {
    use super::*;

    fn typing(marked: &str) -> Option<Mention> {
        let caret = marked.find('|').expect("mark the caret with |");
        mention_being_typed(marked.replace('|', ""), caret as u32)
    }

    #[test]
    fn a_bare_at_is_a_mention_with_nothing_named_yet() {
        let mention = typing("look at @|").expect("a picker opens");

        assert_eq!(mention.target, "");
        assert!(parse_mentions("look at @".to_string()).is_empty());
    }

    #[test]
    fn what_is_typed_so_far_is_the_target() {
        assert_eq!(typing("@src/ma|").expect("open").target, "src/ma");
    }

    #[test]
    fn the_span_is_the_whole_token_even_with_the_caret_in_the_middle() {
        let mention = typing("@src/|main.rs").expect("open");

        assert_eq!(mention.target, "src/main.rs");
        assert_eq!(mention.end as usize, "@src/main.rs".len());
    }

    #[test]
    fn a_caret_in_ordinary_prose_opens_nothing() {
        assert_eq!(typing("what is a whelk|"), None);
        assert_eq!(typing("look at @docs then|"), None);
    }

    #[test]
    fn an_email_address_is_not_a_mention_here_either() {
        assert_eq!(typing("mail a@b.co|"), None);
    }

    #[test]
    fn the_nearest_at_before_the_caret_wins() {
        let mention = typing("@one and @tw|o more").expect("open");

        assert_eq!(mention.target, "two");
    }

    #[test]
    fn an_accented_path_does_not_panic() {
        let mention = typing("@à.m|d").expect("open");

        assert_eq!(mention.target, "à.md");
    }

    #[test]
    fn a_caret_inside_a_character_is_refused_rather_than_panicking() {
        assert_eq!(mention_being_typed("@à".to_string(), 2), None);
    }

    #[test]
    fn choosing_replaces_the_whole_mention_and_leaves_a_space() {
        let text = "look at @src/ma".to_string();
        let mention = mention_being_typed(text.clone(), text.len() as u32).expect("open");

        let edit = apply_mention(text, mention, "src/main.rs".to_string());

        assert_eq!(edit.text, "look at @src/main.rs ");
        assert_eq!(edit.caret as usize, edit.text.len());
    }

    #[test]
    fn choosing_keeps_what_follows_and_adds_no_second_space() {
        let text = "read @src/ma then stop".to_string();
        let mention = mention_being_typed(text.clone(), 12).expect("open");

        let edit = apply_mention(text, mention, "src/main.rs".to_string());

        assert_eq!(edit.text, "read @src/main.rs then stop");
        assert_eq!(edit.caret as usize, "read @src/main.rs".len());
    }

    #[test]
    fn choosing_for_a_bare_at_names_it() {
        let text = "@".to_string();
        let mention = mention_being_typed(text.clone(), 1).expect("open");

        assert_eq!(
            apply_mention(text, mention, "docs".to_string()).text,
            "@docs "
        );
    }

    #[test]
    fn what_a_choice_produces_parses_back_to_that_choice() {
        let text = "look at @sr".to_string();
        let mention = mention_being_typed(text.clone(), text.len() as u32).expect("open");

        let edit = apply_mention(text, mention, "src/main.rs".to_string());

        assert_eq!(
            parse_mentions(edit.text)
                .into_iter()
                .map(|it| it.target)
                .collect::<Vec<_>>(),
            vec!["src/main.rs"]
        );
    }
}

pub fn prompt_with_mentions(prompt: &str, snapshots: &[ContextSnapshot]) -> String {
    let mut blocks: Vec<String> = Vec::new();
    for snapshot in snapshots {
        let name = &snapshot.mention;
        if snapshot.text.trim().is_empty() {
            blocks.push(format!("Mentioned \"@{name}\" (nothing to read)."));
            continue;
        }
        let mut block = format!("Mentioned \"@{name}\":\n{}", snapshot.text);
        if let Some(why) = limit_sentence(snapshot.limit) {
            block.push_str("\n\n");
            block.push_str(why);
        }
        blocks.push(block);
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

fn limit_sentence(limit: SnapshotLimit) -> Option<&'static str> {
    match limit {
        SnapshotLimit::None => None,
        SnapshotLimit::Bytes => {
            Some("(Truncated: the folder is larger than one mention may carry.)")
        }
        SnapshotLimit::Files => {
            Some("(Truncated: the folder holds more files than one mention may carry.)")
        }
        SnapshotLimit::Binary => Some("(Some files were left out because they are not text.)"),
        SnapshotLimit::Excluded => {
            Some("(Some folders were left out, such as version-control directories.)")
        }
        SnapshotLimit::Unknown => Some("(Some of the folder was left out.)"),
    }
}

#[uniffi::export]
pub fn mention_prompt(prompt: String, snapshots_json: String) -> String {
    let Ok(snapshots) = serde_json::from_str::<Vec<ContextSnapshot>>(&snapshots_json) else {
        return prompt;
    };
    prompt_with_mentions(&prompt, &snapshots)
}

#[cfg(test)]
mod injection_tests {
    use super::*;
    use crate::event::{MessageId, SnapshotFile};

    fn snapshot(mention: &str, text: &str, limit: SnapshotLimit) -> ContextSnapshot {
        ContextSnapshot {
            message_id: MessageId("m1".into()),
            mention: mention.to_string(),
            root: Some("/w".into()),
            text: text.to_string(),
            files: vec![SnapshotFile {
                path: "a.txt".into(),
                bytes: text.len() as u64,
                truncated: false,
            }],
            limit,
            access: None,
        }
    }

    #[test]
    fn a_mention_puts_its_bytes_in_front_of_the_model() {
        let folded = prompt_with_mentions(
            "what does this do",
            &[snapshot("src", "fn main() {}", SnapshotLimit::None)],
        );
        assert!(folded.starts_with("what does this do"), "{folded}");
        assert!(folded.contains("Mentioned \"@src\":"), "{folded}");
        assert!(folded.contains("fn main() {}"), "{folded}");
    }

    #[test]
    fn a_mention_that_read_nothing_is_still_in_the_prompt() {
        let folded = prompt_with_mentions("look", &[snapshot("empty", "", SnapshotLimit::None)]);
        assert!(
            folded.contains("Mentioned \"@empty\" (nothing to read)."),
            "{folded}"
        );
    }

    #[test]
    fn a_truncated_snapshot_tells_the_model_it_was_truncated() {
        for (limit, expected) in [
            (SnapshotLimit::Bytes, "larger than one mention may carry"),
            (
                SnapshotLimit::Files,
                "more files than one mention may carry",
            ),
            (SnapshotLimit::Binary, "not text"),
            (SnapshotLimit::Excluded, "version-control directories"),
            (SnapshotLimit::Unknown, "Some of the folder was left out"),
        ] {
            let folded = prompt_with_mentions("go", &[snapshot("src", "some text", limit)]);
            assert!(folded.contains(expected), "{limit:?}: {folded}");
        }
        let clean =
            prompt_with_mentions("go", &[snapshot("src", "some text", SnapshotLimit::None)]);
        assert!(!clean.contains("Truncated"), "{clean}");
        assert!(!clean.contains("left out"), "{clean}");
    }

    #[test]
    fn a_message_with_no_mentions_is_untouched() {
        assert_eq!(
            prompt_with_mentions("just a message", &[]),
            "just a message"
        );
    }

    #[test]
    fn a_mention_sent_alone_is_the_whole_prompt() {
        let folded = prompt_with_mentions("  ", &[snapshot("src", "text", SnapshotLimit::None)]);
        assert!(folded.starts_with("Mentioned \"@src\":"), "{folded}");
    }

    #[test]
    fn an_unreadable_snapshot_body_costs_the_context_and_never_the_message() {
        assert_eq!(mention_prompt("hello".into(), "not json".into()), "hello");
        assert_eq!(mention_prompt("hello".into(), "[]".into()), "hello");
    }

    #[test]
    fn the_shim_folds_what_the_function_folds() {
        let one = snapshot("src", "fn main() {}", SnapshotLimit::Bytes);
        let json = serde_json::to_string(&vec![one.clone()]).expect("serializes");
        assert_eq!(
            mention_prompt("go".into(), json),
            prompt_with_mentions("go", &[one])
        );
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MentionListing {
    pub names: Vec<String>,
    pub total: u32,
}

#[uniffi::export]
pub fn mention_local_candidates(root: String, prefix: String) -> MentionListing {
    let found = local_candidates(Path::new(&root), &prefix);
    MentionListing {
        names: found.names,
        total: found.total as u32,
    }
}

#[uniffi::export]
pub fn mention_name_matches(name: String, needle: String) -> bool {
    needle.is_empty() || crate::search::find_ignoring_case(&name, &needle).is_some()
}

#[uniffi::export]
pub fn mention_resolve_local(root: String, message_id: String, mention: String) -> String {
    match resolve_local(Path::new(&root), &message_id, &mention) {
        Ok(snapshot) => serde_json::to_string(&snapshot).unwrap_or_default(),
        Err(_) => String::new(),
    }
}

#[uniffi::export]
pub fn mention_limit_key(limit: String) -> String {
    match limit.as_str() {
        "none" => "",
        "bytes" => "snapshot_limit_bytes",
        "files" => "snapshot_limit_files",
        "binary" => "snapshot_limit_binary",
        "excluded" => "snapshot_limit_excluded",
        _ => "snapshot_limit_unknown",
    }
    .to_string()
}

#[cfg(test)]
mod limit_key_tests {
    use super::*;

    #[test]
    fn every_wire_value_maps_to_its_own_key() {
        assert_eq!(mention_limit_key("none".into()), "");
        let keys: Vec<String> = ["bytes", "files", "binary", "excluded"]
            .into_iter()
            .map(|wire| mention_limit_key(wire.into()))
            .collect();
        for key in &keys {
            assert!(key.starts_with("snapshot_limit_"), "{key}");
        }
        assert_eq!(
            keys.iter().collect::<std::collections::BTreeSet<_>>().len(),
            keys.len(),
            "one key per limit, so two limits cannot render the same sentence"
        );
    }

    #[test]
    fn a_key_is_never_prose() {
        for wire in ["bytes", "files", "binary", "excluded", "whatever"] {
            let key = mention_limit_key(wire.into());
            assert!(!key.contains(' '), "{key} reads as a sentence");
            assert_eq!(key, key.to_lowercase(), "{key}");
        }
    }

    #[test]
    fn an_unknown_wire_value_is_not_silence() {
        assert_eq!(
            mention_limit_key("from_a_newer_build".into()),
            "snapshot_limit_unknown"
        );
        assert_eq!(
            mention_limit_key("from_a_newer_build".into()),
            mention_limit_key("unknown".into())
        );
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReadFile {
    pub path: String,
    pub text: String,
    pub binary: bool,
}

#[uniffi::export]
pub fn mention_snapshot_from_files(
    message_id: String,
    mention: String,
    root: Option<String>,
    excluded_any: bool,
    files: Vec<ReadFile>,
) -> String {
    let candidates = files
        .into_iter()
        .map(|file| Candidate {
            path: file.path,
            text: file.text,
            binary: file.binary,
        })
        .collect();
    let written = snapshot(
        Resolution {
            message_id,
            mention,
            root,
            excluded_any,
        },
        candidates,
    );
    serde_json::to_string(&written).unwrap_or_default()
}

#[cfg(test)]
mod read_files_tests {
    use super::*;

    #[test]
    fn files_a_caller_read_go_through_the_same_budget() {
        let json = mention_snapshot_from_files(
            "m1".into(),
            "notes".into(),
            Some("/granted".into()),
            false,
            vec![
                ReadFile {
                    path: "a.txt".into(),
                    text: "first".into(),
                    binary: false,
                },
                ReadFile {
                    path: "b.bin".into(),
                    text: String::new(),
                    binary: true,
                },
            ],
        );
        let value: serde_json::Value = serde_json::from_str(&json).expect("json");
        assert_eq!(value["mention"], "notes");
        assert_eq!(value["root"], "/granted");
        assert_eq!(value["text"], "first");
        assert_eq!(value["files"].as_array().expect("files").len(), 1);
        assert_eq!(value["limit"], "binary");
    }

    #[test]
    fn a_mention_that_read_nothing_is_still_recorded() {
        let json =
            mention_snapshot_from_files("m1".into(), "empty".into(), None, false, Vec::new());
        let value: serde_json::Value = serde_json::from_str(&json).expect("json");
        assert_eq!(value["mention"], "empty");
        assert_eq!(value["text"], "");
        assert!(value["files"].as_array().expect("files").is_empty());
    }
}
