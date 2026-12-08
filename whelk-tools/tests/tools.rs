use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use whelk_tools::{
    execute, requires_permission, Bash, EditFile, Glob, Grep, ListDir, ReadFile, Tool, ToolError,
    WriteFile,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempWorkspace {
    path: PathBuf,
}

impl TempWorkspace {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("whelk-tools-{}-{}", std::process::id(), n));
        std::fs::create_dir_all(&path).unwrap();
        TempWorkspace { path }
    }

    fn write(&self, rel: &str, contents: &str) {
        let p = self.path.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, contents).unwrap();
    }

    fn mkdir(&self, rel: &str) {
        std::fs::create_dir_all(self.path.join(rel)).unwrap();
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn numbered(count: usize) -> String {
    (1..=count)
        .map(|n| format!("line {n} {}\n", "x".repeat(200)))
        .collect()
}

fn read(ws: &TempWorkspace, args: serde_json::Value) -> Result<String, ToolError> {
    ReadFile.execute(&args, ws.path())
}

#[test]
fn read_file_numbers_lines_and_reports_the_end() {
    let ws = TempWorkspace::new();
    ws.write("src/main.rs", "fn main() {}\n");
    let out = read(&ws, serde_json::json!({ "path": "src/main.rs" })).unwrap();
    assert_eq!(
        out,
        "     1\tfn main() {}\n[Lines 1-1 of 1 in src/main.rs. This is the end of the file.]"
    );
}

#[test]
fn read_file_missing_is_not_found() {
    let ws = TempWorkspace::new();
    let err = read(&ws, serde_json::json!({ "path": "nope.txt" })).unwrap_err();
    assert!(matches!(err, ToolError::NotFound(_)));
}

#[test]
fn read_file_reads_any_range_of_a_file_over_256_kb() {
    let ws = TempWorkspace::new();
    let content = numbered(5000);
    assert!(content.len() > 256 * 1024);
    ws.write("big.txt", &content);
    let out = read(
        &ws,
        serde_json::json!({ "path": "big.txt", "offset": 4990, "limit": 5 }),
    )
    .unwrap();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 6, "{out}");
    assert!(lines[0].starts_with("  4990\tline 4990 "), "{out}");
    assert!(lines[4].starts_with("  4994\tline 4994 "), "{out}");
    assert_eq!(
        lines[5],
        "[Lines 4990-4994 of 5000 in big.txt. Read the next range with offset 4995.]"
    );
}

#[test]
fn read_file_caps_the_default_window_and_names_the_next_offset() {
    let ws = TempWorkspace::new();
    ws.write("big.txt", &numbered(5000));
    let out = read(&ws, serde_json::json!({ "path": "big.txt" })).unwrap();
    assert!(out.len() <= 144 * 1024, "{}", out.len());
    let footer = out.lines().last().unwrap();
    assert!(footer.starts_with("[Lines 1-"), "{footer}");
    assert!(footer.contains("of 5000 in big.txt"), "{footer}");
    let next: usize = footer
        .rsplit("offset ")
        .next()
        .unwrap()
        .trim_end_matches(".]")
        .parse()
        .unwrap();
    let again = read(
        &ws,
        serde_json::json!({ "path": "big.txt", "offset": next }),
    )
    .unwrap();
    assert!(
        again.starts_with(&format!("{next:>6}\tline {next} ")),
        "{again}"
    );
}

#[test]
fn read_file_cuts_a_very_long_line() {
    let ws = TempWorkspace::new();
    ws.write("min.js", &"a".repeat(300 * 1024));
    let out = read(&ws, serde_json::json!({ "path": "min.js" })).unwrap();
    assert!(out.len() < 3000, "{}", out.len());
    assert!(out.contains("[line cut: 305200 more characters]"), "{out}");
}

#[test]
fn read_file_refuses_an_offset_past_the_end() {
    let ws = TempWorkspace::new();
    ws.write("a.txt", "one\ntwo\n");
    let err = read(&ws, serde_json::json!({ "path": "a.txt", "offset": 3 })).unwrap_err();
    assert!(err.to_string().contains("which has 2 lines"), "{err}");
}

#[test]
fn read_file_refuses_binary() {
    let ws = TempWorkspace::new();
    std::fs::write(ws.path().join("b.bin"), [0xff, 0xfe, 0x00, b'\n']).unwrap();
    let err = read(&ws, serde_json::json!({ "path": "b.bin" })).unwrap_err();
    assert!(err.to_string().contains("not UTF-8"), "{err}");
}

