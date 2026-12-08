use std::ffi::OsString;
use std::process::Command;

use crate::exec::run_to_completion;
use crate::work_user::WorkUser;
use crate::{validate, CommandSpec, Egress, Sandbox, SandboxError, SandboxOutput};

pub struct SeatbeltSandbox;

impl SeatbeltSandbox {
    pub fn new() -> Self {
        SeatbeltSandbox
    }
}

impl Default for SeatbeltSandbox {
    fn default() -> Self {
        Self::new()
    }
}

impl Sandbox for SeatbeltSandbox {
    fn run(&self, spec: &CommandSpec) -> Result<SandboxOutput, SandboxError> {
        let scratch = crate::scratch_for(spec).map_err(|e| SandboxError::Spawn(e.to_string()))?;
        let cmd = match self.command_in(spec, Some(&scratch)) {
            Ok(cmd) => cmd,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&scratch);
                return Err(e);
            }
        };
        let result = run_to_completion(
            cmd,
            spec.stdin.as_deref(),
            spec.timeout,
            spec.on_output.clone(),
            None,
        );
        let _ = std::fs::remove_dir_all(&scratch);
        let mut output = result?;
        output.stderr = strip_sandbox_noise(&output.stderr);
        Ok(output)
    }

    fn command(&self, spec: &CommandSpec) -> Result<Command, SandboxError> {
        self.command_in(spec, None)
    }

    fn command_with_scratch(
        &self,
        spec: &CommandSpec,
        scratch: &std::path::Path,
    ) -> Result<Command, SandboxError> {
        self.command_in(spec, Some(scratch))
    }
}

impl SeatbeltSandbox {
    fn command_in(
        &self,
        spec: &CommandSpec,
        scratch: Option<&std::path::Path>,
    ) -> Result<Command, SandboxError> {
        let workspace = validate(spec)?;
        let user = if spec.work_user {
            crate::work_user::active()
        } else {
            None
        };
        if let Some(user) = user {
            crate::work_user::grant(spec, &workspace, user).map_err(SandboxError::Spawn)?;
        }
        let profile = build_profile(&workspace, scratch, spec, user);
        let env = command_env(spec, &workspace, scratch, user);
        let mut cmd = match user {
            Some(_) => {
                let mut cmd = crate::work_user::wrap(&profile, spec, &env);
                crate::exec::isolate_in_session(&mut cmd);
                cmd
            }
            None => {
                let mut cmd = Command::new("/usr/bin/sandbox-exec");
                cmd.arg("-p")
                    .arg(&profile)
                    .arg(&spec.program)
                    .args(&spec.args)
                    .env_clear()
                    .envs(env);
                crate::exec::isolate(&mut cmd);
                cmd
            }
        };
        cmd.current_dir(crate::working_dir(spec, &workspace)?);
        Ok(cmd)
    }
}

fn command_env(
    spec: &CommandSpec,
    workspace: &std::path::Path,
    scratch: Option<&std::path::Path>,
    user: Option<&WorkUser>,
) -> Vec<(String, OsString)> {
    let tmp = scratch.unwrap_or(workspace);
    let mut env: Vec<(String, OsString)> = Vec::new();
    let mut set = |name: &str, value: OsString| {
        env.retain(|(known, _)| known != name);
        env.push((name.to_string(), value));
    };
    set("PATH", crate::sandbox_path(&path_dirs(spec)).into());
    set("HOME", workspace.into());
    set("TMPDIR", tmp.into());
    set("LANG", "en_US.UTF-8".into());
    if let Some(dev) = developer_tools_dir() {
        set("DEVELOPER_DIR", dev.into());
    }
    if let Some(sdk) = sdk_root() {
        set("SDKROOT", sdk.into());
    }
    for (name, value) in &spec.env {
        if crate::caller_may_set(name) && !name.is_empty() && !name.contains('=') {
            set(name, value.into());
        }
    }
    if let Some(user) = user {
        for (name, value) in crate::work_user::session_env(user, workspace) {
            set(&name, value);
        }
        if !spec.env.iter().any(|(name, _)| name == "GIT_CONFIG_COUNT") {
            for (name, value) in crate::work_user::git_safe_directory(workspace) {
                set(&name, value);
            }
        }
    }
    for (name, value) in crate::egress_env(spec.egress, spec.loopback) {
        set(name, value.into());
    }
    set(
        "JAVA_TOOL_OPTIONS",
        crate::java_tool_options(spec, tmp).into(),
    );
    env
}

