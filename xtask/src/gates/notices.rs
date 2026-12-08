use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use sha2::{Digest, Sha256};

use super::args::plain_run;
use super::text::{plain, py_strip, read_text, split_lines};
use super::Outcome;
use crate::tree::Tree;

const NOTICES: &str = "NOTICES.md";
const LICENSES: &str = "legal/licenses";
const SWIFT_RESOLVED: &str = "WhelkSSH/Package.resolved";
const PROJECT_SPEC: &str = "project.yml";
const SWIFT_MANIFESTS: [&str; 2] = ["WhelkKit/Package.swift", "WhelkSSH/Package.swift"];
const SHIPPED_CRATES: &str = "legal/shipped-crates.json";
const ANDROID_CATALOG: &str = "android/gradle/libs.versions.toml";
const ENGINE_PIN: &str = "whelk-server/llama-cpp.pin";
const APPIMAGE_PIN: &str = "linux/packaging/appimage-libs.pin";

const OWN_CRATES: [&str; 13] = [
    "whelk-core",
    "whelk-server",
    "whelk-tools",
    "whelk-connectors",
    "whelk-egress",
    "whelk-perimeter",
    "whelk-sandbox",
    "whelk-acp",
    "whelk-linux",
    "whelk-record",
    "whelk-server-client",
    "whelk-speech",
    "whelk-sync-fold",
];