#[test]
fn list_dir_marks_directories() {
    let ws = TempWorkspace::new();
    ws.write("a.txt", "");
    ws.write("z.txt", "");
    ws.mkdir("sub");
    let out = ListDir.execute(&serde_json::json!({}), ws.path()).unwrap();
    assert_eq!(out, "a.txt\nsub/\nz.txt");
}

fn grep(ws: &TempWorkspace, args: serde_json::Value) -> String {
    Grep.execute(&args, ws.path()).unwrap()
}

#[test]
fn grep_finds_matches_and_skips_dotdirs() {
    let ws = TempWorkspace::new();
    ws.write("src/a.rs", "let token = 1;\nlet other = 2;\n");
    ws.write("src/b.rs", "// no match here\n");
    ws.write(".git/config", "token = should-be-skipped\n");
    let out = grep(&ws, serde_json::json!({ "query": "token" }));
    assert_eq!(out, "src/a.rs:1: let token = 1;");
}

#[test]
fn grep_matches_a_regex() {
    let ws = TempWorkspace::new();
    ws.write(
        "a.rs",
        "fn alpha() {}\nlet beta = 1;\npub fn gamma(x: u8) {}\n",
    );
    let out = grep(&ws, serde_json::json!({ "query": r"^\s*(pub )?fn \w+\(" }));
    assert_eq!(out, "a.rs:1: fn alpha() {}\na.rs:3: pub fn gamma(x: u8) {}");
    let out = grep(
        &ws,
        serde_json::json!({ "query": "BETA", "case_insensitive": true }),
    );
    assert_eq!(out, "a.rs:2: let beta = 1;");
}

#[test]
fn grep_refuses_an_invalid_regex() {
    let ws = TempWorkspace::new();
    let err = Grep
        .execute(&serde_json::json!({ "query": "foo(" }), ws.path())
        .unwrap_err();
    assert!(
        err.to_string().contains("not a valid regular expression"),
        "{err}"
    );
}

#[test]
fn grep_honors_gitignore_and_skips_target_in_files_over_256_kb() {
    let ws = TempWorkspace::new();
    let mut big = numbered(3000);
    big.push_str("needle_here\n");
    assert!(big.len() > 256 * 1024);
    ws.write(".gitignore", "target/\nignored.txt\n");
    ws.write("src/big.rs", &big);
    ws.write("ignored.txt", "needle_here\n");
    ws.write("target/debug/out.rs", "needle_here\n");
    ws.write(
        "cache/CACHEDIR.TAG",
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    );
    ws.write("cache/x.rs", "needle_here\n");
    let out = grep(&ws, serde_json::json!({ "query": "needle_\\w+" }));
    assert_eq!(out, "src/big.rs:3001: needle_here");
}

#[test]
fn grep_honors_a_nested_gitignore_when_given_a_subdirectory() {
    let ws = TempWorkspace::new();
    ws.write(".gitignore", "gen/\n");
    ws.write("crate/gen/a.rs", "hit\n");
    ws.write("crate/src/a.rs", "hit\n");
    let out = grep(&ws, serde_json::json!({ "query": "hit", "path": "crate" }));
    assert_eq!(out, "crate/src/a.rs:1: hit");
}

#[test]
fn grep_filters_by_glob_and_type() {
    let ws = TempWorkspace::new();
    ws.write("a.rs", "hit\n");
    ws.write("b.swift", "hit\n");
    ws.write("docs/c.md", "hit\n");
    let out = grep(
        &ws,
        serde_json::json!({ "query": "hit", "glob": "*.swift" }),
    );
    assert_eq!(out, "b.swift:1: hit");
    let out = grep(&ws, serde_json::json!({ "query": "hit", "type": "rust" }));
    assert_eq!(out, "a.rs:1: hit");
    let out = grep(
        &ws,
        serde_json::json!({ "query": "hit", "glob": "docs/*.md" }),
    );
    assert_eq!(out, "docs/c.md:1: hit");
    let err = Grep
        .execute(
            &serde_json::json!({ "query": "hit", "type": "nope" }),
            ws.path(),
        )
        .unwrap_err();
    assert!(err.to_string().contains("not a known file type"), "{err}");
}

#[test]
fn grep_reports_no_matches() {
    let ws = TempWorkspace::new();
    ws.write("a.rs", "nothing interesting\n");
    let out = grep(&ws, serde_json::json!({ "query": "zzz" }));
    assert!(out.starts_with("No matches"), "got: {out}");
}