const WORK_USER_DENY: &str = "(deny file-write-acl file-write-owner)\n";

const LOOPBACK: &str = "\n(allow network-bind (local ip \"localhost:*\"))\n(allow network-inbound (local ip \"localhost:*\"))\n(allow network-outbound (remote ip \"localhost:*\"))\n";

fn network_rules(egress: Egress) -> String {
    match egress {
        Egress::Denied => DENY_NETWORK.to_string(),
        Egress::Allowed => ALLOW_NETWORK.to_string(),
        Egress::Proxy(port) => proxy_network(port),
    }
}

fn proxy_network(port: u16) -> String {
    let brokers = DENY_NETWORK
        .split_once("(deny network*)\n")
        .map(|(_, rest)| rest)
        .unwrap_or_default();
    format!(
        ";; Egress only to this command's egress proxy on loopback. The proxy admits\n\
         ;; the host names it was given and refuses every other name, so the names\n\
         ;; are checked where a name exists, and the kernel holds everything else.\n\
         (deny network*)\n\
         (allow network-outbound (remote tcp \"localhost:{port}\"))\n\
         {brokers}"
    )
}

const DENY_NETWORK: &str = r#";; No network egress. `(deny network*)` alone only stops the process's own
;; BSD sockets; it can still ask a system hub running outside the sandbox to do
;; the network over XPC or mach, DNS through mDNSResponder and HTTP through
;; nsurlsessiond. The global-names below close that, so the property holds
;; against socket-less brokering. `mach-lookup` stays allowed for non-network
;; services so CoreFoundation-based interpreters still start. This is a
;; denylist, so the residual mach surface is closed completely only by the Apple
;; `container` VM boundary, which is the tracked macOS upgrade behind this trait.
(deny network*)
(deny mach-lookup
    (global-name "com.apple.mDNSResponder")
    (global-name "com.apple.nsurlsessiond")
    (global-name "com.apple.networkserviceproxy")
    (global-name "com.apple.networkserviceproxy-fqdn")
    (global-name "com.apple.nehelper")
    (global-name "com.apple.nesessionmanager")
    (global-name "com.apple.nesessionmanager.content-filter")
    (global-name "com.apple.symptomsd")
    (global-name "com.apple.usymptomsd")
    (global-name "com.apple.dnssd.service")
    (global-name "com.apple.SystemConfiguration.PPPController")
    (global-name "com.apple.SystemConfiguration.NetworkInformation"))"#;

const ALLOW_NETWORK: &str = r#";; Egress opened for this one program, by the operator, because the server it
;; runs exists to reach a service. A host allowlist is not written here:
;; Seatbelt matches literal addresses rather than the names a program resolves.
;; The narrower form is the egress proxy, which checks the name.
(allow network*)
(allow system-socket)"#;

fn strip_sandbox_noise(stderr: &str) -> String {
    stderr
        .lines()
        .filter(|l| !l.contains("sandbox-exec") || !l.contains("deprecated"))
        .collect::<Vec<_>>()
        .join("\n")
}

const MKTEMP_SHIM: &str = r#"#!/bin/sh
d=""; q=""; u=""; prefix=""; with_t=0
while [ $# -gt 0 ]; do
  case "$1" in
    -d) d="-d" ;;
    -q) q="-q" ;;
    -u) u="-u" ;;
    -t) with_t=1; prefix="$2"; shift ;;
    -dt) d="-d"; with_t=1; prefix="$2"; shift ;;
    -t*) with_t=1; prefix="${1#-t}" ;;
    --) shift; break ;;
    -*) exec /usr/bin/mktemp $d $q $u "$@" ;;
    *) break ;;
  esac
  shift
done
base="${TMPDIR:-/tmp}"
if [ "$with_t" = 1 ]; then exec /usr/bin/mktemp $d $q $u "$base/${prefix:-tmp}.XXXXXXXX"; fi
if [ $# -eq 0 ]; then exec /usr/bin/mktemp $d $q $u "$base/tmp.XXXXXXXX"; fi
exec /usr/bin/mktemp $d $q $u "$@"
"#;

const SWIFT_SHIM: &str = r#"#!/bin/sh
real=@REAL_SWIFT@
case "$1" in
  build|test|run|package) ;;
  *) exec "$real" "$@" ;;