const BUILD_ONLY: &[(&str, &[&str])] = &[
    (
        "whelk-speech",
        &[
            "aho-corasick",
            "autocfg",
            "bindgen",
            "cc",
            "cexpr",
            "clang-sys",
            "cmake",
            "combine",
            "find-msvc-tools",
            "fs_extra",
            "itertools",
            "num-derive",
            "num_enum_derive",
            "pkg-config",
            "prettyplease",
            "regex",
            "regex-automata",
            "regex-syntax",
            "rustversion",
            "same-file",
            "shlex",
            "walkdir",
            "winapi-util",
            "jni",
            "jni-macros",
            "jni-sys",
            "jni-sys-macros",
            "ndk",
            "ndk-context",
            "ndk-sys",
            "simd_cesu8",
            "windows-collections",
            "windows-core",
            "windows-future",
            "windows-implement",
            "windows-interface",
            "windows-numerics",
            "windows-result",
            "windows-strings",
            "windows-threading",
            "web-sys",
            "wasm-bindgen-macro",
        ],
    ),
    (
        "linux",
        &[
            "aho-corasick",
            "bindgen",
            "cexpr",
            "clang-sys",
            "cmake",
            "combine",
            "fs_extra",
            "itertools",
            "jni",
            "jni-macros",
            "jni-sys",
            "jni-sys-macros",
            "ndk",
            "ndk-context",
            "ndk-sys",
            "num-derive",
            "num_enum_derive",
            "prettyplease",
            "regex",
            "regex-automata",
            "regex-syntax",
            "same-file",
            "simd_cesu8",
            "walkdir",
            "web-sys",
            "winapi-util",
            "windows-collections",
            "windows-core",
            "windows-future",
            "windows-implement",
            "windows-interface",
            "windows-numerics",
            "windows-result",
            "windows-strings",
            "windows-threading",
            "askama_macros",
            "async-recursion",
            "autocfg",
            "cc",
            "cfg-expr",
            "displaydoc",
            "document-features",
            "find-msvc-tools",
            "glib-macros",
            "gtk4-macros",
            "pkg-config",
            "rustc_version",
            "rustversion",
            "scroll_derive",
            "serde_repr",
            "shlex",
            "system-deps",
            "target-lexicon",
            "time-macros",
            "vcpkg",
            "version-compare",
            "version_check",
            "wasm-bindgen-macro",
            "yoke-derive",
            "zbus_macros",
            "zerofrom-derive",
            "zerovec-derive",
            "zvariant_derive",
        ],
    ),
    (
        "whelk-core",
        &[
            "anstyle",
            "askama",
            "askama_derive",
            "askama_macros",
            "askama_parser",
            "autocfg",
            "basic-toml",
            "cc",
            "shlex",
            "find-msvc-tools",
            "clap",
            "clap_builder",
            "clap_derive",
            "clap_lex",
            "glob",
            "goblin",
            "log",
            "minimal-lexical",
            "nom",
            "percent-encoding",
            "plain",
            "r-efi",
            "rustc-hash",
            "scroll",
            "scroll_derive",
            "smawk",
            "strsim",
            "textwrap",
            "uniffi_bindgen",
            "uniffi_udl",
            "version_check",
            "weedle2",
            "windows-link",
            "windows-sys",
        ],
    ),
    (
        "whelk-server",
        &[
            "agent-client-protocol-derive",
            "bs58",
            "convert_case",
            "darling",
            "darling_core",
            "darling_macro",
            "defmt",
            "defmt-macros",
            "defmt-parser",
            "derive_more-impl",
            "displaydoc",
            "yoke-derive",
            "zerofrom-derive",
            "zerovec-derive",
            "hermit-abi",
            "ident_case",
            "jiff",
            "jiff-core",
            "jiff-static",
            "jiff-tzdb",
            "jiff-tzdb-platform",
            "pin-project-internal",
            "portable-atomic",
            "portable-atomic-util",
            "ref-cast-impl",
            "schemars_derive",
            "serde_derive_internals",
            "serde_with_macros",
            "strsim",
            "strum_macros",
            "tinyvec",
            "tinyvec_macros",
            "unicode-segmentation",
            "unicode-xid",
            "android_system_properties",
            "askama",
            "askama_derive",
            "askama_macros",
            "askama_parser",
            "autocfg",
            "basic-toml",
            "bumpalo",
            "cc",
            "cfg_aliases",
            "core-foundation-sys",
            "find-msvc-tools",
            "glob",
            "goblin",
            "iana-time-zone",
            "iana-time-zone-haiku",
            "js-sys",
            "minimal-lexical",
            "nom",
            "percent-encoding",
            "plain",
            "r-efi",
            "rustc-hash",
            "rustversion",
            "scroll",
            "scroll_derive",
            "shlex",
            "smawk",
            "textwrap",
            "uniffi_bindgen",
            "uniffi_udl",
            "version_check",
            "wasi",
            "wasm-bindgen",
            "wasm-bindgen-macro",
            "wasm-bindgen-macro-support",
            "wasm-bindgen-shared",
            "weedle2",
            "windows",
            "windows-collections",
            "windows-core",
            "windows-future",
            "windows-implement",
            "windows-interface",
            "windows-link",
            "windows-numerics",
            "windows-result",
            "windows-strings",
            "windows-sys",
            "windows-targets",
            "windows-threading",
            "windows_aarch64_gnullvm",
            "windows_aarch64_msvc",
            "windows_i686_gnu",
            "windows_i686_gnullvm",
            "windows_i686_msvc",
            "windows_x86_64_gnu",
            "windows_x86_64_gnullvm",
            "windows_x86_64_msvc",
        ],
    ),
    (
        "whelk-connectors",
        &[
            "android_system_properties",
            "askama_macros",
            "scroll_derive",
            "version_check",
            "autocfg",
            "bumpalo",
            "cc",
            "cfg_aliases",
            "core-foundation-sys",
            "find-msvc-tools",
            "iana-time-zone",
            "iana-time-zone-haiku",
            "js-sys",
            "log",
            "rustversion",
            "shlex",
            "wasi",
            "wasm-bindgen",
            "wasm-bindgen-macro",
            "wasm-bindgen-macro-support",
            "wasm-bindgen-shared",
            "windows",
            "windows-collections",
            "windows-core",
            "windows-future",
            "windows-implement",
            "windows-interface",
            "windows-link",
            "windows-numerics",
            "windows-result",
            "windows-strings",
            "windows-sys",
            "windows-threading",
        ],
    ),
    (
        "whelk-tools",
        &[
            "askama_macros",
            "autocfg",
            "cc",
            "shlex",
            "find-msvc-tools",
            "scroll_derive",
            "version_check",
        ],
    ),
    ("whelk-sandbox", &[]),
];

const TERMINAL_MACROS: [&str; 12] = [
    "convert_case",
    "darling",
    "darling_core",
    "darling_macro",
    "derive_more-impl",
    "document-features",
    "ident_case",
    "indoc",
    "instability",
    "rustversion",
    "strsim",
    "strum_macros",
];

const NO_WHELK_TARGET: [&str; 5] = [
    "crossterm_winapi",
    "redox_syscall",
    "winapi",
    "winapi-i686-pc-windows-gnu",
    "winapi-x86_64-pc-windows-gnu",
];

const ANDROID_TEST_ONLY: [&str; 9] = [
    "junit",
    "androidx-test-junit",
    "androidx-test-runner",
    "androidx-test-espresso-core",
    "compose-ui-test-junit4",
    "compose-ui-test-manifest",
    "kotlinx-coroutines-test",
    "compose-ui-tooling",
    "compose-ui-tooling-preview",
];

const FAMILIES: [(&str, Option<&str>); 6] = [
    ("androidx-", Some("AndroidX")),
    ("compose-", Some("AndroidX")),
    ("kotlinx-coroutines", Some("kotlinx.coroutines")),
    ("kotlinx-serialization", Some("kotlinx.serialization")),
    ("uniffi", Some("uniffi")),
    ("swift-", None),
];

