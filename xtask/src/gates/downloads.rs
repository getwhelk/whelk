use std::process::Command;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use super::args;
use super::pyformat::py_number;
use super::text::{plain, py_split, read_text};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "build-downloads";
const PAGE: &str = "site/docs/install.html";
const HOST: &str = "https://downloads.getwhelk.com";
const CHANNEL: &str = "live";
const USER_AGENT: &str = "whelk-build-downloads";
const OPEN: &str = "<!-- downloads:begin -->";
const CLOSE: &str = "<!-- downloads:end -->";
const TUI_LABELS: [(&str, &str); 2] = [("linux-x86_64", "Linux"), ("macos-universal", "Mac")];

static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    plain(&format!(
        "(?s){}.*?{}",
        regex::escape(OPEN),
        regex::escape(CLOSE)
    ))
});
static LINUX_ON_PAGE: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r"(?s)An AppImage, (?P<version>[^\s\x1c-\x1f]+), for x86_64;.*?curl -fLO (?P<url>[^\s\x1c-\x1f]+)\n.*?The digest is <code>(?P<sha256>[0-9a-f]{64})</code>",
    )
});
static TUI_VERSION_ON_PAGE: LazyLock<Regex> =
    LazyLock::new(|| plain(r"A single binary, (?P<version>.+)\.\n"));
static TUI_ROW_ON_PAGE: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r#"(?s)<p class="label">(?P<label>\w+)</p>\n[\s\x1c-\x1f]*<pre><code>curl -fLO (?P<url>[^\s\x1c-\x1f]+)\n.*?Digest <code>(?P<sha256>[0-9a-f]{64})</code>"#,
    )
});

type Fetch<'a> = &'a dyn Fn(&str) -> Result<Option<Vec<u8>>, String>;

fn fetch(url: &str) -> Result<Option<Vec<u8>>, String> {
    let output = Command::new("curl")
        .args([
            "-sS",
            "-L",
            "--connect-timeout",
            "20",
            "--speed-time",
            "20",
            "--speed-limit",
            "1",
            "-A",
            USER_AGENT,
            "-w",
            "\n%{http_code}",
            url,
        ])
        .output()
        .map_err(|error| format!("{url} could not be reached: curl could not start: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{url} could not be reached: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let mut body = output.stdout;
    let at = body.iter().rposition(|byte| *byte == b'\n').unwrap_or(0);
    let code: u16 = String::from_utf8_lossy(&body[at..])
        .trim()
        .parse()
        .unwrap_or(0);
    body.truncate(at);
    match code {
        404 => Ok(None),
        200..=399 => Ok(Some(body)),
        _ => Err(format!("{url} answered {code}")),
    }
}

fn pointer(kind: &str) -> Result<Value, String> {
    let url = format!("{HOST}/{kind}/{CHANNEL}/latest.json");
    let body = fetch(&url)?.ok_or_else(|| {
        format!("{url} answered 404. The {kind} client's channel pointer is what these commands are built from")
    })?;
    serde_json::from_slice(&body)
        .map_err(|error| format!("{url} did not answer with JSON: {error}"))
}

fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => py_number(number),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        other => other.to_string(),
    }
}

fn field<'a>(table: &'a Value, key: &str) -> Option<&'a Value> {
    table.as_object()?.get(key)
}

fn last_part(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or(url)
}

fn linux_block(latest: &Value) -> Result<String, String> {
    for key in ["url", "sha256", "version"] {
        if field(latest, key).is_none() {
            return Err(format!(
                "linux/{CHANNEL}/latest.json has no {key}, so the download cannot be documented from it"
            ));
        }
    }
    let url = shown(&latest["url"]);
    let name = last_part(&url);
    Ok(format!(
        "          <dt>Linux</dt>
          <dd>An AppImage, {version}, for x86_64; there is no aarch64
          build, no Flatpak and no AUR package today. It needs no install
          and no root: make it executable and run it. Run in place, an
          AppImage registers nothing with the desktop, so a
          <code>whelk://</code> link opens in Whelk and the tray icon draws
          its themed image only once an integrator such as
          <code>appimaged</code> or AppImageLauncher has installed the
          desktop entry and icon the image carries.
          Its web views run in the WebKit sandbox, which needs
          <code>/usr/bin/bwrap</code> and <code>/usr/bin/xdg-dbus-proxy</code>
          on the host, from the <code>bubblewrap</code> and
          <code>xdg-dbus-proxy</code> packages. Each release starts on
          Ubuntu 24.04 before it publishes, and Ubuntu 24.04 is the one
          distribution it is checked on.
          <pre><code>curl -fLO {url}
chmod +x {name}
./{name}</code></pre>
          The digest is <code>{sha256}</code>, and the
          signature beside it is checked the same way the
          <a href=\"#verifying\">verifying</a> section describes. The client is
          native GTK4 on the shared core and holds its own encrypted record.</dd>
",
        version = shown(&latest["version"]),
        sha256 = shown(&latest["sha256"]),
    ))
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::Bool(true)) => true,
    }
}