#[test]
fn grep_caps_matches_and_counts_the_rest() {
    let ws = TempWorkspace::new();
    ws.write("a.txt", "hit\nhit\n");
    let out = grep(&ws, serde_json::json!({ "query": "hit", "max_results": 2 }));
    assert!(!out.contains("not shown"), "exactly the cap: {out}");

    ws.write("b.txt", "hit\nhit\nhit\n");
    let out = grep(&ws, serde_json::json!({ "query": "hit", "max_results": 2 }));
    assert_eq!(out.lines().filter(|l| l.ends_with(": hit")).count(), 2);
    assert!(out.contains("[3 more matches not shown."), "{out}");
}

#[test]
fn grep_skips_binary_files() {
    let ws = TempWorkspace::new();
    std::fs::write(ws.path().join("blob.bin"), b"hit\0\x01\x02").unwrap();
    ws.write("a.txt", "hit\n");
    let out = grep(&ws, serde_json::json!({ "query": "hit" }));
    assert_eq!(out, "a.txt:1: hit");
}

#[cfg(unix)]
#[test]
fn grep_and_glob_do_not_follow_a_symlink_out_of_the_workspace() {
    let ws = TempWorkspace::new();
    let outside = TempWorkspace::new();
    outside.write("secret.txt", "hit\n");
    std::os::unix::fs::symlink(outside.path(), ws.path().join("link")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("secret.txt"), ws.path().join("s.txt")).unwrap();
    ws.write("a.txt", "hit\n");
    assert_eq!(
        grep(&ws, serde_json::json!({ "query": "hit" })),
        "a.txt:1: hit"
    );
    let out = Glob
        .execute(&serde_json::json!({ "pattern": "*.txt" }), ws.path())
        .unwrap();
    assert_eq!(out, "a.txt");
}

#[test]
fn grep_missing_path_is_not_found() {
    let ws = TempWorkspace::new();
    let err = Grep
        .execute(
            &serde_json::json!({ "query": "x", "path": "no/such/dir" }),
            ws.path(),
        )
        .unwrap_err();
    assert!(matches!(err, ToolError::NotFound(_)), "got: {err:?}");
}

#[test]
fn glob_lists_matching_files_and_honors_gitignore() {
    let ws = TempWorkspace::new();
    ws.write(".gitignore", "target/\n");
    ws.write("Cargo.toml", "");
    ws.write("a/Cargo.toml", "");
    ws.write("a/src/lib.rs", "");
    ws.write("target/Cargo.toml", "");
    let out = Glob
        .execute(&serde_json::json!({ "pattern": "Cargo.toml" }), ws.path())
        .unwrap();
    assert_eq!(out, "Cargo.toml\na/Cargo.toml");
    let out = Glob
        .execute(
            &serde_json::json!({ "pattern": "**/*.rs", "path": "a" }),
            ws.path(),
        )
        .unwrap();
    assert_eq!(out, "a/src/lib.rs");
    let out = Glob
        .execute(&serde_json::json!({ "pattern": "*.swift" }), ws.path())
        .unwrap();
    assert!(out.starts_with("No files match"), "{out}");
}

#[test]
fn path_jail_blocks_dotdot_and_absolute() {
    let ws = TempWorkspace::new();
    ws.write("inside.txt", "ok");

    for escape in ["../secret", "../../etc/passwd", "sub/../../out"] {
        let err = ReadFile
            .execute(&serde_json::json!({ "path": escape }), ws.path())
            .unwrap_err();
        assert!(
            matches!(err, ToolError::OutsideWorkspace(_)),
            "{escape} should be blocked, got {err:?}"
        );
    }
    let err = ReadFile
        .execute(&serde_json::json!({ "path": "/etc/passwd" }), ws.path())
        .unwrap_err();
    assert!(matches!(err, ToolError::OutsideWorkspace(_)));
}

