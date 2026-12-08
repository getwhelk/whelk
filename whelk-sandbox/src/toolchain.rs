//! Detect a workspace's build/test toolchain so a Work session can compile and
//! run the project's own tests. A coding agent that cannot build or test is
//! guessing, not verifying (WHK-1108).
//!
//! The sandbox denies reading the user's home, but modern toolchains install
//! there (`~/.cargo`, mise, `~/.bun`, the Android SDK). dg's call (2026-09-14)
//! is least-privilege auto-carve: detect the toolchain, resolve its binaries
//! from the caller's PATH, and open read and exec on only that toolchain's own
//! install roots. The workspace stays the only writable area, so the agent can
//! run the toolchain but not modify it.

use std::path::{Path, PathBuf};

/// A workspace build/test toolchain, detected from its manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toolchain {
    Rust,
    Node,
    Swift,
    Gradle,
    Python,
}

impl Toolchain {
    fn cache_names(self) -> &'static [&'static str] {
        match self {
            Toolchain::Gradle => &["gradle", "android"],
            Toolchain::Swift => &["swiftpm"],
            Toolchain::Rust | Toolchain::Node | Toolchain::Python => &[],
        }
    }

    /// The executable basenames this toolchain runs. They are resolved against
    /// the caller's PATH so a home-installed toolchain (mise, rustup) is found.
    pub fn programs(self) -> &'static [&'static str] {
        match self {
            Toolchain::Rust => &["cargo", "rustc"],
            Toolchain::Node => &["node", "npm", "pnpm", "yarn", "bun"],
            Toolchain::Swift => &["swift", "xcodebuild", "xcrun"],
            Toolchain::Gradle => &["gradle", "java", "adb"],
            Toolchain::Python => &["python3", "pip3"],
        }
    }

    /// The canonical test command, argv form. The first element is a program
    /// name (resolved against PATH) or a workspace-relative script.
    pub fn test_command(self) -> &'static [&'static str] {
        match self {
            Toolchain::Rust => &["cargo", "test"],
            Toolchain::Node => &["npm", "test"],
            Toolchain::Swift => &["swift", "test"],
            Toolchain::Gradle => &["./gradlew", "test"],
            Toolchain::Python => &["python3", "-m", "pytest"],
        }
    }

    /// The canonical build command, argv form.
    pub fn build_command(self) -> &'static [&'static str] {
        match self {
            Toolchain::Rust => &["cargo", "build"],
            Toolchain::Node => &["npm", "run", "build"],
            Toolchain::Swift => &["swift", "build"],
            Toolchain::Gradle => &["./gradlew", "build"],
            Toolchain::Python => &["python3", "-m", "build"],
        }
    }

    /// Environment variables whose values name an install or cache root this
    /// toolchain reads outside its binary's own prefix. Opened read and exec
    /// when set. Nothing here is written to.
    pub fn root_env_vars(self) -> &'static [&'static str] {
        match self {
            Toolchain::Rust => &["RUSTUP_HOME", "CARGO_HOME"],
            Toolchain::Node => &["NPM_CONFIG_PREFIX"],
            Toolchain::Swift => &["DEVELOPER_DIR"],
            Toolchain::Gradle => &[
                "JAVA_HOME",
                "ANDROID_HOME",
                "ANDROID_SDK_ROOT",
                "GRADLE_USER_HOME",
            ],
            Toolchain::Python => &[],
        }
    }

    /// Install roots relative to the user's home directory, tried when the env
    /// var is unset. The common default layout for each toolchain.
    pub fn home_relative_roots(self) -> &'static [&'static str] {
        match self {
            Toolchain::Rust => &[".cargo", ".rustup"],
            Toolchain::Node => &[],
            Toolchain::Swift => &[],
            Toolchain::Gradle => &[".gradle", "Library/Android/sdk"],
            Toolchain::Python => &[],
        }
    }
}

