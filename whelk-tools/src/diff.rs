const CONTEXT: usize = 2;

pub(crate) const MAX_DIFF_BYTES: usize = 256 * 1024;
pub(crate) const MAX_DIFF_LINES: usize = 5_000;

pub(crate) fn too_large_to_diff(a: &str, b: &str) -> bool {
    a.len() > MAX_DIFF_BYTES
        || b.len() > MAX_DIFF_BYTES
        || a.lines().count() > MAX_DIFF_LINES
        || b.lines().count() > MAX_DIFF_LINES
}

pub(crate) fn file_too_large_to_diff(path: &std::path::Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() as usize > MAX_DIFF_BYTES)
}

pub fn unified_diff(old: &str, new: &str) -> String {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let ops = lcs_ops(&a, &b);
    if ops.iter().all(|o| matches!(o, Op::Keep(_))) {
        return String::new();
    }

    let n = ops.len();
    let mut show = vec![false; n];
    for (i, op) in ops.iter().enumerate() {
        if !matches!(op, Op::Keep(_)) {
            let lo = i.saturating_sub(CONTEXT);
            let hi = (i + CONTEXT + 1).min(n);
            show.iter_mut().take(hi).skip(lo).for_each(|s| *s = true);
        }
    }

    let mut out = String::new();
    let mut elided = false;
    for (i, op) in ops.iter().enumerate() {
        match op {
            Op::Keep(line) => {
                if show[i] {
                    out.push_str(&format!("  {line}\n"));
                    elided = false;
                } else if !elided {
                    out.push_str("  …\n");
                    elided = true;
                }
            }
            Op::Del(line) => out.push_str(&format!("- {line}\n")),
            Op::Add(line) => out.push_str(&format!("+ {line}\n")),
        }
    }
    out.trim_end().to_string()
}

const PATCH_CONTEXT: usize = 3;
pub const MAX_PATCH_BYTES: usize = 64 * 1024;
const MAX_PATCH_CELLS: usize = 4_000_000;

pub fn unified_patch(old: &str, new: &str) -> Option<String> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let ops = trimmed_ops(&a, &b)?;
    let n = ops.len();
    let mut old_at = Vec::with_capacity(n + 1);
    let mut new_at = Vec::with_capacity(n + 1);
    let (mut o, mut w) = (0usize, 0usize);
    for op in &ops {
        old_at.push(o);
        new_at.push(w);
        match op {
            Op::Keep(_) => (o, w) = (o + 1, w + 1),
            Op::Del(_) => o += 1,
            Op::Add(_) => w += 1,
        }
    }

    let mut hunks: Vec<(usize, usize)> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        if matches!(op, Op::Keep(_)) {
            continue;
        }
        let lo = i.saturating_sub(PATCH_CONTEXT);
        let hi = (i + PATCH_CONTEXT + 1).min(n);
        match hunks.last_mut() {
            Some((_, end)) if lo <= *end => *end = (*end).max(hi),
            _ => hunks.push((lo, hi)),
        }
    }

    let mut out = String::new();
    for (lo, hi) in hunks {
        let slice = &ops[lo..hi];
        let old_len = slice.iter().filter(|op| !matches!(op, Op::Add(_))).count();
        let new_len = slice.iter().filter(|op| !matches!(op, Op::Del(_))).count();
        out.push_str(&format!(
            "@@ -{} +{} @@\n",
            hunk_range(old_at[lo], old_len),
            hunk_range(new_at[lo], new_len)
        ));
        for op in slice {
            match op {
                Op::Keep(line) => out.push_str(&format!(" {line}\n")),
                Op::Del(line) => out.push_str(&format!("-{line}\n")),
                Op::Add(line) => out.push_str(&format!("+{line}\n")),
            }
        }
    }
    Some(bounded_patch(out.trim_end_matches('\n')))
}