static SPEC_URL: LazyLock<Regex> = LazyLock::new(|| plain(r"(?m)^\s*url:\s*(\S+)"));
static MANIFEST_URL: LazyLock<Regex> = LazyLock::new(|| plain(r#"\.package\(\s*url:\s*"([^"]+)""#));
static LIBRARIES: LazyLock<Regex> = LazyLock::new(|| plain(r"(?m)^\[libraries\]$"));
static NEXT_SECTION: LazyLock<Regex> = LazyLock::new(|| plain(r"(?m)^\["));
static LIBRARY: LazyLock<Regex> = LazyLock::new(|| plain(r"(?m)^([a-zA-Z0-9_-]+)\s*="));
static PROVENANCE_ROW: LazyLock<Regex> =
    LazyLock::new(|| plain(r"(?m)^\|\s*`([^`]+)`\s*\|.*\|\s*`([0-9a-f]{64})`\s*\|\s*$"));
static LICENSE_REFERENCE: LazyLock<Regex> =
    LazyLock::new(|| plain(r"legal/licenses/([A-Za-z0-9.\-]+\.txt)"));

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run("lint-notices", args) {
        return Outcome::usage(problem);
    }
    let root = &tree.root;
    let mut required = vec![
        NOTICES,
        SWIFT_RESOLVED,
        PROJECT_SPEC,
        SHIPPED_CRATES,
        ANDROID_CATALOG,
        ENGINE_PIN,
        APPIMAGE_PIN,
    ];
    required.extend(SWIFT_MANIFESTS);
    let missing: Vec<String> = required
        .iter()
        .filter(|path| !root.join(path).exists())
        .map(|path| format!("lint-notices: {path} is missing, so nothing can be checked."))
        .collect();
    if !missing.is_empty() {
        return Outcome::fail(missing);
    }
    match gather(tree) {
        Ok((findings, vendored, hashes)) => report(&findings, vendored, hashes),
        Err(problem) => Outcome::fail(vec![problem]),
    }
}

fn report(findings: &[String], vendored: usize, hashes: usize) -> Outcome {
    if findings.is_empty() {
        return Outcome::pass(vec![format!(
            "every shipped dependency is attributed ({vendored} vendored director(ies), {hashes} pinned file(s) verified)."
        )]);
    }
    let mut lines = vec![
        "Third-party software that is shipped and not attributed:".to_string(),
        String::new(),
    ];
    lines.extend(findings.iter().map(|finding| format!("  {finding}")));
    lines.extend(
        [
            "",
            "Add it to NOTICES.md with its license and copyright line, or, if it is not distributed, \
             add it to BUILD_ONLY or ANDROID_TEST_ONLY in xtask/src/gates/notices.rs with the reason.",
            "",
            "A hash finding is a different thing: a vendored file no longer matches what its \
             PROVENANCE.md pins, so the 'unmodified copy' claim the attribution rests on is not true. \
             Restore the file, or re-fetch and update the table.",
        ]
        .map(str::to_string),
    );
    Outcome::fail(lines)
}

type Gathered = (Vec<String>, usize, usize);

fn gather(tree: &Tree) -> Result<Gathered, String> {
    let root = &tree.root;
    let read = |relative: &str| read_text(&root.join(relative));
    let notices = read(NOTICES)?;
    let licenses: BTreeSet<String> = std::fs::read_dir(root.join(LICENSES))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".txt"))
        .collect();
    let vendored = tracked_provenance(tree)?;
    let mut hashes = Vec::new();
    for directory in &vendored {
        let base = root.join(directory);
        let table = read_text(&base.join("PROVENANCE.md"))?;
        for (name, expected) in provenance_rows(&table) {
            let target = base.join(&name);
            let actual = if target.is_file() {
                let bytes = std::fs::read(&target).map_err(|error| {
                    format!(
                        "{} cannot be read: {error}. Restore it from git, then run the gate again.",
                        target.display()
                    )
                })?;
                Some(hex(&Sha256::digest(bytes)))
            } else {
                None
            };
            hashes.push((format!("{directory}/{name}"), expected, actual));
        }
    }
    let mut swift = swift_packages(&read(SWIFT_RESOLVED)?)?;
    swift.extend(spec_packages(&read(PROJECT_SPEC)?));
    for manifest in SWIFT_MANIFESTS {
        swift.extend(manifest_packages(&read(manifest)?));
    }
    let rust = shipped_crates(&read(SHIPPED_CRATES)?)?;
    let android = android_packages(&read(ANDROID_CATALOG)?);
    let mut npm = BTreeMap::new();
    for lock in npm_locks(root) {
        npm.insert(lock.clone(), npm_packages(&read(&lock)?));
    }
    let inputs = Inputs {
        swift,
        rust,
        android,
        licenses,
        vendored: vendored.clone(),
        hashes: hashes.clone(),
        npm,
    };
    let mut findings = check(&notices, &inputs);
    findings.extend(engine_pin_findings(&notices, &read(ENGINE_PIN)?));
    findings.extend(appimage_pin_findings(&notices, &read(APPIMAGE_PIN)?));
    Ok((findings, vendored.len(), hashes.len()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn npm_locks(root: &Path) -> Vec<String> {
    let mut locks: Vec<String> = std::fs::read_dir(root.join("libwhelk"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("package-lock.json").exists())
        .map(|entry| {
            format!(
                "libwhelk/{}/package-lock.json",
                entry.file_name().to_string_lossy()
            )
        })
        .collect();
    locks.sort();
    locks
}

fn shipped_crates(text: &str) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let data: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(text).map_err(|error| {
            format!("{SHIPPED_CRATES} is not a JSON object: {error}. Write it again with `cargo tree -e normal`.")
        })?;
    Ok(data
        .into_iter()
        .map(|(krate, packages)| {
            let names = packages
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            (krate, names)
        })
        .collect())
}

fn build_only(krate: &str) -> BTreeSet<&'static str> {
    let literal = |name: &str| -> BTreeSet<&'static str> {
        BUILD_ONLY
            .iter()
            .rev()
            .find(|(key, _)| *key == name)
            .map(|(_, names)| names.iter().copied().collect())
            .unwrap_or_default()
    };
    match krate {
        "whelk-record" | "whelk-server-client" | "whelk-sync-fold" => literal("linux"),
        "whelk-acp" => literal("whelk-server"),
        "whelk-tui" | "whelk-cli" => {
            let mut names = literal("linux");
            names.extend(TERMINAL_MACROS);
            names.extend(NO_WHELK_TARGET);
            names
        }
        other => literal(other),
    }
}