#[cfg(unix)]
#[test]
fn path_jail_blocks_symlink_escape() {
    let ws = TempWorkspace::new();
    let outside = ws.path().parent().unwrap().join(format!(
        "whelk-outside-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&outside, "secret").unwrap();
    std::os::unix::fs::symlink(&outside, ws.path().join("link")).unwrap();

    let err = ReadFile
        .execute(&serde_json::json!({ "path": "link" }), ws.path())
        .unwrap_err();
    let _ = std::fs::remove_file(&outside);
    assert!(
        matches!(err, ToolError::OutsideWorkspace(_)),
        "a symlink pointing outside the workspace must be blocked, got {err:?}"
    );
}

#[test]
fn write_file_refuses_a_dangling_symlink() {
    // The hole the existing-target test left open: a link whose target does
    // not exist yet. `resolve_within` used to hand back the lexical path, the
    // preview read NotFound as an empty file and said "Create", and the write
    // followed the link out of the workspace.
    let ws = TempWorkspace::new();
    let outside = ws.path().parent().unwrap().join(format!(
        "whelk-escaped-{}-{}.txt",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_file(&outside);
    std::os::unix::fs::symlink(&outside, ws.path().join("evil")).unwrap();

    let args = serde_json::json!({ "path": "evil", "content": "pwned" });
    let preview = WriteFile.preview(&args, ws.path());
    let err = WriteFile.execute(&args, ws.path()).unwrap_err();
    let escaped = outside.exists();
    let _ = std::fs::remove_file(&outside);
    assert!(
        matches!(err, ToolError::OutsideWorkspace(_)),
        "a dangling symlink must be refused as outside, got {err:?}"
    );
    assert!(
        !escaped,
        "the write must not land where the dangling link points"
    );
    assert!(
        preview.is_none(),
        "no preview may describe a write the jail refuses, got {preview:?}"
    );

    let err = ReadFile
        .execute(&serde_json::json!({ "path": "evil" }), ws.path())
        .unwrap_err();
    assert!(matches!(err, ToolError::OutsideWorkspace(_)), "got {err:?}");
}

#[test]
fn write_file_creates_nested_and_overwrites() {
    let ws = TempWorkspace::new();
    let out = WriteFile
        .execute(
            &serde_json::json!({ "path": "src/new.rs", "content": "fn a() {}\n" }),
            ws.path(),
        )
        .unwrap();
    assert!(out.contains("Wrote"));
    assert_eq!(
        std::fs::read_to_string(ws.path().join("src/new.rs")).unwrap(),
        "fn a() {}\n"
    );
    WriteFile
        .execute(
            &serde_json::json!({ "path": "src/new.rs", "content": "fn b() {}\n" }),
            ws.path(),
        )
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(ws.path().join("src/new.rs")).unwrap(),
        "fn b() {}\n"
    );
}

#[test]
fn write_file_blocked_outside_workspace() {
    let ws = TempWorkspace::new();
    let err = WriteFile
        .execute(
            &serde_json::json!({ "path": "../escape.txt", "content": "x" }),
            ws.path(),
        )
        .unwrap_err();
    assert!(matches!(err, ToolError::OutsideWorkspace(_)));
}

#[cfg(unix)]
#[test]
fn write_through_a_symlinked_parent_is_blocked() {
    let ws = TempWorkspace::new();
    let outside = ws.path().parent().unwrap().join(format!(
        "whelk-out-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, ws.path().join("link")).unwrap();
    let err = WriteFile
        .execute(
            &serde_json::json!({ "path": "link/evil.txt", "content": "x" }),
            ws.path(),
        )
        .unwrap_err();
    let _ = std::fs::remove_dir_all(&outside);
    assert!(
        matches!(err, ToolError::OutsideWorkspace(_)),
        "write through a symlinked parent must be blocked, got {err:?}"
    );
}

#[test]
fn edit_file_replaces_unique_match() {
    let ws = TempWorkspace::new();
    ws.write("a.txt", "let x = 1;\nlet y = 2;\n");
    EditFile
        .execute(
            &serde_json::json!({ "path": "a.txt", "old_string": "x = 1", "new_string": "x = 42" }),
            ws.path(),
        )
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(ws.path().join("a.txt")).unwrap(),
        "let x = 42;\nlet y = 2;\n"
    );
}

#[test]
fn edit_file_rejects_missing_and_ambiguous() {
    let ws = TempWorkspace::new();
    ws.write("a.txt", "dup\ndup\n");
    let miss = EditFile
        .execute(
            &serde_json::json!({ "path": "a.txt", "old_string": "zzz", "new_string": "q" }),
            ws.path(),
        )
        .unwrap_err();
    assert!(matches!(miss, ToolError::InvalidArguments(_)));
    let ambiguous = EditFile
        .execute(
            &serde_json::json!({ "path": "a.txt", "old_string": "dup", "new_string": "q" }),
            ws.path(),
        )
        .unwrap_err();
    assert!(matches!(ambiguous, ToolError::InvalidArguments(_)));
    let no_file = EditFile
        .execute(
            &serde_json::json!({ "path": "nope.txt", "old_string": "a", "new_string": "b" }),
            ws.path(),
        )
        .unwrap_err();
    assert!(matches!(no_file, ToolError::NotFound(_)));
}

#[test]
fn edit_file_replaces_every_occurrence_when_asked() {
    let ws = TempWorkspace::new();
    ws.write("a.txt", "dup\ndup\n");
    EditFile
        .execute(
            &serde_json::json!({ "path": "a.txt", "old_string": "dup", "new_string": "one", "replace_all": true }),
            ws.path(),
        )
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(ws.path().join("a.txt")).unwrap(),
        "one\none\n"
    );
}

#[test]
fn edit_file_applies_several_edits_in_order() {
    let ws = TempWorkspace::new();
    ws.write("a.txt", "alpha\nbeta\nbeta\n");
    EditFile
        .execute(
            &serde_json::json!({ "path": "a.txt", "edits": [
                { "old_string": "alpha", "new_string": "first" },
                { "old_string": "beta", "new_string": "b", "replace_all": true },
                { "old_string": "first", "new_string": "head" }
            ] }),
            ws.path(),
        )
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(ws.path().join("a.txt")).unwrap(),
        "head\nb\nb\n"
    );
}

#[test]
fn edit_file_changes_nothing_when_one_edit_fails() {
    let ws = TempWorkspace::new();
    ws.write("a.txt", "alpha\nbeta\n");
    let err = EditFile
        .execute(
            &serde_json::json!({ "path": "a.txt", "edits": [
                { "old_string": "alpha", "new_string": "first" },
                { "old_string": "absent", "new_string": "x" }
            ] }),
            ws.path(),
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("edit 2 old_string was not found"),
        "{err}"
    );
    assert_eq!(
        std::fs::read_to_string(ws.path().join("a.txt")).unwrap(),
        "alpha\nbeta\n"
    );
}

#[test]
fn edit_file_refuses_both_shapes_or_neither() {
    let ws = TempWorkspace::new();
    ws.write("a.txt", "alpha\n");
    for args in [
        serde_json::json!({ "path": "a.txt" }),
        serde_json::json!({ "path": "a.txt", "edits": [] }),
        serde_json::json!({ "path": "a.txt", "old_string": "alpha", "new_string": "b",
            "edits": [{ "old_string": "alpha", "new_string": "c" }] }),
    ] {
        let err = EditFile.execute(&args, ws.path()).unwrap_err();
        assert!(
            matches!(err, ToolError::InvalidArguments(_)),
            "{args}: {err:?}"
        );
    }
}

#[test]
fn bash_runs_in_the_workspace_and_reports_the_result() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let out = Bash
        .execute(
            &serde_json::json!({ "command": "echo hi && pwd" }),
            ws.path(),
        )
        .unwrap();
    assert!(out.contains("Exit code: 0"), "got: {out}");
    assert!(out.contains("hi"), "stdout should be captured: {out}");
}

#[test]
fn bash_surfaces_a_nonzero_exit_without_erroring() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let out = Bash
        .execute(&serde_json::json!({ "command": "exit 3" }), ws.path())
        .unwrap();
    assert!(out.contains("Exit code: 3"), "got: {out}");
}