fn trimmed_ops<'a>(a: &[&'a str], b: &[&'a str]) -> Option<Vec<Op<'a>>> {
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let middle_a = &a[prefix..a.len() - suffix];
    let middle_b = &b[prefix..b.len() - suffix];
    if (middle_a.len() + 1).saturating_mul(middle_b.len() + 1) > MAX_PATCH_CELLS {
        return None;
    }
    let mut ops: Vec<Op<'a>> = a[..prefix].iter().map(|l| Op::Keep(l)).collect();
    ops.extend(lcs_ops(middle_a, middle_b));
    ops.extend(a[a.len() - suffix..].iter().map(|l| Op::Keep(l)));
    Some(ops)
}

pub const NO_PATCH_NOTE: &str = "\\ The change is too large to compare, so no diff is shown.";

pub const NO_CHANGE_NOTE: &str = "\\ The content did not change.";

pub fn diff_part(path: &str, old: &str, new: &str) -> crate::ToolResultPart {
    let diff = match unified_patch(old, new) {
        Some(patch) if patch.is_empty() => NO_CHANGE_NOTE.to_string(),
        Some(patch) => patch,
        None => NO_PATCH_NOTE.to_string(),
    };
    crate::ToolResultPart::Diff {
        path: path.to_string(),
        diff,
    }
}

fn hunk_range(start: usize, len: usize) -> String {
    match len {
        0 => format!("{start},0"),
        1 => format!("{}", start + 1),
        _ => format!("{},{len}", start + 1),
    }
}

fn bounded_patch(patch: &str) -> String {
    if patch.len() <= MAX_PATCH_BYTES {
        return patch.to_string();
    }
    let mut cut = MAX_PATCH_BYTES;
    while !patch.is_char_boundary(cut) {
        cut -= 1;
    }
    let cut = patch[..cut].rfind('\n').unwrap_or(0);
    let hidden = patch[cut..].lines().filter(|l| !l.is_empty()).count();
    format!(
        "{}\n\\ The diff is cut at {MAX_PATCH_BYTES} bytes, and {hidden} more lines are not shown.",
        &patch[..cut]
    )
}

enum Op<'a> {
    Keep(&'a str),
    Del(&'a str),
    Add(&'a str),
}

fn lcs_ops<'a>(a: &[&'a str], b: &[&'a str]) -> Vec<Op<'a>> {
    let (n, m) = (a.len(), b.len());
    let mut table = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i][j] = if a[i] == b[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let mut ops = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            ops.push(Op::Keep(a[i]));
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            ops.push(Op::Del(a[i]));
            i += 1;
        } else {
            ops.push(Op::Add(b[j]));
            j += 1;
        }
    }
    while i < n {
        ops.push(Op::Del(a[i]));
        i += 1;
    }
    while j < m {
        ops.push(Op::Add(b[j]));
        j += 1;
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_is_empty() {
        assert_eq!(unified_diff("a\nb\n", "a\nb\n"), "");
    }

    #[test]
    fn too_large_guards_byte_and_line_bounds() {
        let small = "a\nb\n";
        assert!(!too_large_to_diff(small, small));
        let big_bytes = "x".repeat(MAX_DIFF_BYTES + 1);
        assert!(too_large_to_diff(small, &big_bytes));
        let many_lines = "y\n".repeat(MAX_DIFF_LINES + 1);
        assert!(too_large_to_diff(&many_lines, small));
    }

    #[test]
    fn new_file_is_all_additions() {
        let d = unified_diff("", "hello\nworld");
        assert!(d.contains("+ hello"));
        assert!(d.contains("+ world"));
        assert!(!d.contains("- "));
    }

    #[test]
    fn a_single_line_change() {
        let d = unified_diff("one\ntwo\nthree", "one\nTWO\nthree");
        assert!(d.contains("- two"));
        assert!(d.contains("+ TWO"));
        assert!(d.contains("  one"));
        assert!(d.contains("  three"));
    }

    #[test]
    fn distant_unchanged_lines_are_elided() {
        let old = (0..30)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let mut lines: Vec<String> = (0..30).map(|i| i.to_string()).collect();
        lines[15] = "CHANGED".into();
        let new = lines.join("\n");
        let d = unified_diff(&old, &new);
        assert!(d.contains("- 15") && d.contains("+ CHANGED"));
        assert!(d.contains("…"), "far-away lines elided: {d}");
        assert!(!d.contains("  0\n") || d.matches("  0").count() <= 1);
    }

    #[test]
    fn a_patch_is_a_unified_diff_with_hunk_headers() {
        let old = (1..=20).map(|i| format!("l{i}\n")).collect::<String>();
        let new = old.replace("l10\n", "L10\n");
        let patch = unified_patch(&old, &new).expect("a patch");
        assert_eq!(
            patch,
            "@@ -7,7 +7,7 @@\n l7\n l8\n l9\n-l10\n+L10\n l11\n l12\n l13"
        );
    }

    #[test]
    fn a_new_file_patch_starts_at_line_zero_of_the_old_side() {
        let patch = unified_patch("", "a\nb\n").expect("a patch");
        assert_eq!(patch, "@@ -0,0 +1,2 @@\n+a\n+b");
    }

    #[test]
    fn distant_changes_make_separate_hunks() {
        let old = (1..=30).map(|i| format!("l{i}\n")).collect::<String>();
        let new = old.replace("l2\n", "X\n").replace("l28\n", "Y\n");
        let patch = unified_patch(&old, &new).expect("a patch");
        assert_eq!(patch.matches("@@ -").count(), 2, "{patch}");
        assert!(patch.contains("@@ -25,6 +25,6 @@"), "{patch}");
    }

    #[test]
    fn an_unchanged_file_has_an_empty_patch() {
        assert_eq!(unified_patch("a\nb", "a\nb").as_deref(), Some(""));
    }

    #[test]
    fn a_long_patch_is_cut_on_a_line_and_says_so() {
        let new = (0..20_000)
            .map(|i| format!("line {i}\n"))
            .collect::<String>();
        let patch = unified_patch("", &new).expect("a patch");
        assert!(patch.len() <= MAX_PATCH_BYTES + 120);
        let last = patch.lines().last().unwrap();
        assert!(
            last.starts_with("\\ The diff is cut at 65536 bytes"),
            "{last}"
        );
        assert!(patch.lines().rev().nth(1).unwrap().starts_with("+line "));
    }

    #[test]
    fn a_part_for_an_unchanged_file_says_so() {
        assert_eq!(
            diff_part("f.txt", "same\n", "same\n"),
            crate::ToolResultPart::Diff {
                path: "f.txt".to_string(),
                diff: NO_CHANGE_NOTE.to_string(),
            }
        );
    }

    #[test]
    fn a_middle_too_large_to_compare_has_no_patch() {
        let old = (0..2_500).map(|i| format!("a{i}\n")).collect::<String>();
        let new = (0..2_500).map(|i| format!("b{i}\n")).collect::<String>();
        assert!(unified_patch(&old, &new).is_none());
    }

    #[test]
    fn deletion_only() {
        let d = unified_diff("keep\ngone\nkeep2", "keep\nkeep2");
        assert!(d.contains("- gone"));
        assert!(!d.contains("+ "));
    }
}
