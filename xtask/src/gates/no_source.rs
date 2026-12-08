use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use super::args::plain_run;
use super::text::{fancy, hit, plain, py_strip, read_text, split_lines, Fancy};
use super::Outcome;
use crate::tree::Tree;

const PUBLIC_PUBLISHERS: [&str; 19] = [
    "publish-to-r2.sh",
    "r2 object put",
    "aws s3 cp",
    "aws s3 sync",
    "rclone copy",
    "rclone sync",
    "downloads.getwhelk.com",
    "WHELK_R2_BUCKET",
    "getwhelk/homebrew-whelk",
    "WHELK_TAP_REPO",
    "publish-cask.sh",
    "twine upload",
    "pypi.org",
    "PYPI_API_TOKEN",
    "npm publish",
    "bun publish",
    "registry.npmjs.org",
    "NPM_TOKEN",
    "getwhelk/libwhelk",
];

const PRIVATE_SINKS: [&str; 3] = ["gh release upload", "gh release create", "gh release edit"];

const ALLOWED: [&str; 3] = ["libwhelk/python", "libwhelk/js", "libwhelk/node"];

static TRANSFER: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r"\b(wrangler|aws|gcloud|gsutil|az|rclone|s3cmd|doctl|b2|scp|rsync|curl|wget|netlify|vercel|gh release|upload-artifact|git push)\b",
    )
});
static FETCH: LazyLock<Fancy> = LazyLock::new(|| {
    fancy(
        r"\bcurl\b(?![^|;&]*(?:\s-T\b|--upload-file\b))[^|;&]*(?:\s-[oO]\b|--output\b|--remote-name\b)|\bwget\b(?![^|;&]*--post-file\b)",
    )
});
static SOURCE_SHAPED: LazyLock<Regex> =
    LazyLock::new(|| plain(r"\.(tar\.gz|tgz|tar|zip|7z|tar\.xz|tar\.bz2|whl)\b"));
static ARCHIVE_NAMED: LazyLock<Regex> =
    LazyLock::new(|| plain(r"[A-Z0-9_]*(?:TARBALL|ARCHIVE)[A-Z0-9_]*"));
static PACKS_AND_PUBLISHES: LazyLock<Regex> =
    LazyLock::new(|| plain(r"\b(npm|bun|pnpm|yarn)\s+publish\b"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Public,
    Unclassified,
}

impl Kind {
    fn reason(self) -> &'static str {
        match self {
            Kind::Public => {
                "a source archive reaches a public host, and the source is published only at \
                 github.com/getwhelk/whelk"
            }
            Kind::Unclassified => {
                "a source archive reaches a transfer this gate cannot classify. Add the sink to \
                 PUBLIC_PUBLISHERS or, if it is not a public host, to PRIVATE_SINKS with the reason \
                 it is private"
            }
        }
    }
}

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run("lint-no-source", args) {
        return Outcome::usage(problem);
    }
    let found = match findings(&tree.root) {
        Ok(found) => found,
        Err(problem) => return Outcome::fail(vec![problem]),
    };
    if found.is_empty() {
        return Outcome::pass(vec!["no source archive reaches a public host.".to_string()]);
    }
    let mut lines: Vec<String> = found
        .iter()
        .map(|line| format!("::error::{line}"))
        .collect();
    lines.extend(
        [
            "",
            "  The source is published in one place: github.com/getwhelk/whelk",
            "  (AGENTS.md tenet 8). Every other published artifact is a build,",
            "  never a tree. downloads.getwhelk.com is anonymous, so an archive",
            "  there is an unreviewed copy that can carry the Enterprise module.",
        ]
        .map(str::to_string),
    );
    Outcome::fail(lines)
}

fn verdict_with(line: &str, allowed: &[&str]) -> Option<Kind> {
    if py_strip(line).starts_with('#') {
        return None;
    }
    if !(SOURCE_SHAPED.is_match(line)
        || ARCHIVE_NAMED.is_match(line)
        || PACKS_AND_PUBLISHES.is_match(line))
    {
        return None;
    }
    let kind = if PUBLIC_PUBLISHERS
        .iter()
        .any(|publisher| line.contains(publisher))
    {
        Kind::Public
    } else if PRIVATE_SINKS.iter().any(|sink| line.contains(sink)) || hit(&FETCH, line) {
        return None;
    } else if TRANSFER.is_match(line) {
        Kind::Unclassified
    } else {
        return None;
    };
    if allowed.iter().any(|name| line.contains(name)) {
        return None;
    }
    Some(kind)
}