esac
sub="$1"
shift
if [ -z "$WHELK_SWIFTPM_CACHE" ]; then
  exec "$real" "$sub" --disable-sandbox "$@"
fi
cache="$WHELK_SWIFTPM_CACHE"
binary_urls() {
  for dir in . .build/checkouts/*; do
    [ -f "$dir/Package.swift" ] || continue
    "$real" package --disable-sandbox --cache-path "$cache" --package-path "$dir" dump-package 2>/dev/null
  done | sed -n 's/^ *"url" : "\(https:[^"]*\.zip\)".*/\1/p' | sort -u
}
fetch_binaries() {
  mkdir -p "$cache/artifacts"
  "$real" package --disable-sandbox --cache-path "$cache" resolve >/dev/null 2>&1
  binary_urls | while read -r url; do
    key=$(printf '%s' "$url" | sed 's/[^A-Za-z0-9]/_/g')
    [ -s "$cache/artifacts/$key" ] && continue
    curl -fsSL --retry 2 -o "$cache/artifacts/$key.part" "$url" && mv "$cache/artifacts/$key.part" "$cache/artifacts/$key"
  done
}
case "$sub" in
  build|test|run) fetch_binaries ;;
  package) [ "$1" = resolve ] || [ "$1" = update ] && fetch_binaries ;;
esac
exec "$real" "$sub" --disable-sandbox --cache-path "$cache" "$@"
"#;

fn shim_dir() -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::OnceLock;
    static DIR: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let shared = crate::work_user::active().is_some();
        let dir = if shared {
            crate::work_user::make_shim_dir().ok()?
        } else {
            crate::make_scratch_dir().ok()?
        };
        let swift = developer_tools_dir()
            .and_then(|dev| real_swift_in(&dev))
            .map(|real| SWIFT_SHIM.replace("@REAL_SWIFT@", &shell_quoted(&real.to_string_lossy())));
        let shims = [("mktemp", Some(MKTEMP_SHIM.to_string())), ("swift", swift)];
        let mut written = Vec::new();
        for (name, text) in shims {
            let Some(text) = text else { continue };
            let shim = dir.join(name);
            std::fs::write(&shim, text).ok()?;
            std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).ok()?;
            written.push(shim);
        }
        if shared {
            crate::work_user::open_for_reading(&written).ok()?;
        }
        dir.canonicalize().ok()
    })
    .clone()
}

fn path_dirs(spec: &CommandSpec) -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = shim_dir().into_iter().collect();
    dirs.extend(spec.path_dirs.iter().cloned());
    if let Some(dev) = developer_tools_dir() {
        for dir in [
            dev.join("Toolchains/XcodeDefault.xctoolchain/usr/bin"),
            dev.join("usr/bin"),
        ] {
            if dir.is_dir() {
                dirs.push(dir);
            }
        }
    }
    dirs
}

fn sdk_root() -> Option<std::path::PathBuf> {
    use std::sync::OnceLock;
    static SDK: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    SDK.get_or_init(|| {
        let out = std::process::Command::new("/usr/bin/xcrun")
            .args(["--sdk", "macosx", "--show-sdk-path"])
            .output()
            .ok()?;
        let path = std::path::PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
        (out.status.success() && path.is_dir()).then_some(path)
    })
    .clone()
}

fn real_swift_in(dev: &std::path::Path) -> Option<std::path::PathBuf> {
    [
        dev.join("Toolchains/XcodeDefault.xctoolchain/usr/bin/swift"),
        dev.join("usr/bin/swift"),
    ]
    .into_iter()
    .find(|swift| swift.is_file())
}

fn shell_quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

fn developer_tools_dir() -> Option<std::path::PathBuf> {
    use std::sync::OnceLock;
    static DEV_DIR: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    DEV_DIR
        .get_or_init(|| {
            let out = std::process::Command::new("/usr/bin/xcode-select")
                .arg("-p")
                .output()
                .ok()?;
            if !out.status.success() {
                return None;
            }
            let path = std::path::PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
            (path.is_absolute() && path.is_dir() && path != std::path::Path::new("/"))
                .then_some(path)
        })
        .clone()
}