fn duplicate_build_only_keys() -> Vec<String> {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for (key, _) in BUILD_ONLY {
        *seen.entry(key).or_default() += 1;
    }
    seen.into_iter()
        .filter(|(_, count)| *count > 1)
        .map(|(name, count)| {
            format!(
                "`{name}` is written {count} times in BUILD_ONLY; the gate keeps the last and the \
                 others read as though they were in force"
            )
        })
        .collect()
}

fn swift_packages(text: &str) -> Result<BTreeSet<String>, String> {
    let data: serde_json::Value = serde_json::from_str(text).map_err(|error| {
        format!(
            "{SWIFT_RESOLVED} is not valid JSON: {error}. Resolve the package again with Xcode."
        )
    })?;
    let truthy_pins = data
        .get("pins")
        .filter(|pins| pins.as_array().is_some_and(|pins| !pins.is_empty()));
    let pins = truthy_pins
        .or_else(|| data.get("object").and_then(|object| object.get("pins")))
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(pins
        .iter()
        .map(|pin| {
            let field = |key: &str| {
                pin.get(key)
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            let identity = field("identity");
            if identity.is_empty() {
                field("package")
            } else {
                identity
            }
        })
        .collect())
}

fn repo_name(url: &str) -> String {
    let trimmed = py_strip(url).trim_matches(|c| c == '"' || c == ',');
    let trimmed = trimmed.trim_end_matches('/');
    let last = trimmed.rsplit('/').next().unwrap_or(trimmed);
    last.strip_suffix(".git").unwrap_or(last).to_string()
}

fn spec_packages(text: &str) -> BTreeSet<String> {
    SPEC_URL
        .captures_iter(text)
        .map(|found| repo_name(&found[1]))
        .collect()
}

fn manifest_packages(text: &str) -> BTreeSet<String> {
    MANIFEST_URL
        .captures_iter(text)
        .map(|found| repo_name(&found[1]))
        .collect()
}

fn android_packages(text: &str) -> BTreeSet<String> {
    let Some(header) = LIBRARIES.find(text) else {
        return BTreeSet::new();
    };
    let end = NEXT_SECTION
        .find_at(text, header.end())
        .map_or(text.len(), |found| found.start());
    let section = &text[header.end()..end];
    LIBRARY
        .captures_iter(section)
        .map(|found| found[1].to_string())
        .collect()
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            '.' | '_' | '-' | '\u{130}' | '\u{131}' | '\u{17f}' | '\u{212a}'
        )
}