fn verdict(line: &str) -> Option<Kind> {
    verdict_with(line, &ALLOWED)
}

fn logical_lines(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut buffer = String::new();
    let mut start = 0;
    for (index, line) in split_lines(text).into_iter().enumerate() {
        let number = index + 1;
        if buffer.is_empty() {
            start = number;
        }
        let stripped = line.trim_end_matches(super::text::is_py_space);
        if let Some(joined) = stripped.strip_suffix('\\') {
            buffer.push_str(joined);
            buffer.push(' ');
            continue;
        }
        out.push((start, format!("{buffer}{line}")));
        buffer.clear();
    }
    if !buffer.is_empty() {
        out.push((start, buffer));
    }
    out
}

fn scanned(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root.join(".github/workflows"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yml"))
        .collect();
    found.sort();
    let mut scripts: Vec<PathBuf> = std::fs::read_dir(root.join("scripts"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.ends_with(".sh") && name != "publish-to-r2.sh"
        })
        .map(|entry| entry.path())
        .collect();
    scripts.sort();
    found.extend(scripts);
    found
}

fn findings(root: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for path in scanned(root) {
        let text = read_text(&path)?;
        let mut located: Vec<(usize, Kind)> = logical_lines(&text)
            .iter()
            .filter_map(|(number, line)| verdict(line).map(|kind| (*number, kind)))
            .collect();
        located.sort();
        let relative = super::text::relative(root, &path);
        for (number, kind) in located {
            out.push(format!("{relative}:{number}: {}", kind.reason()));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn each_line_gets_its_kind() {
        let p = Some(Kind::Public);
        let u = Some(Kind::Unclassified);
        let cases: [(&str, Option<Kind>, &str); 42] = [
            (r#"./scripts/publish-to-r2.sh hub "$V" "$TARBALL" "$S""#, p, "a tarball variable"),
            (r#"./scripts/publish-to-r2.sh hub "$V" "$SRC_TARBALL" "$S""#, p, "a prefixed name"),
            (r#"./scripts/publish-to-r2.sh hub "$V" whelk-server-1.0.0.tar.gz "$S""#, p, "a literal"),
            (r#"wrangler r2 object put "$B/hub/$V/whelk-$V.tar.gz" --file="$T""#, p, "wrangler direct"),
            (r#"aws s3 cp "$TARBALL" "s3://$BUCKET/hub/$V/""#, p, "the aws cli"),
            (r#"rclone copy "$TARBALL" "r2:$BUCKET/hub/$V/""#, p, "rclone"),
            (r#"scripts/publish-to-r2.sh python "$V" dist/whelk-1.0.0-py3-none-any.whl "$S""#, p, "a wheel"),
            ("twine upload dist/whelk-1.0.0-py3-none-any.whl", p, "a wheel that does not name the open binding path stays a finding: the carve-out is scoped"),
            ("npm publish whelk-core-1.0.0.tgz", p, "an npm package of the core stays a finding"),
            ("npm publish", p, "a bare publish packs the working directory"),
            ("pnpm publish --access public", p, "another package manager, same act"),
            ("bun publish ./libwhelk/js", None, "the sanctioned binding publish names its open path"),
            ("npm publish ./libwhelk/js", None, "the js package by npm, its path named"),
            ("npm publish ./libwhelk/node", None, "the node package, its path named"),
            ("twine upload libwhelk/python/dist/libwhelk-1.0.0-py3-none-macosx_11_0_universal2.whl", None, "the sanctioned python wheel names its open path"),
            ("twine upload libwhelk/src/shim-1.0.0.tar.gz", p, "libwhelk/src is the closed shim, not an open binding path, so it stays a finding"),
            ("gh release upload libwhelk-v1.0.0 whelk-core-1.0.0.tar.gz --repo getwhelk/libwhelk", p, "a source archive to the public repo is a publish, not a private release"),
            ("gh release upload libwhelk-v1.0.0 build/dist/libwhelk-macos-universal.dylib --repo getwhelk/libwhelk", None, "a signed library is not archive-shaped"),
            ("npm pack libwhelk/js", None, "packing one is not publishing it"),
            ("npm run publish-docs", None, "a script whose name contains the word"),
            ("python3 -m build --wheel libwhelk/python", None, "building one is not publishing it"),
            (r#"scripts/publish-to-r2.sh apple "$V" build/dist/Whelk-1.0.0.dmg "$S""#, None, "a disk image"),
            (r#"scripts/publish-to-r2.sh server-macos "$V" build/dist/whelk-server "$S""#, None, "a bare binary"),
            (r#"scripts/publish-to-r2.sh android "$V" app.apk "$S""#, None, "an apk"),
            (r#"gh release upload "$TAG" "$TARBALL""#, None, "a private release, not a publish"),
            (r#"# ./scripts/publish-to-r2.sh hub "$V" "$TARBALL""#, None, "a comment"),
            (r#"tar czf "$TARBALL" whelk-server"#, None, "building one is not publishing it"),
            (r#"gh release upload "$TAG" "$TARBALL" && ./scripts/publish-to-r2.sh hub "$V" "$TARBALL" "$S""#, p, "a public publisher beats a private sink on the same line"),
            (r#"gsutil cp "$TARBALL" gs://whelk-downloads/hub/"#, u, "an uploader nobody listed"),
            (r#"az storage blob upload -f "$TARBALL" -c dist"#, u, "another one"),
            (r#"scp "$TARBALL" deploy@host:/var/www/"#, u, "scp is a transfer too"),
            (r#"curl -T "$TARBALL" https://example.invalid/hub/"#, u, "curl as an uploader"),
            (r#"curl --upload-file "$TARBALL" https://example.invalid/hub/"#, u, "the long form of it"),
            ("s3cmd put whelk-server-1.0.0.tar.gz s3://bucket/", u, "a literal, unlisted tool"),
            (r#"cp "$TARBALL" "$work/tap/" && git push origin HEAD"#, u, "a push carrying a tree"),
            ("scripts/publish-cask.sh build/dist/whelk-1.0.0.tar.gz 1.0.0", p, "the tap publisher is a public sink"),
            (r#"curl -fsS -m 2 "http://127.0.0.1:41236/app" -o handshake.json"#, None, "a health check"),
            ("gsutil cp build/dist/whelk-server gs://whelk-downloads/", None, "a bare binary"),
            (r#"curl -fsSL -o "$dir/minisign.tar.gz" "https://github.com/jedisct1/minisign/releases/download/$V/minisign-$V.tar.gz""#, None, "fetching a tarball is not publishing one"),
            (r#"wget -q "https://example.invalid/toolchain-1.2.tar.xz""#, None, "wget fetches"),
            ("      - uses: softprops/action-gh-release@v2", None, "a uses: line carries no archive"),
            ("          files: whelk-server-1.0.0.tar.gz", None, "and its file line carries no transfer"),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter(|(line, expected, _)| verdict(line) != *expected)
            .map(|(line, expected, why)| {
                format!("{why}: expected {expected:?}, got {:?}", verdict(line))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn each_kind_has_a_message() {
        for kind in [Kind::Public, Kind::Unclassified] {
            assert!(!kind.reason().is_empty());
        }
    }

    #[test]
    fn the_allow_list_is_consulted_on_both_paths() {
        let mut allowed = ALLOWED.to_vec();
        allowed.push("whelk-server");
        for guarded in [
            r#"./scripts/publish-to-r2.sh hub "$V" whelk-server-1.0.0.tar.gz "$S""#,
            "gsutil cp whelk-server-1.0.0.tar.gz gs://downloads/",
        ] {
            assert!(verdict(guarded).is_some(), "{guarded}");
            assert_eq!(verdict_with(guarded, &allowed), None, "{guarded}");
        }
    }

    #[test]
    fn a_split_command_is_one_logical_line_reported_at_its_first() {
        let joined =
            logical_lines("./scripts/publish-to-r2.sh hub \"$V\" \\\n  \"$TARBALL\" \"$S\"\n");
        assert_eq!(joined.len(), 1);
        assert_eq!(joined[0].0, 1);
        assert!(verdict(&joined[0].1).is_some());
    }

    #[test]
    fn the_real_tree_is_clean() {
        let tree = Tree::at(crate::tree::repo_root());
        let outcome = run(&tree, &[]);
        assert!(outcome.ok, "{:#?}", outcome.lines);
    }
}