/// Detect the toolchains a workspace declares. A repo can carry more than one
/// (a Cargo workspace with a Node site), so this returns all that match.
pub fn detect(workspace: &Path) -> Vec<Toolchain> {
    let mut found = Vec::new();
    if workspace.join("Cargo.toml").exists() {
        found.push(Toolchain::Rust);
    }
    if ["package.json", "bun.lock", "bun.lockb", "bunfig.toml"]
        .iter()
        .any(|f| workspace.join(f).exists())
        || has_extension(workspace, "ts")
    {
        found.push(Toolchain::Node);
    }
    if workspace.join("Package.swift").exists() || has_extension(workspace, "xcodeproj") {
        found.push(Toolchain::Swift);
    }
    if [
        "build.gradle",
        "build.gradle.kts",
        "settings.gradle",
        "settings.gradle.kts",
    ]
    .iter()
    .any(|f| workspace.join(f).exists())
    {
        found.push(Toolchain::Gradle);
    }
    if ["pyproject.toml", "setup.py", "requirements.txt"]
        .iter()
        .any(|f| workspace.join(f).exists())
        || has_extension(workspace, "py")
    {
        found.push(Toolchain::Python);
    }
    found
}

pub fn detect_within(workspace: &Path) -> Vec<Toolchain> {
    let mut found = detect(workspace);
    let Ok(entries) = std::fs::read_dir(workspace) else {
        return found;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !path.is_dir() || name.starts_with('.') || SKIPPED_DIRS.contains(&name.as_ref()) {
            continue;
        }
        for toolchain in detect(&path) {
            if !found.contains(&toolchain) {
                found.push(toolchain);
            }
        }
    }
    found
}

const SKIPPED_DIRS: [&str; 3] = ["target", "node_modules", "build"];

pub fn locate(toolchain: Toolchain, name: &str) -> Option<PathBuf> {
    let operator = std::env::var_os("WHELK_TOOLCHAIN_PATH")
        .map(|dirs| std::env::split_paths(&dirs).collect::<Vec<_>>())
        .unwrap_or_default();
    operator
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .or_else(|| crate::which_on_env_path(name))
        .or_else(|| {
            search_dirs(toolchain)
                .into_iter()
                .map(|dir| dir.join(name))
                .find(|candidate| candidate.is_file())
        })
}

fn search_dirs(toolchain: Toolchain) -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = Vec::new();
    for var in toolchain.root_env_vars() {
        if let Some(root) = std::env::var_os(var) {
            dirs.push(PathBuf::from(root).join("bin"));
        }
    }
    if let Some(home) = home.as_deref() {
        for rel in toolchain.home_relative_roots() {
            dirs.push(home.join(rel).join("bin"));
        }
    }
    if let Some(extra) = std::env::var_os("WHELK_TOOLCHAIN_PATH") {
        dirs.extend(std::env::split_paths(&extra));
    }
    dirs.extend(crate::SANDBOX_PATH_DIRS.iter().map(PathBuf::from));
    dirs
}

pub fn bin_dirs_for(toolchains: &[Toolchain]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for &toolchain in toolchains {
        for name in toolchain.programs() {
            if let Some(dir) =
                locate(toolchain, name).and_then(|bin| bin.parent().map(Path::to_path_buf))
            {
                if !dirs.contains(&dir)
                    && !crate::SANDBOX_PATH_DIRS
                        .iter()
                        .any(|system| dir == Path::new(system))
                {
                    dirs.push(dir);
                }
            }
        }
    }
    dirs
}

fn has_extension(dir: &Path, ext: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries
        .filter_map(Result::ok)
        .any(|e| e.path().extension().and_then(|s| s.to_str()) == Some(ext))
}

/// The read and exec roots to open for the toolchains a workspace declares:
/// each resolved binary's install prefix, plus the toolchain's declared env and
/// home-relative roots. Canonicalized, deduplicated, and never the whole home.
pub fn read_exec_roots(workspace: &Path) -> Vec<PathBuf> {
    read_exec_roots_for(&detect(workspace))
}