fn names(token: &str, notices: &str) -> bool {
    let Ok(pattern) = Regex::new(&format!("(?i){}", regex::escape(token))) else {
        return false;
    };
    let mut start = 0;
    while let Some(found) = pattern.find_at(notices, start) {
        let before = notices[..found.start()].chars().next_back();
        let after = &notices[found.end()..];
        let clear_before = before.is_none_or(|c| !is_name_char(c));
        let clear_after = after.chars().next().is_none_or(|c| !is_name_char(c));
        if clear_before && clear_after && !after.starts_with("://") {
            return true;
        }
        let Some(next) = notices[found.start()..].chars().next() else {
            break;
        };
        start = found.start() + next.len_utf8();
    }
    false
}

fn covered(name: &str, notices: &str) -> bool {
    if names(name, notices) {
        return true;
    }
    for (prefix, family) in FAMILIES {
        if let Some(family) = family {
            if name.starts_with(prefix) && notices.to_lowercase().contains(&family.to_lowercase()) {
                return true;
            }
        }
    }
    [name.replace('_', "-"), name.replace('-', "_")]
        .iter()
        .any(|variant| names(variant, notices))
}

fn tracked_provenance(tree: &Tree) -> Result<Vec<String>, String> {
    let directories: BTreeSet<String> = tree
        .tracked_with("PROVENANCE.md")?
        .iter()
        .map(|path| match path.rsplit_once('/') {
            Some((parent, _)) => parent.to_string(),
            None => ".".to_string(),
        })
        .collect();
    Ok(directories.into_iter().collect())
}

fn provenance_rows(text: &str) -> Vec<(String, String)> {
    PROVENANCE_ROW
        .captures_iter(text)
        .map(|found| (found[1].to_string(), found[2].to_string()))
        .collect()
}

fn vendored_findings(notices: &str, directories: &[String]) -> Vec<String> {
    directories
        .iter()
        .filter(|directory| !names(directory, notices))
        .map(|directory| {
            format!("{directory} holds vendored source and is not named in NOTICES.md")
        })
        .collect()
}

type HashRow = (String, String, Option<String>);

fn hash_findings(rows: &[HashRow]) -> Vec<String> {
    rows.iter()
        .filter_map(|(label, expected, actual)| match actual {
            None => Some(format!(
                "{label} is pinned in PROVENANCE.md and is not in the tree"
            )),
            Some(actual) if actual != expected => Some(format!(
                "{label} does not match its PROVENANCE.md hash (expected {}, found {})",
                &expected[..expected.len().min(12)],
                &actual[..actual.len().min(12)]
            )),
            Some(_) => None,
        })
        .collect()
}

fn npm_packages(text: &str) -> BTreeSet<String> {
    let Ok(data) = serde_json::from_str::<serde_json::Value>(text) else {
        return BTreeSet::new();
    };
    let mut found = BTreeSet::new();
    if let Some(packages) = data.get("packages").and_then(serde_json::Value::as_object) {
        for path in packages.keys().filter(|path| !path.is_empty()) {
            found.insert(
                path.rsplit("node_modules/")
                    .next()
                    .unwrap_or(path)
                    .to_string(),
            );
        }
    }
    if let Some(dependencies) = data
        .get("dependencies")
        .and_then(serde_json::Value::as_object)
    {
        found.extend(dependencies.keys().cloned());
    }
    found
}

#[derive(Default)]
struct Inputs {
    swift: BTreeSet<String>,
    rust: BTreeMap<String, BTreeSet<String>>,
    android: BTreeSet<String>,
    licenses: BTreeSet<String>,
    vendored: Vec<String>,
    hashes: Vec<HashRow>,
    npm: BTreeMap<String, BTreeSet<String>>,
}

fn check(notices: &str, inputs: &Inputs) -> Vec<String> {
    let mut findings = duplicate_build_only_keys();
    findings.extend(vendored_findings(notices, &inputs.vendored));
    findings.extend(hash_findings(&inputs.hashes));
    for name in &inputs.swift {
        if !covered(name, notices) {
            findings.push(format!(
                "{name} is in Package.resolved and not in NOTICES.md"
            ));
        }
    }
    for (krate, packages) in &inputs.rust {
        let exempt = build_only(krate);
        for name in packages {
            if OWN_CRATES.contains(&name.as_str()) || exempt.contains(name.as_str()) {
                continue;
            }
            if !covered(name, notices) {
                findings.push(format!(
                    "{name} ships in {krate} (legal/shipped-crates.json) and not in NOTICES.md"
                ));
            }
        }
    }
    for (place, packages) in &inputs.npm {
        for name in packages {
            if !covered(name, notices) {
                findings.push(format!("{name} is in {place} and not in NOTICES.md"));
            }
        }
    }
    for name in &inputs.android {
        if ANDROID_TEST_ONLY.contains(&name.as_str()) {
            continue;
        }
        if !covered(name, notices) {
            findings.push(format!(
                "{name} is in the version catalog and not in NOTICES.md"
            ));
        }
    }
    let referenced: BTreeSet<&str> = LICENSE_REFERENCE
        .captures_iter(notices)
        .map(|found| found.get(1).map_or("", |group| group.as_str()))
        .collect();
    for name in referenced {
        if !inputs.licenses.contains(name) {
            findings.push(format!(
                "NOTICES.md points at legal/licenses/{name}, which does not exist"
            ));
        }
    }
    findings
}