#[test]
fn bash_writes_stay_inside_the_workspace() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    Bash.execute(
        &serde_json::json!({ "command": "echo inside > note.txt" }),
        ws.path(),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(ws.path().join("note.txt")).unwrap(),
        "inside\n"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_session_egress_reaches_the_command_tools_and_the_default_stays_denied() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let args = serde_json::json!({ "command": "echo \"proxy=${HTTPS_PROXY:-none}\"" });
    let proxied = whelk_tools::execute_with("bash", &args, ws.path(), proxied_limits()).unwrap();
    assert!(proxied.contains("proxy=http://127.0.0.1:5555"), "{proxied}");
    let denied = execute("bash", &args, ws.path()).unwrap();
    assert!(denied.contains("proxy=none"), "{denied}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_session_egress_is_held_when_the_kernel_can_and_refused_when_it_cannot() {
    let ws = TempWorkspace::new();
    let args = serde_json::json!({ "command": "echo ran" });
    let result = whelk_tools::execute_with("bash", &args, ws.path(), proxied_limits());
    if whelk_sandbox::named_host_egress_supported() {
        let ran = result.unwrap();
        assert!(ran.contains("Exit code: 0"), "{ran}");
        assert!(ran.contains("ran"), "{ran}");
    } else {
        let refused = result.unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("too old for the seccomp notification listener"),
            "{refused}"
        );
    }
}