fn developer_tools_exec_rule(spec: &CommandSpec) -> String {
    let allows_git = spec
        .allowlist
        .paths()
        .iter()
        .any(|path| path.file_name() == Some(std::ffi::OsStr::new("git")));
    developer_tools_rule(developer_tools_dir().as_deref(), allows_git)
}

fn developer_tools_rule(dev: Option<&std::path::Path>, allows_git: bool) -> String {
    if !allows_git {
        return String::new();
    }
    let Some(dev) = dev else {
        return String::new();
    };
    if !dev.is_absolute() || dev == std::path::Path::new("/") {
        return String::new();
    }
    format!(
        "(allow process-exec (literal \"/usr/bin/xcrun\"))\n(allow process-exec (subpath {}))\n",
        sbpl_string(&dev.to_string_lossy()),
    )
}

fn build_profile(
    workspace: &std::path::Path,
    scratch: Option<&std::path::Path>,
    spec: &CommandSpec,
    user: Option<&WorkUser>,
) -> String {
    let ws = sbpl_string(&workspace.to_string_lossy());
    let user_write: String = user
        .map(|user| crate::work_user::writable_folders(user, workspace))
        .unwrap_or_default()
        .iter()
        .map(|dir| format!("    (subpath {})\n", sbpl_string(&dir.to_string_lossy())))
        .collect();
    let mut network_rules = network_rules(spec.egress);
    if spec.loopback && spec.egress != Egress::Allowed {
        network_rules.push_str(LOOPBACK);
    }

    let mut exec_rules = String::new();
    for path in spec.allowlist.paths() {
        exec_rules.push_str(&format!(
            "(allow process-exec (literal {}))\n",
            sbpl_string(&path.to_string_lossy())
        ));
    }
    exec_rules.push_str(&developer_tools_exec_rule(spec));
    // A detected toolchain's install roots: exec anything under them (a build
    // spawns many helper binaries), added here so `cargo`/`gradle`/`node` under
    // ~/.cargo, ~/.gradle, a mise dir can run (WHK-1108).
    let mut roots_read = String::new();
    let mut cache_write = String::new();
    for dir in spec.cache_dirs.iter().chain(shim_dir().iter()) {
        let p = sbpl_string(&dir.to_string_lossy());
        let shim = shim_dir().as_deref() == Some(dir.as_path());
        if shim || spec.allow_workspace_exec {
            exec_rules.push_str(&format!("(allow process-exec (subpath {p}))\n"));
        }
        roots_read.push_str(&format!("(allow file-read* (subpath {p}))\n"));
    }
    for dir in &spec.cache_dirs {
        cache_write.push_str(&format!(
            "    (subpath {})\n",
            sbpl_string(&dir.to_string_lossy())
        ));
    }
    for root in &spec.read_exec_roots {
        let p = sbpl_string(&root.to_string_lossy());
        exec_rules.push_str(&format!("(allow process-exec (subpath {p}))\n"));
        roots_read.push_str(&format!("(allow file-read* (subpath {p}))\n"));
    }
    // A build or test runs the artifacts it just compiled, which live under the
    // workspace, so exec there when the spec asks (WHK-1108).
    if spec.allow_workspace_exec {
        exec_rules.push_str(&format!(
            "(allow process-exec (subpath {}))\n",
            sbpl_string(&workspace.to_string_lossy())
        ));
    }

    let deny_home = home_deny_rule(std::env::var("HOME").ok());
    let home = std::env::var("HOME").ok();
    let mut ancestors = ancestor_metadata_rule(workspace, home.clone());
    for root in spec.read_exec_roots.iter().chain(&spec.cache_dirs) {
        for rule in ancestor_metadata_rule(root, home.clone()).lines() {
            if !ancestors.lines().any(|known| known == rule) {
                ancestors.push_str(rule);
                ancestors.push('\n');
            }
        }
    }
    let (scratch_read, scratch_write) = match scratch {
        Some(path) => {
            let p = sbpl_string(&path.to_string_lossy());
            let exec = if spec.allow_workspace_exec {
                format!("(allow process-exec (subpath {p}))\n")
            } else {
                String::new()
            };
            (
                format!("(allow file-read* (subpath {p}))\n{exec}"),
                format!("    (subpath {p})\n"),
            )
        }
        None => (String::new(), String::new()),
    };

    format!(
        r#"(version 1)
(deny default)
(allow process-fork)
(allow signal (target self))
(allow signal (target same-sandbox))
(allow sysctl-read)
(allow mach-lookup)
{network_rules}
(allow process-info* (target self))

;; Executable allowlist (kernel-gated). The spec's own paths, plus, when the
;; spec allows git, git, xcodebuild, xcrun and the git-core helpers, which the
;; /usr/bin/git xcrun shim reaches by absolute path.
{exec_rules}
;; Reads: broad (so binaries load), minus the real user home, plus the
;; workspace re-allowed last so it wins even when nested under home, plus
;; read-only metadata on the home ancestors so realpath and lstat resolve a
;; workspace nested under home.
(allow file-read*)
{deny_home}{ancestors}(allow file-read* (subpath {ws}))
{roots_read}{scratch_read}
;; Writes: the workspace, the out-of-tree scratch dir when one is set, plus the
;; standard write-safe devices.
(allow file-write*
    (subpath {ws})
{scratch_write}{cache_write}{user_write}    (literal "/dev/null")
    (literal "/dev/stdout")
    (literal "/dev/stderr")
    (literal "/dev/tty"))
{user_deny}
"#,
        user_deny = if user.is_some() { WORK_USER_DENY } else { "" },
        network_rules = network_rules,
        exec_rules = exec_rules,
        deny_home = deny_home,
        ancestors = ancestors,
        ws = ws,
        roots_read = roots_read,
        scratch_read = scratch_read,
        scratch_write = scratch_write,
        cache_write = cache_write,
        user_write = user_write,
    )
}