fn tui_block(latest: &Value) -> Result<String, String> {
    let platforms = field(latest, "platforms");
    if !truthy(platforms) {
        return Err(format!(
            "tui/{CHANNEL}/latest.json has no platforms map. That pointer is written by scripts/channel-pointer.py; a release has to run after that landed before the terminal client can be documented"
        ));
    }
    let platforms = platforms.expect("a truthy map is present");
    let mut rows = Vec::new();
    for (key, label) in TUI_LABELS {
        let entry = field(platforms, key);
        if !truthy(entry) {
            continue;
        }
        let entry = entry.expect("a truthy entry is present");
        let missing: Vec<&str> = ["url", "sha256"]
            .into_iter()
            .filter(|name| field(entry, name).is_none())
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "tui/{CHANNEL}/latest.json's {key} entry has no {}, so the download cannot be documented from it",
                missing.join(" or ")
            ));
        }
        let url = shown(&entry["url"]);
        let name = last_part(&url);
        rows.push(format!(
            "          <p class=\"label\">{label}</p>\n          <pre><code>curl -fLO {url}\nchmod +x {name}\n./{name}</code></pre>\n          <p class=\"note\">Digest <code>{}</code></p>\n",
            shown(&entry["sha256"])
        ));
    }
    if rows.is_empty() {
        return Err(format!(
            "tui/{CHANNEL}/latest.json names no platform this page knows how to document"
        ));
    }
    let version = field(latest, "version").map_or("the current build".to_string(), shown);
    Ok(format!(
        "          <dt>Terminal</dt>
          <dd>A single binary, {version}.
          It holds its own encrypted record, in the format every Whelk
          client reads, and is not a view of a hub. Put it on your path as
          <code>whelk</code>: run it with nothing after it to open the
          client, and <code>whelk help</code> for the commands that pipe,
          such as <code>whelk ask</code>.
          The desktop apps carry it: the Mac app you download directly
          and the Linux AppImage both put it on your path from
          Settings, so the binaries below are for a machine without
          either app.
{}          </dd>
",
        rows.concat()
    ))
}

fn render(linux: &Value, tui: &Value) -> Result<String, String> {
    Ok(format!(
        "{OPEN}\n        <div class=\"note-entry\">\n{}        </div>\n        <div class=\"note-entry\">\n{}        </div>\n        {CLOSE}",
        linux_block(linux)?,
        tui_block(tui)?
    ))
}

fn from_page(block: &str) -> Option<(Value, Value)> {
    let (linux_part, tui_part) = block.split_once("<dt>Terminal</dt>").unwrap_or((block, ""));
    let linux = LINUX_ON_PAGE.captures(linux_part)?;
    let version = TUI_VERSION_ON_PAGE.captures(tui_part)?;
    let mut platforms = Map::new();
    for row in TUI_ROW_ON_PAGE.captures_iter(tui_part) {
        let key = TUI_LABELS
            .iter()
            .find(|(_, label)| *label == &row["label"])
            .map(|(key, _)| *key)?;
        platforms.insert(
            key.to_string(),
            json!({"url": &row["url"], "sha256": &row["sha256"]}),
        );
    }
    Some((
        json!({"version": &linux["version"], "url": &linux["url"], "sha256": &linux["sha256"]}),
        json!({"version": &version["version"], "platforms": platforms}),
    ))
}