#[test]
fn bash_requires_a_command_argument() {
    let ws = TempWorkspace::new();
    let err = Bash.execute(&serde_json::json!({}), ws.path()).unwrap_err();
    assert!(matches!(err, ToolError::InvalidArguments(_)), "got {err:?}");
}

#[test]
fn dispatch_by_name_and_unknown_tool() {
    let ws = TempWorkspace::new();
    ws.write("f.txt", "hi");
    let out = execute(
        "read_file",
        &serde_json::json!({ "path": "f.txt" }),
        ws.path(),
    )
    .unwrap();
    assert!(out.starts_with("     1\thi\n"), "{out}");

    let err = execute("frobnicate", &serde_json::json!({}), ws.path()).unwrap_err();
    assert!(matches!(err, ToolError::InvalidArguments(_)));
}

#[test]
fn exactly_the_mutating_tools_are_gated() {
    let gated = [
        "write_file",
        "edit_file",
        "bash",
        "run_code",
        "run_tests",
        "run_build",
        "job_start",
    ];
    let free = [
        "read_file",
        "list_dir",
        "grep",
        "glob",
        "job_output",
        "job_wait",
        "job_stop",
        "list_capabilities",
    ];

    for name in gated {
        assert!(
            requires_permission(name),
            "{name} mutates and must be gated"
        );
    }
    for name in free {
        assert!(
            !requires_permission(name),
            "{name} only reads and must not ask for approval"
        );
    }

    assert!(!requires_permission("bogus"));

    let known: usize = gated.len() + free.len();
    assert_eq!(
        whelk_tools::all_tools().len(),
        known,
        "a tool was added; decide whether it is gated and put it in this test"
    );
}

fn proxied_limits() -> whelk_tools::Limits {
    whelk_tools::Limits {
        egress: whelk_sandbox::Egress::Proxy(5555),
        ..whelk_tools::Limits::default()
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_workspace_script_runs_only_when_the_session_allows_it() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let script = ws.path().join("check.sh");
    std::fs::write(&script, "#!/bin/sh\necho script-ran\n").unwrap();
    let mut perms = std::fs::metadata(&script).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o755);
    std::fs::set_permissions(&script, perms).unwrap();
    let args = serde_json::json!({ "command": "./check.sh" });

    let denied = execute("bash", &args, ws.path()).unwrap();
    let allowed = whelk_tools::execute_with(
        "bash",
        &args,
        ws.path(),
        whelk_tools::Limits {
            workspace_scripts: true,
            ..whelk_tools::Limits::default()
        },
    )
    .unwrap();

    assert!(!denied.contains("script-ran"), "{denied}");
    assert!(allowed.contains("script-ran"), "{allowed}");
}

#[cfg(target_os = "macos")]
#[test]
fn a_rust_workspace_finds_cargo_on_the_path_of_bash() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    if whelk_sandbox::which_on_env_path("cargo").is_none() {
        return;
    }
    let ws = TempWorkspace::new();
    std::fs::create_dir_all(ws.path().join("crate")).unwrap();
    std::fs::write(
        ws.path().join("crate/Cargo.toml"),
        "[package]\nname = \"x\"\n",
    )
    .unwrap();
    let args = serde_json::json!({ "command": "cargo --version" });

    let ran = execute("bash", &args, ws.path()).unwrap();

    assert!(ran.contains("Exit code: 0"), "{ran}");
    assert!(ran.contains("cargo "), "{ran}");
}

#[test]
fn a_commit_carries_the_operator_identity() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let args = serde_json::json!({ "command": "echo \"name=${GIT_AUTHOR_NAME:-none}\"" });

    let ran = execute("bash", &args, ws.path()).unwrap();

    let expected = whelk_sandbox::operator_git_identity()
        .into_iter()
        .find(|(key, _)| key == "GIT_AUTHOR_NAME")
        .map_or("none".to_string(), |(_, name)| name);
    assert!(ran.contains(&format!("name={expected}")), "{ran}");
}