/// Reads are `(allow file-read*)` minus the home directory: a tool can read
/// `/etc`, `/private/var` and another user's temp, which is wider than the
/// Linux backend's deny-by-default. The gap is accepted rather than closed
/// with an allowlist, because a Seatbelt read allowlist tight enough to
/// matter breaks the programs the allowlist permits (they load libraries,
/// locales and certificates from paths no list keeps current), and the docs
/// say so (server-api.md §8, RD-980). The container boundary tracked as RD-989
/// is where that narrows.
fn home_deny_rule(home: Option<String>) -> String {
    match home.filter(|h| !h.is_empty()) {
        Some(home) => {
            let canonical = std::fs::canonicalize(&home)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or(home);
            format!("(deny file-read* (subpath {}))\n", sbpl_string(&canonical))
        }
        None => format!(
            "(deny file-read* (subpath {}) (subpath {}))\n",
            sbpl_string("/Users"),
            sbpl_string("/home"),
        ),
    }
}

fn ancestor_metadata_rule(workspace: &std::path::Path, home: Option<String>) -> String {
    let Some(home) = home.filter(|h| !h.is_empty()) else {
        return String::new();
    };
    let home = std::fs::canonicalize(&home).unwrap_or_else(|_| std::path::PathBuf::from(&home));
    let mut out = String::new();
    for ancestor in workspace.ancestors().skip(1) {
        if !ancestor.starts_with(&home) {
            continue;
        }
        out.push_str(&format!(
            "(allow file-read-metadata (literal {}))\n",
            sbpl_string(&ancestor.to_string_lossy())
        ));
    }
    out
}