fn named_downloads(linux: &Value, tui: &Value) -> Vec<(String, String)> {
    let mut named = vec![(shown(&linux["url"]), shown(&linux["sha256"]))];
    if let Some(platforms) = tui["platforms"].as_object() {
        named.extend(
            platforms
                .values()
                .map(|entry| (shown(&entry["url"]), shown(&entry["sha256"]))),
        );
    }
    named
}

fn check_page(page: &str, get: Fetch) -> Result<Vec<String>, String> {
    let block = BLOCK.find(page).map_or("", |m| m.as_str());
    let parsed = from_page(block)
        .filter(|(linux, tui)| render(linux, tui).is_ok_and(|rendered| rendered == block));
    let Some((linux, tui)) = parsed else {
        return Ok(vec![
            "install.html's download block is not what this script writes. Run xtask build-downloads to write it from the published pointers.".to_string(),
        ]);
    };
    let mut findings = Vec::new();
    for (url, digest) in named_downloads(&linux, &tui) {
        let Some(sidecar) = get(&format!("{url}.sha256"))? else {
            findings.push(format!(
                "install.html names {url}, and no {url}.sha256 is published. Run xtask build-downloads to name a build that is published."
            ));
            continue;
        };
        let text = String::from_utf8_lossy(&sidecar);
        let published = py_split(&text).first().copied().unwrap_or("").to_string();
        if published != digest {
            findings.push(format!(
                "install.html gives {digest} for {url}, and the published digest is {published}. Run xtask build-downloads to name a build with its own digest."
            ));
        }
    }
    Ok(findings)
}