#[test]
fn a_run_outside_the_workspace_is_refused() {
    let ws = TempWorkspace::new();
    std::fs::write(ws.path().join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();

    let refused =
        execute("run_tests", &serde_json::json!({ "dir": "../" }), ws.path()).unwrap_err();

    assert!(
        matches!(refused, whelk_tools::ToolError::OutsideWorkspace(_)),
        "{refused}"
    );
}

#[test]
fn a_timeout_is_held_to_the_ceiling() {
    let limits = whelk_tools::Limits {
        max_timeout_secs: 60,
        ..whelk_tools::Limits::default()
    };
    assert_eq!(limits.timeout_secs(None, 30), 30);
    assert_eq!(limits.timeout_secs(Some(7200), 30), 60);
    assert_eq!(limits.timeout_secs(Some(0), 30), 1);
}

#[cfg(unix)]
fn job_id(started: &str) -> String {
    started
        .split_whitespace()
        .nth(1)
        .unwrap()
        .trim_end_matches(':')
        .to_string()
}

#[cfg(unix)]
#[test]
fn a_background_job_runs_to_its_end_and_reports_its_output() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let started = execute(
        "job_start",
        &serde_json::json!({ "command": "echo first; sleep 1; echo second" }),
        ws.path(),
    )
    .unwrap();
    let id = job_id(&started);

    let waited = execute(
        "job_wait",
        &serde_json::json!({ "id": id, "timeout_secs": 20 }),
        ws.path(),
    )
    .unwrap();

    assert!(waited.contains("exited with code 0"), "{waited}");
    assert!(
        waited.contains("first") && waited.contains("second"),
        "{waited}"
    );
    let offset: u64 = waited
        .rsplit("next offset: ")
        .next()
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let again = execute(
        "job_output",
        &serde_json::json!({ "id": id, "since": offset }),
        ws.path(),
    )
    .unwrap();
    assert!(again.contains("(no new output)"), "{again}");
}

#[cfg(unix)]
#[test]
fn a_background_job_stops_on_request_and_at_its_time_limit() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let long = job_id(
        &execute(
            "job_start",
            &serde_json::json!({ "command": "sleep 30" }),
            ws.path(),
        )
        .unwrap(),
    );
    let stopped = execute("job_stop", &serde_json::json!({ "id": long }), ws.path()).unwrap();
    assert!(stopped.contains("stopped on request"), "{stopped}");

    let limited = job_id(
        &execute(
            "job_start",
            &serde_json::json!({ "command": "sleep 30", "timeout_secs": 1 }),
            ws.path(),
        )
        .unwrap(),
    );
    let waited = execute(
        "job_wait",
        &serde_json::json!({ "id": limited, "timeout_secs": 10 }),
        ws.path(),
    )
    .unwrap();
    assert!(waited.contains("stopped after 1s"), "{waited}");
}

#[cfg(unix)]
#[test]
fn a_job_belongs_to_its_workspace() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let other = TempWorkspace::new();
    let id = job_id(
        &execute(
            "job_start",
            &serde_json::json!({ "command": "sleep 5" }),
            ws.path(),
        )
        .unwrap(),
    );

    let refused =
        execute("job_output", &serde_json::json!({ "id": id }), other.path()).unwrap_err();

    assert!(
        matches!(refused, whelk_tools::ToolError::NotFound(_)),
        "{refused}"
    );
    whelk_tools::jobs::stop_all(ws.path());
    let gone = execute("job_output", &serde_json::json!({ "id": id }), ws.path()).unwrap_err();
    assert!(
        matches!(gone, whelk_tools::ToolError::NotFound(_)),
        "{gone}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn loopback_opens_only_when_the_session_allows_it() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let probe = "python3 -c 'import socket\ns=socket.socket();s.bind((\"127.0.0.1\",0));s.listen(1)\nc=socket.create_connection(s.getsockname(),2);print(\"loopback-ok\")' 2>&1; python3 -c 'import socket\nsocket.create_connection((\"1.1.1.1\",80),2);print(\"internet-reached\")' 2>&1 | tail -1";
    let args = serde_json::json!({ "command": probe });

    let denied = execute("bash", &args, ws.path()).unwrap();
    let allowed = whelk_tools::execute_with(
        "bash",
        &args,
        ws.path(),
        whelk_tools::Limits {
            local_network: true,
            ..whelk_tools::Limits::default()
        },
    )
    .unwrap();

    assert!(!denied.contains("loopback-ok"), "{denied}");
    assert!(allowed.contains("loopback-ok"), "{allowed}");
    assert!(!allowed.contains("internet-reached"), "{allowed}");
}