fn sbpl_string(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    use super::{developer_tools_rule, home_deny_rule, real_swift_in, shell_quoted};

    #[test]
    fn the_swift_shim_finds_swift_in_xcode_and_in_the_command_line_tools() {
        let root = std::env::temp_dir().join(format!("whelk-real-swift-{}", std::process::id()));
        let xcode = root.join("Xcode/Contents/Developer");
        let tools = root.join("CommandLineTools");
        let xcode_swift = xcode.join("Toolchains/XcodeDefault.xctoolchain/usr/bin/swift");
        let tools_swift = tools.join("usr/bin/swift");
        for swift in [&xcode_swift, &tools_swift] {
            std::fs::create_dir_all(swift.parent().unwrap()).unwrap();
            std::fs::write(swift, "").unwrap();
        }

        assert_eq!(real_swift_in(&xcode), Some(xcode_swift));
        assert_eq!(real_swift_in(&tools), Some(tools_swift));
        assert_eq!(real_swift_in(&root.join("missing")), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_shell_quoted_path_survives_spaces_and_quotes() {
        assert_eq!(shell_quoted("/a b/it's"), "'/a b/it'\\''s'");
    }

    #[test]
    fn developer_tools_rule_opens_the_developer_dir_for_exec() {
        // The whole developer dir is exec-opened by subpath, because a build
        // links through the Xcode clang and ld that live under it, not only git
        // and xcodebuild (WHK-1108). git, git-core and xcodebuild are all under
        // this subpath.
        let dev = std::path::Path::new("/Applications/Xcode.app/Contents/Developer");
        let rule = developer_tools_rule(Some(dev), true);
        assert!(
            rule.contains(
                "(allow process-exec (subpath \"/Applications/Xcode.app/Contents/Developer\"))"
            ),
            "{rule}"
        );
        assert!(rule.contains("(literal \"/usr/bin/xcrun\")"), "{rule}");
    }

    #[test]
    fn developer_tools_rule_is_empty_without_git_or_a_valid_dir() {
        let dev = std::path::Path::new("/Applications/Xcode.app/Contents/Developer");
        assert!(developer_tools_rule(Some(dev), false).is_empty());
        assert!(developer_tools_rule(None, true).is_empty());
        assert!(developer_tools_rule(Some(std::path::Path::new("/")), true).is_empty());
        assert!(developer_tools_rule(Some(std::path::Path::new("relative/dir")), true).is_empty());
    }

    #[test]
    fn ancestor_metadata_covers_the_home_ancestors_only() {
        let ws = std::path::Path::new("/Users/alice/Projects/app/ws");
        let rule = super::ancestor_metadata_rule(ws, Some("/Users/alice".to_string()));
        assert!(
            rule.contains("(allow file-read-metadata (literal \"/Users/alice\"))"),
            "{rule}"
        );
        assert!(
            rule.contains("(allow file-read-metadata (literal \"/Users/alice/Projects/app\"))"),
            "{rule}"
        );
        assert!(
            !rule.contains("(literal \"/Users/alice/Projects/app/ws\")"),
            "{rule}"
        );
        assert!(!rule.contains("(literal \"/Users\")"), "{rule}");
    }

    #[test]
    fn home_deny_uses_the_home_path_when_set() {
        let rule = home_deny_rule(Some("/Users/alice".to_string()));
        assert!(rule.contains("deny file-read*"), "{rule}");
        assert!(rule.contains("/Users/alice"), "{rule}");
    }

    #[test]
    fn home_deny_fails_closed_when_home_is_unset() {
        for home in [None, Some(String::new())] {
            let rule = home_deny_rule(home);
            assert!(rule.contains("deny file-read*"), "{rule}");
            assert!(rule.contains("/Users") && rule.contains("/home"), "{rule}");
        }
    }

    #[test]
    fn profile_denies_network_and_its_mach_brokers() {
        let ws = std::path::Path::new("/tmp/ws");
        let spec = crate::CommandSpec::new("/bin/echo", ws);
        let profile =
            super::build_profile(ws, Some(std::path::Path::new("/tmp/scratch")), &spec, None);
        assert!(profile.contains("(deny default)"), "{profile}");
        assert!(profile.contains("(deny network*)"), "{profile}");
        for broker in [
            "com.apple.mDNSResponder",
            "com.apple.nsurlsessiond",
            "com.apple.networkserviceproxy-fqdn",
            "com.apple.symptomsd",
            "com.apple.usymptomsd",
            "com.apple.SystemConfiguration.NetworkInformation",
        ] {
            assert!(profile.contains(broker), "profile must deny {broker}");
        }
    }

    #[test]
    fn the_default_spec_denies_egress() {
        let spec = crate::CommandSpec::new("/bin/echo", "/tmp/ws");
        assert_eq!(spec.egress, crate::Egress::Denied);
    }

    #[test]
    fn a_cache_is_executable_only_when_the_workspace_is() {
        let ws = std::path::Path::new("/tmp/ws");
        let cache = std::path::PathBuf::from("/tmp/cache/ws-1");
        let rule = "(allow process-exec (subpath \"/tmp/cache/ws-1\"))";
        let closed = crate::CommandSpec::new("/bin/echo", ws).cache_dirs(vec![cache.clone()]);
        let profile = super::build_profile(ws, None, &closed, None);
        assert!(!profile.contains(rule), "{profile}");
        assert!(
            profile.contains("(subpath \"/tmp/cache/ws-1\")"),
            "{profile}"
        );

        let open = closed.allow_workspace_exec(true);
        let profile = super::build_profile(ws, None, &open, None);
        assert!(profile.contains(rule), "{profile}");
    }

    #[test]
    fn an_opened_spec_allows_the_network_and_stops_denying_the_brokers() {
        let ws = std::path::Path::new("/tmp/ws");
        let spec = crate::CommandSpec::new("/bin/echo", ws).egress(crate::Egress::Allowed);
        let profile =
            super::build_profile(ws, Some(std::path::Path::new("/tmp/scratch")), &spec, None);
        assert!(profile.contains("(allow network*)"), "{profile}");
        assert!(!profile.contains("(deny network*)"), "{profile}");
        assert!(!profile.contains("com.apple.mDNSResponder"), "{profile}");
    }

    #[test]
    fn a_proxy_spec_opens_the_proxy_port_and_keeps_the_brokers_closed() {
        let ws = std::path::Path::new("/tmp/ws");
        let spec = crate::CommandSpec::new("/bin/echo", ws).egress(crate::Egress::Proxy(4321));
        let profile =
            super::build_profile(ws, Some(std::path::Path::new("/tmp/scratch")), &spec, None);
        assert!(profile.contains("(deny network*)"), "{profile}");
        assert!(
            profile.contains("(allow network-outbound (remote tcp \"localhost:4321\"))"),
            "{profile}"
        );
        assert!(!profile.contains("(allow network*)"), "{profile}");
        assert!(profile.contains("com.apple.mDNSResponder"), "{profile}");
        assert_eq!(
            profile.matches("(allow network").count(),
            1,
            "the proxy port is the one network allowance: {profile}"
        );
    }

    #[test]
    fn opening_egress_opens_nothing_else() {
        let ws = std::path::Path::new("/tmp/ws");
        let scratch = std::path::Path::new("/tmp/scratch");
        let closed = super::build_profile(
            ws,
            Some(scratch),
            &crate::CommandSpec::new("/bin/echo", ws),
            None,
        );
        let open = super::build_profile(
            ws,
            Some(scratch),
            &crate::CommandSpec::new("/bin/echo", ws).egress(crate::Egress::Allowed),
            None,
        );
        for rule in [
            "(deny default)",
            "(allow file-read*)",
            "(allow process-info* (target self))",
        ] {
            assert!(closed.contains(rule) && open.contains(rule), "{rule}");
        }
        assert!(open.contains("(deny file-read*"), "{open}");
        assert_eq!(
            closed.replace(super::DENY_NETWORK, ""),
            open.replace(super::ALLOW_NETWORK, ""),
            "opening egress must change the network block and nothing else"
        );
    }

    fn work_user() -> crate::work_user::WorkUser {
        crate::work_user::WorkUser {
            home: std::path::PathBuf::from("/private/var/_whelkwork"),
            private_dir: std::path::PathBuf::from("/private/var/folders/zz/abc123"),
        }
    }

    #[test]
    fn the_work_user_profile_opens_its_own_folders_and_keeps_the_operator_home_denied() {
        let ws = std::path::Path::new("/tmp/ws");
        let spec = crate::CommandSpec::new("/bin/echo", ws).work_user(true);
        let user = work_user();
        let profile = super::build_profile(ws, None, &spec, Some(&user));
        let own = crate::work_user::session_home(&user, ws);
        assert!(own.starts_with("/private/var/_whelkwork/sessions/"));
        assert!(
            profile.contains(&format!("(subpath \"{}\")", own.display())),
            "{profile}"
        );
        assert!(
            !profile.contains("(subpath \"/private/var/_whelkwork\")"),
            "the shared home root must not be writable: {profile}"
        );
        assert!(
            profile.contains("(subpath \"/private/var/folders/zz/abc123/T\")"),
            "{profile}"
        );
        assert!(
            !profile.contains("(subpath \"/private/var/folders/zz/abc123\")"),
            "{profile}"
        );
        assert!(profile.contains("(deny file-read* (subpath"), "{profile}");
        assert!(
            profile.contains("(deny file-write-acl file-write-owner)"),
            "{profile}"
        );
        let other =
            super::build_profile(std::path::Path::new("/tmp/other"), None, &spec, Some(&user));
        assert!(!other.contains(&own.display().to_string()), "{other}");
        let plain = super::build_profile(ws, None, &spec, None);
        assert!(!plain.contains("_whelkwork"), "{plain}");
        assert!(!plain.contains("file-write-acl"), "{plain}");
    }

    #[test]
    fn the_work_user_profile_refuses_an_acl_change_and_allows_a_mode_change() {
        if !crate::can_start() {
            return;
        }
        let root = std::env::temp_dir().join(format!("whelk-acl-deny-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let ws = root.canonicalize().unwrap();
        std::fs::write(ws.join("f"), "x").unwrap();
        let spec = crate::CommandSpec::new("/bin/sh", &ws).work_user(true);
        let profile = super::build_profile(&ws, None, &spec, Some(&work_user()));
        let out = std::process::Command::new("/usr/bin/sandbox-exec")
            .arg("-p")
            .arg(&profile)
            .args([
                "/bin/sh",
                "-c",
                "chmod +x f && echo mode-ok; chmod +a 'user:nobody allow read' f || echo acl-refused; chmod -N f || echo strip-refused",
            ])
            .current_dir(&ws)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let _ = std::fs::remove_dir_all(&ws);
        assert!(stdout.contains("mode-ok"), "{stdout}");
        assert!(stdout.contains("acl-refused"), "{stdout}");
        assert!(stdout.contains("strip-refused"), "{stdout}");
    }

    #[test]
    fn the_work_user_environment_names_its_home_and_trusts_only_the_workspace_for_git() {
        let ws = std::path::Path::new("/tmp/ws");
        let scratch = std::path::Path::new("/private/tmp/whelk-work-1");
        let spec = crate::CommandSpec::new("/bin/echo", ws)
            .work_user(true)
            .env(vec![
                ("HOME".to_string(), "/Users/operator".to_string()),
                ("GIT_AUTHOR_NAME".to_string(), "Ada".to_string()),
            ]);
        let user = work_user();
        let env = super::command_env(&spec, ws, Some(scratch), Some(&user));
        let value = |name: &str| {
            env.iter()
                .filter(|(known, _)| known == name)
                .map(|(_, value)| value.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        let own = crate::work_user::session_home(&user, ws)
            .to_string_lossy()
            .into_owned();
        assert_eq!(value("HOME"), std::slice::from_ref(&own));
        assert_eq!(value("CFFIXED_USER_HOME"), std::slice::from_ref(&own));
        assert_eq!(value("XDG_CACHE_HOME"), [format!("{own}/.cache")]);
        assert_eq!(value("npm_config_cache"), [format!("{own}/.npm")]);
        assert_eq!(
            value("CLANG_MODULE_CACHE_PATH"),
            [format!("{own}/ModuleCache")]
        );
        assert_eq!(value("TMPDIR"), ["/private/tmp/whelk-work-1"]);
        assert_eq!(value("GIT_AUTHOR_NAME"), ["Ada"]);
        assert_eq!(value("GIT_CONFIG_KEY_0"), ["safe.directory"]);
        assert_eq!(value("GIT_CONFIG_VALUE_0"), ["/tmp/ws"]);

        let plain = super::command_env(&spec, ws, Some(scratch), None);
        assert!(plain
            .iter()
            .any(|(name, value)| name == "HOME" && value == "/tmp/ws"));
        assert!(!plain.iter().any(|(name, _)| name.starts_with("GIT_CONFIG")));
    }

    #[test]
    fn a_work_user_command_reaches_sandbox_exec_through_sudo_with_a_clean_environment() {
        let spec = crate::CommandSpec::new("/bin/echo", "/tmp/ws").arg("hi");
        let env = vec![
            (
                "HOME".to_string(),
                std::ffi::OsString::from("/private/var/_whelkwork"),
            ),
            (
                "TMPDIR".to_string(),
                std::ffi::OsString::from("/private/tmp/s"),
            ),
        ];
        let cmd = crate::work_user::wrap("(version 1)", &spec, &env);
        assert_eq!(cmd.get_program(), "/usr/bin/sudo");
        let args: Vec<String> = cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "-n",
                "-u",
                "_whelkwork",
                "--",
                "/usr/bin/env",
                "-i",
                "HOME=/private/var/_whelkwork",
                "TMPDIR=/private/tmp/s",
                "/usr/bin/sandbox-exec",
                "-p",
                "(version 1)",
                "/bin/echo",
                "hi",
            ]
        );
        assert_eq!(cmd.get_envs().count(), 0);
    }
}