fn pin_values(pin_text: &str) -> BTreeMap<String, String> {
    split_lines(pin_text)
        .into_iter()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn pin_findings(notices: &str, pin_text: &str, file: &str, wanted: &[(&str, &str)]) -> Vec<String> {
    let pin = pin_values(pin_text);
    let mut findings = Vec::new();
    for (key, shape) in wanted {
        let value = pin.get(*key).map_or("", |value| py_strip(value));
        let shaped = shape.replace("{}", value);
        if value.is_empty() {
            findings.push(format!("{file} names no {key}"));
        } else if !notices.contains(&shaped) {
            findings.push(format!(
                "{file} pins {key}={value}, and NOTICES.md does not name it as {shaped}"
            ));
        }
    }
    findings
}

fn engine_pin_findings(notices: &str, pin_text: &str) -> Vec<String> {
    pin_findings(
        notices,
        pin_text,
        ENGINE_PIN,
        &[
            ("LLAMA_CPP_TAG", "llama.cpp tag `{}`"),
            ("LLAMA_CPP_COMMIT", "`{}`"),
            ("VULKAN_HEADERS_TAG", "Tag `{}`"),
        ],
    )
}

fn appimage_pin_findings(notices: &str, pin_text: &str) -> Vec<String> {
    pin_findings(
        notices,
        pin_text,
        APPIMAGE_PIN,
        &[
            ("TIFF_VERSION", "**libtiff {}**"),
            ("TIFF_SHA256", "`{}`"),
            ("TIFF_DEBIAN_VERSION", "`tiff` `{}`"),
            ("TIFF_DEBIAN_SHA256", "`{}`"),
            ("CAIRO_VERSION", "**cairo {}**"),
            ("CAIRO_SHA256", "`{}`"),
        ],
    )
}

#[cfg(test)]
mod tests {

    use super::*;

    const NOTICES_TEXT: &str = "swift-nio, swift-markdown, AndroidX, kotlinx.coroutines, \
        kotlinx.serialization, JNA, serde_json, uniffi. \
        Text in legal/licenses/Apache-2.0.txt. \
        See http://example.com/notice for the rest.";

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    fn licenses(names: &[&str]) -> BTreeSet<String> {
        set(names)
    }

    type PackageCase = (
        &'static str,
        &'static [&'static str],
        &'static [&'static str],
        &'static [&'static str],
        usize,
    );

    fn count(notices: &str, inputs: Inputs) -> usize {
        check(notices, &inputs).len()
    }

    #[test]
    fn each_package_case() {
        let cases: [PackageCase; 17] = [
            ("a named Swift package passes", &["swift-nio"], &[], &[], 0),
            (
                "an unnamed Swift package is caught",
                &["swift-argument-parser"],
                &[],
                &[],
                1,
            ),
            ("a named crate passes", &[], &["serde_json"], &[], 0),
            ("an unnamed crate is caught", &[], &["openssl"], &[], 1),
            ("a build-only crate is exempt", &[], &["clap"], &[], 0),
            (
                "a runtime crate with no notice is caught",
                &[],
                &["reqwest"],
                &[],
                1,
            ),
            (
                "an androidx entry is covered by the family",
                &[],
                &[],
                &["androidx-work-runtime"],
                0,
            ),
            (
                "a compose entry is covered by the family",
                &[],
                &[],
                &["compose-material3"],
                0,
            ),
            (
                "a test-only android entry is exempt",
                &[],
                &[],
                &["junit"],
                0,
            ),
            (
                "an unnamed android library is caught",
                &[],
                &[],
                &["okhttp"],
                1,
            ),
            (
                "serde-json matches serde_json",
                &[],
                &["serde-json"],
                &[],
                0,
            ),
            (
                "whelk-core is not a third party",
                &[],
                &["whelk-core"],
                &[],
                0,
            ),
            ("letters inside a word do not count", &[], &["time"], &[], 1),
            ("a name listed as a token counts", &[], &["uniffi"], &[], 0),
            ("serde_json names serde_json", &[], &["serde_json"], &[], 0),
            (
                "serde_json does not attribute serde",
                &[],
                &["serde"],
                &[],
                1,
            ),
            (
                "a crate named only by a URL scheme is not attributed",
                &[],
                &["http"],
                &[],
                1,
            ),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter_map(|(name, swift, rust, android, expected)| {
                let inputs = Inputs {
                    swift: set(swift),
                    rust: BTreeMap::from([("whelk-core".to_string(), set(rust))]),
                    android: set(android),
                    licenses: licenses(&["Apache-2.0.txt"]),
                    ..Inputs::default()
                };
                let got = count(NOTICES_TEXT, inputs);
                (got != *expected).then(|| format!("{name}: {got}, expected {expected}"))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn each_lock_case() {
        let cases: [(&str, &str, &[&str], usize); 5] = [
            (
                "a crate in the hub's lock is read at all",
                "whelk-server",
                &["openssl"],
                1,
            ),
            (
                "and is exempt where the notices name it",
                "whelk-server",
                &["serde_json"],
                0,
            ),
            (
                "a build-only crate is exempt only in its own lock",
                "whelk-core",
                &["clap"],
                0,
            ),
            (
                "the same crate is a finding in a lock that does not exempt it",
                "whelk-server",
                &["clap"],
                1,
            ),
            (
                "our own crates are never third parties, in any lock",
                "whelk-server",
                &["whelk-core", "whelk-tools"],
                0,
            ),
        ];
        let wrong: Vec<String> = cases
            .iter()
            .filter_map(|(name, krate, crates, expected)| {
                let inputs = Inputs {
                    rust: BTreeMap::from([(krate.to_string(), set(crates))]),
                    licenses: licenses(&["Apache-2.0.txt"]),
                    ..Inputs::default()
                };
                let got = count(NOTICES_TEXT, inputs);
                (got != *expected).then(|| format!("{name}: {got}, expected {expected}"))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn repository_urls_name_their_package() {
        for (raw, want) in [
            ("https://github.com/apple/swift-nio.git", "swift-nio"),
            (
                "\"https://github.com/itsmeduncan/GRDB.swift.git\",",
                "GRDB.swift",
            ),
            ("https://github.com/apple/swift-log", "swift-log"),
        ] {
            assert_eq!(repo_name(raw), want);
        }
    }

    #[test]
    fn a_multi_line_manifest_entry_is_read_and_a_path_dep_is_not() {
        let manifest = "  .package(\n    url: \"https://github.com/itsmeduncan/GRDB.swift.git\",\n    revision: \"abc\"\n  ),\n  .package(path: \"../WhelkKit\"),\n";
        assert_eq!(manifest_packages(manifest), set(&["GRDB.swift"]));
    }

    #[test]
    fn referenced_license_files() {
        let missing = check(
            "uniffi. Text in legal/licenses/MPL-2.0.txt.",
            &Inputs::default(),
        );
        assert_eq!(missing.len(), 1);
        assert!(missing[0].contains("MPL-2.0.txt"));
        let present = Inputs {
            licenses: licenses(&["MIT.txt"]),
            ..Inputs::default()
        };
        assert!(check("Text in legal/licenses/MIT.txt.", &present).is_empty());
    }

    #[test]
    fn vendored_directories() {
        let vendored_notices = "Vendored under `WhelkSSH/Sources/CBCryptPBKDF`, see PROVENANCE.md.";
        for (name, notices, directory, expected) in [
            (
                "a vendored directory named in the notices is quiet",
                vendored_notices,
                "WhelkSSH/Sources/CBCryptPBKDF",
                0,
            ),
            (
                "a vendored directory nobody attributed is caught",
                vendored_notices,
                "Third/Party/libfoo",
                1,
            ),
            (
                "notices with no vendoring section at all is caught",
                "swift-nio. Text in legal/licenses/Apache-2.0.txt.",
                "WhelkSSH/Sources/CBCryptPBKDF",
                1,
            ),
        ] {
            let inputs = Inputs {
                licenses: licenses(&["Apache-2.0.txt"]),
                vendored: vec![directory.to_string()],
                ..Inputs::default()
            };
            assert_eq!(count(notices, inputs), expected, "{name}");
        }
    }

    #[test]
    fn engine_pins() {
        let pin = "LLAMA_CPP_TAG=b2\nLLAMA_CPP_COMMIT=abc\nVULKAN_HEADERS_TAG=v1\n";
        let named = "llama.cpp tag `b2`, commit `abc`. Tag `v1`.";
        assert_eq!(engine_pin_findings(named, pin).len(), 0);
        assert_eq!(
            engine_pin_findings(named, &pin.replace("b2", "b3")).len(),
            1
        );
        assert_eq!(
            engine_pin_findings(named, "LLAMA_CPP_TAG=b2\nLLAMA_CPP_COMMIT=abc\n").len(),
            1
        );
    }

    #[test]
    fn appimage_pins() {
        let pin = "TIFF_VERSION=4.7.0\nTIFF_SHA256=aa\nTIFF_DEBIAN_VERSION=4.7.0-3\nTIFF_DEBIAN_SHA256=bb\nCAIRO_VERSION=1.18.4\nCAIRO_SHA256=cc\n";
        let named = "**libtiff 4.7.0**, `aa`, `tiff` `4.7.0-3`, `bb`. **cairo 1.18.4**, `cc`.";
        assert_eq!(appimage_pin_findings(named, pin).len(), 0);
        assert_eq!(
            appimage_pin_findings(named, &pin.replace("1.18.4", "1.18.6")).len(),
            1
        );
        assert_eq!(
            appimage_pin_findings(named, &pin.replace("TIFF_DEBIAN_SHA256=bb\n", "")).len(),
            1
        );
    }

    #[test]
    fn pinned_hashes() {
        let digest = "a".repeat(64);
        for (name, actual, expected) in [
            (
                "a file matching its pinned hash is quiet",
                Some(digest.clone()),
                0,
            ),
            (
                "a file that no longer matches is caught",
                Some("b".repeat(64)),
                1,
            ),
            ("a pinned file missing from the tree is caught", None, 1),
        ] {
            let inputs = Inputs {
                hashes: vec![("f.c".to_string(), digest.clone(), actual)],
                ..Inputs::default()
            };
            assert_eq!(count("", inputs), expected, "{name}");
        }
    }

    #[test]
    fn a_provenance_table_is_read_header_rows_and_all() {
        let digest = "a".repeat(64);
        let other = "c".repeat(64);
        let parsed = provenance_rows(&format!(
            "| file | rev | license | SHA-256 |\n| --- | --- | --- | --- |\n| `blowfish.c` | 1.20 | BSD 3-clause | `{digest}` |\n| `private/blf.h` | 1.8 | BSD 3-clause | `{other}` |\n"
        ));
        assert_eq!(
            parsed,
            vec![
                ("blowfish.c".to_string(), digest),
                ("private/blf.h".to_string(), other)
            ]
        );
    }

    #[test]
    fn build_only_has_no_duplicate_key_and_each_crate_its_list() {
        assert!(duplicate_build_only_keys().is_empty());
        let sizes: Vec<(&str, usize)> = [
            "whelk-speech",
            "linux",
            "whelk-core",
            "whelk-server",
            "whelk-connectors",
            "whelk-tools",
            "whelk-sandbox",
            "whelk-record",
            "whelk-server-client",
            "whelk-acp",
            "whelk-sync-fold",
            "whelk-tui",
            "whelk-cli",
        ]
        .iter()
        .map(|krate| (*krate, build_only(krate).len()))
        .collect();
        assert_eq!(
            sizes,
            vec![
                ("whelk-speech", 42),
                ("linux", 63),
                ("whelk-core", 34),
                ("whelk-server", 93),
                ("whelk-connectors", 33),
                ("whelk-tools", 7),
                ("whelk-sandbox", 0),
                ("whelk-record", 63),
                ("whelk-server-client", 63),
                ("whelk-acp", 93),
                ("whelk-sync-fold", 63),
                ("whelk-tui", 78),
                ("whelk-cli", 78),
            ]
        );
    }

    #[test]
    fn the_version_catalog_reads_only_the_libraries_section() {
        let catalog = "[versions]\nagp = \"8\"\n[libraries]\nandroidx-core = { module = \"x\" }\nokhttp = \"y\"\n\n[plugins]\nkotlin = \"z\"\n";
        assert_eq!(android_packages(catalog), set(&["androidx-core", "okhttp"]));
        assert!(android_packages("[versions]\n").is_empty());
    }

    #[test]
    fn npm_locks_name_each_package_with_its_scope() {
        let lock = r#"{"packages": {"": {}, "node_modules/@koromix/koffi-linux-x64": {}, "node_modules/a/node_modules/b": {}}, "dependencies": {"c": {}}}"#;
        assert_eq!(
            npm_packages(lock),
            set(&["@koromix/koffi-linux-x64", "b", "c"])
        );
        assert!(npm_packages("not json").is_empty());
    }

    #[test]
    fn the_real_tree_is_attributed() {
        let tree = Tree::at(crate::tree::repo_root());
        let outcome = run(&tree, &[]);
        assert!(outcome.ok, "{:#?}", outcome.lines);
    }
}