pub fn read_exec_roots_for(toolchains: &[Toolchain]) -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut roots: Vec<PathBuf> = Vec::new();
    let push = |p: PathBuf, roots: &mut Vec<PathBuf>| {
        if let Ok(c) = p.canonicalize() {
            if c.is_dir() && !is_dangerous_root(&c, home.as_deref()) && !roots.contains(&c) {
                roots.push(c);
            }
        }
    };

    for &toolchain in toolchains {
        for name in toolchain.programs() {
            if let Some(bin) = locate(toolchain, name) {
                // The install prefix is the binary's grandparent: `.cargo/bin/cargo`
                // -> `.cargo`, a mise `.../24.16.0/bin/node` -> `.../24.16.0`.
                if let Some(prefix) = bin.parent().and_then(Path::parent) {
                    push(prefix.to_path_buf(), &mut roots);
                }
            }
        }
        for var in toolchain.root_env_vars() {
            if let Some(val) = std::env::var_os(var) {
                push(PathBuf::from(val), &mut roots);
            }
        }
        if let Some(home) = home.as_deref() {
            for rel in toolchain.home_relative_roots() {
                push(home.join(rel), &mut roots);
            }
        }
    }
    roots
}

/// The environment a detected toolchain needs to find its real install dirs
/// under the sandbox's reset HOME. Passes through the caller's own values of
/// each toolchain's root env vars, and supplies the rustup/cargo defaults so a
/// build finds its toolchains when the operator set nothing (WHK-1108).
pub fn toolchain_env(workspace: &Path) -> Vec<(String, String)> {
    toolchain_env_for(&detect(workspace), workspace)
}

pub fn workspace_cache(workspace: &Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let canonical = workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.to_path_buf());
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    canonical.hash(&mut hasher);
    let name: String = canonical
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(40)
        .collect();
    Some(crate::work_cache_dir()?.join(format!("{name}-{:016x}", hasher.finish())))
}

pub fn cache_dirs_for(toolchains: &[Toolchain], workspace: &Path) -> Vec<PathBuf> {
    let Some(cache) = workspace_cache(workspace) else {
        return Vec::new();
    };
    toolchains
        .iter()
        .flat_map(|toolchain| toolchain.cache_names())
        .filter_map(|name| {
            let dir = cache.join(name);
            std::fs::create_dir_all(&dir).ok()?;
            dir.canonicalize().ok()
        })
        .collect()
}

fn work_env_for(toolchains: &[Toolchain], workspace: &Path) -> Vec<(String, String)> {
    let mut env = Vec::new();
    if toolchains.contains(&Toolchain::Gradle) {
        if let Some(cache) = workspace_cache(workspace) {
            env.push((
                "GRADLE_USER_HOME".to_string(),
                cache.join("gradle").to_string_lossy().into_owned(),
            ));
            env.push((
                "ANDROID_USER_HOME".to_string(),
                cache.join("android").to_string_lossy().into_owned(),
            ));
        }
        env.push((
            "GRADLE_OPTS".to_string(),
            "-Dorg.gradle.daemon=false".to_string(),
        ));
    }
    if toolchains.contains(&Toolchain::Swift) {
        if let Some(cache) = workspace_cache(workspace) {
            env.push((
                "WHELK_SWIFTPM_CACHE".to_string(),
                cache.join("swiftpm").to_string_lossy().into_owned(),
            ));
        }
    }
    env
}