pub fn run(tree: &Tree, raw: &[String]) -> Outcome {
    if let Err(problem) = args::plain_run(GATE, raw) {
        return Outcome::usage(problem);
    }
    let parsed = match args::parse(GATE, raw, &[], &["--check", "--require-pointer"]) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    let page = match read_text(&tree.path(PAGE)) {
        Ok(page) => page,
        Err(problem) => return Outcome::refuse(vec![problem]),
    };
    if !BLOCK.is_match(&page) {
        return Outcome::fail(vec![format!(
            "::error::install.html has no {OPEN} .. {CLOSE} block, so there is nowhere to write the downloads."
        )]);
    }
    let check = parsed.flag("--check");
    let result = if check {
        check_page(&page, &fetch).map(Ok)
    } else {
        pointer("linux")
            .and_then(|linux| pointer("tui").map(|tui| (linux, tui)))
            .and_then(|(linux, tui)| render(&linux, &tui))
            .map(Err)
    };
    let done = match result {
        Ok(done) => done,
        Err(why) => {
            if parsed.flag("--require-pointer") {
                return Outcome::fail(vec![format!(
                    "::error::{why}. This ran with --require-pointer, so the downloads were not read, and a pass would report a page nobody checked."
                )]);
            }
            return Outcome::pass(vec![format!("skipped: {why}. The committed page stands.")]);
        }
    };
    match done {
        Ok(findings) if findings.is_empty() => Outcome::pass(vec![
            "every download the page names is published with the digest the page gives".to_string(),
        ]),
        Ok(findings) => Outcome::fail(
            findings
                .iter()
                .map(|finding| format!("::error::{finding}"))
                .collect(),
        ),
        Err(block) => {
            let written = BLOCK.replace(&page, regex::NoExpand(&block)).into_owned();
            if let Err(error) = std::fs::write(tree.path(PAGE), written) {
                return Outcome::refuse(vec![format!(
                    "{PAGE} cannot be written: {error}. Check its permissions, then run it again."
                )]);
            }
            Outcome::pass(vec![format!("wrote the download block in {PAGE}")])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    fn linux() -> Value {
        json!({
            "version": "2026.10.0-1359",
            "url": format!("{HOST}/linux/beta/2026.10.0-1359/Whelk-2026.10.0-x86_64.AppImage"),
            "sha256": "a".repeat(64),
        })
    }

    fn tui() -> Value {
        json!({
            "version": "2026.10.0-1359",
            "platforms": {
                "linux-x86_64": {"url": format!("{HOST}/tui/beta/2026.10.0-1359/whelk-tui-linux-x86_64"), "sha256": "b".repeat(64)},
                "macos-universal": {"url": format!("{HOST}/tui/beta/2026.10.0-1359/whelk-tui-macos-universal"), "sha256": "c".repeat(64)},
            },
        })
    }

    fn published() -> HashMap<String, Vec<u8>> {
        named_downloads(&linux(), &tui())
            .into_iter()
            .map(|(url, digest)| {
                let name = last_part(&url).to_string();
                (
                    format!("{url}.sha256"),
                    format!("{digest}  {name}\n").into_bytes(),
                )
            })
            .collect()
    }

    fn page() -> String {
        format!(
            "<p>before</p>\n        {}\n<p>after</p>\n",
            render(&linux(), &tui()).unwrap()
        )
    }

    #[test]
    fn the_block_states_each_download() {
        let out = render(&linux(), &tui()).expect("renders");
        assert!(
            out.starts_with(OPEN) && out.trim_end().ends_with(CLOSE),
            "the block is fenced"
        );
        assert!(
            out.contains(&shown(&linux()["url"])) && out.contains(&"a".repeat(64)),
            "the Linux url and digest are stated"
        );
        for (_, entry) in tui()["platforms"].as_object().unwrap() {
            assert!(
                out.contains(&shown(&entry["url"])) && out.contains(&shown(&entry["sha256"])),
                "both terminal binaries are stated with their digests"
            );
        }
        assert!(
            out.contains("2026.10.0-1359"),
            "the build the command downloads is named"
        );
        assert_eq!(
            from_page(&out),
            Some((linux(), tui())),
            "the page reads back as the downloads it names"
        );
    }

    #[test]
    fn a_pointer_without_its_keys_is_refused() {
        let why = tui_block(&json!({"version": "x"}))
            .expect_err("a pointer with no platforms map is refused");
        assert!(
            why.contains("channel-pointer.py"),
            "a pointer with no platforms map names the fix"
        );
        let why = linux_block(&json!({"url": "u", "version": "v"}))
            .expect_err("a pointer with no digest is refused");
        assert!(
            why.contains("sha256"),
            "a pointer with no digest says which key is missing"
        );
    }

    #[test]
    fn the_check_reads_only_what_the_page_names() {
        let asked: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let bucket = |files: HashMap<String, Vec<u8>>| {
            let asked = &asked;
            move |url: &str| -> Result<Option<Vec<u8>>, String> {
                asked.borrow_mut().push(url.to_string());
                Ok(files.get(url).cloned())
            }
        };
        assert!(
            check_page(&page(), &bucket(published()))
                .unwrap()
                .is_empty(),
            "a page whose digests are published passes"
        );
        let mut wanted: Vec<String> = published().into_keys().collect();
        wanted.sort();
        let mut seen = asked.borrow().clone();
        seen.sort();
        assert!(
            seen == wanted && !seen.iter().any(|url| url.contains("latest.json")),
            "the check reads only the files the page names, never a channel pointer"
        );

        let mut later = published();
        later.insert(
            format!("{HOST}/linux/beta/2026.10.0-1400/Whelk-2026.10.0-x86_64.AppImage.sha256"),
            "d".repeat(64).into_bytes(),
        );
        assert!(
            check_page(&page(), &bucket(later)).unwrap().is_empty(),
            "a later beta under its own path leaves the page correct"
        );

        let mut overwritten = published();
        overwritten.insert(
            format!("{}.sha256", shown(&linux()["url"])),
            format!("{}  Whelk-2026.10.0-x86_64.AppImage\n", "e".repeat(64)).into_bytes(),
        );
        let findings = check_page(&page(), &bucket(overwritten)).unwrap();
        assert!(
            findings.len() == 1
                && findings[0].contains(&shown(&linux()["url"]))
                && findings[0].contains(&"e".repeat(64)),
            "a file that changed under a path the page names is a finding"
        );

        let gone: HashMap<String, Vec<u8>> = published()
            .into_iter()
            .filter(|(key, _)| !key.contains("macos"))
            .collect();
        let findings = check_page(&page(), &bucket(gone)).unwrap();
        assert!(
            findings.len() == 1 && findings[0].contains("macos-universal"),
            "a named file that is not published is a finding"
        );

        let edited = page().replace("make it executable", "make it runnable");
        let findings = check_page(&edited, &bucket(published())).unwrap();
        assert!(
            findings.len() == 1 && findings[0].contains("not what this script writes"),
            "a hand edit to the block is a finding"
        );
    }
}
