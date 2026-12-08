use whelk_core::diff::*;

#[test]
fn a_modified_file_carries_its_path_and_counts() {
    let raw = "diff --git a/src/main.rs b/src/main.rs\n\
               index 1111111..2222222 100644\n\
               --- a/src/main.rs\n\
               +++ b/src/main.rs\n\
               @@ -1,3 +1,4 @@\n\
                fn main() {\n\
               -    println!(\"old\");\n\
               +    println!(\"new\");\n\
               +    // and a comment\n\
                }\n";
    let files = parse_unified_diff(raw.to_string());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].file, "src/main.rs");
    assert_eq!(files[0].additions, 2);
    assert_eq!(files[0].deletions, 1);
    assert_eq!(files[0].status, "modified");
}

#[test]
fn an_added_file_resolves_its_path_from_the_new_side() {
    let raw = "diff --git a/new.txt b/new.txt\n\
               new file mode 100644\n\
               --- /dev/null\n\
               +++ b/new.txt\n\
               @@ -0,0 +1,2 @@\n\
               +one\n\
               +two\n";
    let files = parse_unified_diff(raw.to_string());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].file, "new.txt");
    assert_eq!(files[0].status, "added");
    assert_eq!(files[0].additions, 2);
    assert_eq!(files[0].deletions, 0);
}

#[test]
fn a_deleted_file_falls_back_to_the_old_side() {
    let raw = "diff --git a/gone.txt b/gone.txt\n\
               deleted file mode 100644\n\
               --- a/gone.txt\n\
               +++ /dev/null\n\
               @@ -1,2 +0,0 @@\n\
               -one\n\
               -two\n";
    let files = parse_unified_diff(raw.to_string());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].file, "gone.txt");
    assert_eq!(files[0].status, "deleted");
    assert_eq!(files[0].deletions, 2);
}

#[test]
fn several_files_split_at_each_boundary() {
    let raw = "diff --git a/one.txt b/one.txt\n\
               --- a/one.txt\n\
               +++ b/one.txt\n\
               @@ -1 +1 @@\n\
               -a\n\
               +b\n\
               diff --git a/two.txt b/two.txt\n\
               --- a/two.txt\n\
               +++ b/two.txt\n\
               @@ -1 +1 @@\n\
               -c\n\
               +d\n";
    let files = parse_unified_diff(raw.to_string());
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].file, "one.txt");
    assert_eq!(files[1].file, "two.txt");
    assert!(files[0].patch.starts_with("diff --git a/one.txt"));
    assert!(!files[0].patch.contains("two.txt"));
}

#[test]
fn a_hunkless_section_still_parses() {
    let raw = "diff --git a/notes.md b/notes.md\n+a line\n";
    let files = parse_unified_diff(raw.to_string());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].file, "notes.md");
    assert_eq!(files[0].additions, 1);
}

#[test]
fn hunk_body_lines_that_look_like_markers_are_counted_not_misread() {
    let raw = "diff --git a/doc.md b/doc.md\n\
               --- a/doc.md\n\
               +++ b/doc.md\n\
               @@ -1,2 +1,3 @@\n\
               +++ this is content, not a marker\n\
               --- this is also content\n\
                context\n";
    let files = parse_unified_diff(raw.to_string());
    assert_eq!(files.len(), 1);
    assert_eq!(
        files[0].file, "doc.md",
        "a hunk body line overwrote the path"
    );
    assert_eq!(files[0].additions, 1, "the `+++` body line was not counted");
    assert_eq!(files[0].deletions, 1, "the `---` body line was not counted");
}

#[test]
fn an_empty_diff_yields_no_files() {
    assert!(parse_unified_diff(String::new()).is_empty());
    assert!(parse_unified_diff("   \n  \n".to_string()).is_empty());
}

#[test]
fn a_trailing_tab_timestamp_is_trimmed() {
    let raw = "diff --git a/t.txt b/t.txt\n\
               --- a/t.txt\t2026-08-07 10:00:00.000000000 +0000\n\
               +++ b/t.txt\t2026-08-07 10:00:01.000000000 +0000\n\
               @@ -1 +1 @@\n\
               -a\n\
               +b\n";
    let files = parse_unified_diff(raw.to_string());
    assert_eq!(files[0].file, "t.txt");
}

#[test]
fn a_preamble_before_the_first_section_is_dropped() {
    let raw = "commit abc123\n\
               Author: somebody\n\
               diff --git a/x.txt b/x.txt\n\
               --- a/x.txt\n\
               +++ b/x.txt\n\
               @@ -1 +1 @@\n\
               +y\n";
    let files = parse_unified_diff(raw.to_string());
    assert_eq!(files.len(), 1);
    assert!(files[0].patch.starts_with("diff --git"));
}

#[test]
fn a_headerless_patch_colors_by_prefix() {
    let lines = classify_patch("  context\n+ added\n- removed".to_string());
    assert_eq!(lines[0].kind, PatchLineKind::Context);
    assert_eq!(lines[1].kind, PatchLineKind::Addition);
    assert_eq!(lines[2].kind, PatchLineKind::Deletion);
}