pub fn toolchain_env_for(toolchains: &[Toolchain], workspace: &Path) -> Vec<(String, String)> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut env: Vec<(String, String)> = work_env_for(toolchains, workspace);
    let set = |key: &str, val: String, env: &mut Vec<(String, String)>| {
        if !env.iter().any(|(k, _)| k == key) {
            env.push((key.to_string(), val));
        }
    };
    for &toolchain in toolchains {
        for var in toolchain.root_env_vars() {
            if let Some(val) = std::env::var_os(var) {
                set(var, val.to_string_lossy().into_owned(), &mut env);
            }
        }
        if toolchain == Toolchain::Rust {
            if let Some(home) = home.as_deref() {
                set(
                    "CARGO_HOME",
                    home.join(".cargo").to_string_lossy().into_owned(),
                    &mut env,
                );
                set(
                    "RUSTUP_HOME",
                    home.join(".rustup").to_string_lossy().into_owned(),
                    &mut env,
                );
            }
        }
    }
    env
}

/// A root that would defeat the home-deny by opening the whole home or a
/// filesystem root. The binary-prefix logic cannot produce these for a normal
/// layout, but an env var set to `$HOME` or `/` must never be honored.
fn is_dangerous_root(path: &Path, home: Option<&Path>) -> bool {
    path == Path::new("/") || path.parent().is_none() || home.is_some_and(|h| path == h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_workspace_gets_its_own_cache() {
        let root = std::env::temp_dir().join(format!("whelk-cache-ws-{}", std::process::id()));
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();

        let (Some(cache_a), Some(cache_b)) = (workspace_cache(&a), workspace_cache(&b)) else {
            let _ = std::fs::remove_dir_all(&root);
            return;
        };

        assert_ne!(cache_a, cache_b);
        assert_eq!(workspace_cache(&a), Some(cache_a.clone()));
        let gradle = work_env_for(&[Toolchain::Gradle], &a)
            .into_iter()
            .find(|(key, _)| key == "GRADLE_USER_HOME")
            .map(|(_, value)| PathBuf::from(value))
            .unwrap();
        assert!(gradle.starts_with(&cache_a), "{gradle:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    struct TempWorkspace {
        path: PathBuf,
    }

    impl TempWorkspace {
        fn with(files: &[&str]) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "whelk-toolchain-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed),
            ));
            std::fs::create_dir_all(&path).unwrap();
            for f in files {
                std::fs::write(path.join(f), "").unwrap();
            }
            TempWorkspace { path }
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

    #[test]
    fn a_cargo_manifest_is_rust() {
        let ws = TempWorkspace::with(&["Cargo.toml"]);
        assert_eq!(detect(ws.path()), vec![Toolchain::Rust]);
    }

    #[test]
    fn a_package_json_is_node() {
        let ws = TempWorkspace::with(&["package.json"]);
        assert_eq!(detect(ws.path()), vec![Toolchain::Node]);
    }

    #[test]
    fn a_package_swift_is_swift() {
        let ws = TempWorkspace::with(&["Package.swift"]);
        assert_eq!(detect(ws.path()), vec![Toolchain::Swift]);
    }

    #[test]
    fn a_gradle_build_is_gradle() {
        let ws = TempWorkspace::with(&["build.gradle.kts"]);
        assert_eq!(detect(ws.path()), vec![Toolchain::Gradle]);
    }

    #[test]
    fn a_repo_can_carry_more_than_one() {
        let ws = TempWorkspace::with(&["Cargo.toml", "package.json"]);
        let found = detect(ws.path());
        assert!(found.contains(&Toolchain::Rust));
        assert!(found.contains(&Toolchain::Node));
    }

    #[test]
    fn an_empty_workspace_declares_no_toolchain() {
        let ws = TempWorkspace::with(&[]);
        assert!(detect(ws.path()).is_empty());
        assert!(read_exec_roots(ws.path()).is_empty());
    }

    #[test]
    fn the_whole_home_is_never_a_root() {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        assert!(is_dangerous_root(Path::new("/"), home.as_deref()));
        if let Some(h) = home.as_deref() {
            assert!(is_dangerous_root(h, home.as_deref()));
        }
    }
}