#[cfg(unix)]
fn pid_alive(pid: &str) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", pid])
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(unix)]
#[test]
fn a_job_past_its_limit_stops_with_no_tool_call() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let id = job_id(
        &execute(
            "job_start",
            &serde_json::json!({ "command": "echo $$ > job.pid; exec sleep 60", "timeout_secs": 1 }),
            ws.path(),
        )
        .unwrap(),
    );
    let started = std::time::Instant::now();
    let pid = loop {
        if let Ok(text) = std::fs::read_to_string(ws.path().join("job.pid")) {
            if !text.trim().is_empty() {
                break text.trim().to_string();
            }
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        std::thread::sleep(std::time::Duration::from_millis(50));
    };

    while pid_alive(&pid) && started.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    assert!(!pid_alive(&pid), "the job ran past its limit");
    let status = execute("job_output", &serde_json::json!({ "id": id }), ws.path()).unwrap();
    assert!(status.contains("stopped after 1s"), "{status}");
}

#[cfg(unix)]
#[test]
fn a_job_that_writes_too_much_output_is_stopped() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let id = job_id(
        &execute(
            "job_start",
            &serde_json::json!({ "command": "head -c 300000000 /dev/zero; sleep 60" }),
            ws.path(),
        )
        .unwrap(),
    );

    let waited = execute(
        "job_wait",
        &serde_json::json!({ "id": id, "timeout_secs": 30 }),
        ws.path(),
    )
    .unwrap();

    assert!(waited.contains("MiB of output"), "{waited}");
}

#[cfg(unix)]
fn wait_for_pid(ws: &TempWorkspace, file: &str) -> String {
    let started = std::time::Instant::now();
    loop {
        if let Ok(text) = std::fs::read_to_string(ws.path().join(file)) {
            if !text.trim().is_empty() {
                return text.trim().to_string();
            }
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[cfg(unix)]
#[test]
fn a_background_child_dies_with_its_job_after_the_leader_exits() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let id = job_id(
        &execute(
            "job_start",
            &serde_json::json!({ "command": "sleep 300 & echo $! > child.pid" }),
            ws.path(),
        )
        .unwrap(),
    );
    let child = wait_for_pid(&ws, "child.pid");
    let waited = execute(
        "job_wait",
        &serde_json::json!({ "id": id, "timeout_secs": 10 }),
        ws.path(),
    )
    .unwrap();
    assert!(waited.contains("exited with code 0"), "{waited}");
    assert!(waited.contains("still run"), "{waited}");
    assert!(pid_alive(&child));

    whelk_tools::jobs::stop_all(ws.path());

    let stopped = std::time::Instant::now();
    while pid_alive(&child) && stopped.elapsed() < std::time::Duration::from_secs(5) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(!pid_alive(&child), "the background child outlived its job");
}

#[cfg(unix)]
#[test]
fn a_background_child_is_held_to_the_job_limit() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    execute(
        "job_start",
        &serde_json::json!({ "command": "sleep 300 & echo $! > child.pid", "timeout_secs": 2 }),
        ws.path(),
    )
    .unwrap();
    let child = wait_for_pid(&ws, "child.pid");

    let started = std::time::Instant::now();
    while pid_alive(&child) && started.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    assert!(
        !pid_alive(&child),
        "the background child ran past the job limit"
    );
    whelk_tools::jobs::stop_all(ws.path());
}

#[cfg(unix)]
#[test]
fn old_finished_jobs_are_reclaimed() {
    if whelk_tools::sandbox_skip_when_nested() {
        return;
    }
    let ws = TempWorkspace::new();
    let mut ids = Vec::new();
    for n in 0..10 {
        let id = job_id(
            &execute(
                "job_start",
                &serde_json::json!({ "command": format!("echo {n}") }),
                ws.path(),
            )
            .unwrap(),
        );
        execute(
            "job_wait",
            &serde_json::json!({ "id": id, "timeout_secs": 10 }),
            ws.path(),
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        ids.push(id);
    }

    let first = execute(
        "job_output",
        &serde_json::json!({ "id": ids[0] }),
        ws.path(),
    );
    let last = execute(
        "job_output",
        &serde_json::json!({ "id": ids[9] }),
        ws.path(),
    );

    assert!(
        matches!(first, Err(whelk_tools::ToolError::NotFound(_))),
        "{first:?}"
    );
    assert!(last.unwrap().contains("exited with code 0"));
    whelk_tools::jobs::stop_all(ws.path());
}