#[test]
fn git_style_keeps_pre_hunk_lines_as_headers() {
    let patch = "diff --git a/f b/f\n\
                 --- a/f\n\
                 +++ b/f\n\
                 @@ -1,2 +1,2 @@\n\
                 -old\n\
                 +new";
    let lines = classify_patch(patch.to_string());
    assert_eq!(lines[0].kind, PatchLineKind::Header);
    assert_eq!(
        lines[1].kind,
        PatchLineKind::Header,
        "`--- a/f` is a marker"
    );
    assert_eq!(
        lines[2].kind,
        PatchLineKind::Header,
        "`+++ b/f` is a marker"
    );
    assert_eq!(lines[3].kind, PatchLineKind::Header, "the hunk header");
    assert_eq!(lines[4].kind, PatchLineKind::Deletion);
    assert_eq!(lines[5].kind, PatchLineKind::Addition);
}

#[test]
fn content_that_looks_like_a_marker_inside_a_hunk_keeps_its_color() {
    let patch = "@@ -1,2 +1,2 @@\n\
                 --- a SQL comment being removed\n\
                 +++ a YAML fence being added";
    let lines = classify_patch(patch.to_string());
    assert_eq!(lines[1].kind, PatchLineKind::Deletion);
    assert_eq!(lines[2].kind, PatchLineKind::Addition);
}

#[test]
fn a_headerless_patch_containing_at_at_still_colors_by_prefix() {
    let lines = classify_patch("+ email@@example.com\n- old@@example.com".to_string());
    assert_eq!(lines[0].kind, PatchLineKind::Addition);
    assert_eq!(lines[1].kind, PatchLineKind::Deletion);
}

#[test]
fn a_no_newline_marker_is_meta() {
    let lines = classify_patch("@@ -1 +1 @@\n+a\n\\ No newline at end of file".to_string());
    assert_eq!(lines[2].kind, PatchLineKind::Meta);
}

#[test]
fn a_joined_path_list_is_not_a_diff() {
    assert!(!looks_like_diff("src/a.rs, src/b.rs, src/c.rs".to_string()));
    assert!(!looks_like_diff(String::new()));
    assert!(!looks_like_diff("just some prose".to_string()));

    assert!(looks_like_diff("+ added\n- removed".to_string()));
    assert!(looks_like_diff("@@ -1 +1 @@".to_string()));
}

#[test]
fn a_bare_sign_is_not_a_diff_line() {
    assert!(!looks_like_diff("+1\n-2".to_string()));
}

#[test]
fn split_hunks_gives_each_hunk_its_own_appliable_patch() {
    let raw = "diff --git a/src/main.rs b/src/main.rs\n\
               index 1111111..2222222 100644\n\
               --- a/src/main.rs\n\
               +++ b/src/main.rs\n\
               @@ -1,3 +1,3 @@\n\
                fn main() {\n\
               -    println!(\"old\");\n\
               +    println!(\"new\");\n\
                }\n\
               @@ -10,2 +10,3 @@\n\
                fn helper() {\n\
               +    let x = 1;\n\
                }\n";
    let hunks = split_hunks(raw.to_string());
    assert_eq!(hunks.len(), 2);

    assert_eq!(hunks[0].index, 0);
    assert!(hunks[0].header.starts_with("@@ -1,3 +1,3 @@"));
    assert_eq!(hunks[0].additions, 1);
    assert_eq!(hunks[0].deletions, 1);
    assert!(hunks[0].patch.starts_with("diff --git a/src/main.rs"));
    assert!(hunks[0].patch.contains("@@ -1,3 +1,3 @@"));
    assert!(
        !hunks[0].patch.contains("@@ -10,2 +10,3 @@"),
        "the first hunk's patch must not carry the second hunk"
    );
    assert!(
        hunks[0].patch.ends_with('\n'),
        "a patch ends with a newline"
    );

    assert_eq!(hunks[1].index, 1);
    assert_eq!(hunks[1].additions, 1);
    assert_eq!(hunks[1].deletions, 0);
    assert!(hunks[1].patch.starts_with("diff --git a/src/main.rs"));
    assert!(hunks[1].patch.contains("@@ -10,2 +10,3 @@"));
    assert!(!hunks[1].patch.contains("@@ -1,3 +1,3 @@"));
}

#[test]
fn split_hunks_keeps_a_no_newline_marker_in_the_patch() {
    let raw = "diff --git a/f b/f\n\
               --- a/f\n\
               +++ b/f\n\
               @@ -1 +1 @@\n\
               -a\n\
               +b\n\
               \\ No newline at end of file\n";
    let hunks = split_hunks(raw.to_string());
    assert_eq!(hunks.len(), 1);
    assert!(hunks[0].patch.contains("\\ No newline at end of file"));
    assert!(hunks[0].patch.ends_with('\n'));
}

#[test]
fn split_hunks_on_a_patch_with_no_hunk_is_empty() {
    assert!(split_hunks(String::new()).is_empty());
    assert!(split_hunks("diff --git a/f b/f\n".to_string()).is_empty());
}
