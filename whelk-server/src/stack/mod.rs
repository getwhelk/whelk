mod command;
mod export;
mod files;
mod report;
pub mod rungs;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub use command::run as command;
pub use export::{export, Export};
pub use files::{Files, Harness, Harnesses, Setting};
pub use report::Resolved;

pub const DIR_SETTING: &str = "STACK_DIR";
pub const VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackError {
    pub file: String,
    pub key: String,
    pub problem: String,
    pub fix: String,
}

impl StackError {
    pub fn new(file: &str, key: &str, problem: impl Into<String>, fix: impl Into<String>) -> Self {
        StackError {
            file: file.to_string(),
            key: key.to_string(),
            problem: problem.into(),
            fix: fix.into(),
        }
    }

    pub fn version(file: &str, version: u64) -> Self {
        StackError::new(
            file,
            "version",
            format!("version {version} is not one this server reads"),
            format!("Write \"version\": {VERSION}, or update Whelk Server."),
        )
    }
}

impl std::fmt::Display for StackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: {}: {}. {}.",
            self.file,
            self.key,
            self.problem.trim_end_matches('.'),
            self.fix.trim_end_matches('.')
        )
    }
}

fn listing(problems: &[StackError]) -> String {
    problems
        .iter()
        .map(|problem| format!("  {problem}"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn refusal(dir: &Path, problems: &[StackError]) -> String {
    format!(
        "refusing to start: the agent stack in {} is not valid, and the server starts only on a stack that it can read whole. Fix each line below, check the stack with `whelk server stack check`, then start the server again.\n{}",
        dir.display(),
        listing(problems)
    )
}

pub fn invalid(dir: &Path, problems: &[StackError]) -> String {
    format!(
        "the agent stack in {} is not valid. Fix each line below:\n{}",
        dir.display(),
        listing(problems)
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub dir: PathBuf,
    pub named_by: Option<String>,
}

impl Location {
    pub fn from_env() -> Self {
        let name = format!("WHELK_SERVER_{DIR_SETTING}");
        let named = std::env::var(&name)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        match named {
            Some(value) => Location {
                dir: PathBuf::from(value),
                named_by: Some(name),
            },
            None => Location {
                dir: default_dir(std::env::var("HOME").ok()),
                named_by: None,
            },
        }
    }

    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Location {
            dir: dir.into(),
            named_by: Some("the command line".to_string()),
        }
    }
}

pub fn default_dir(home: Option<String>) -> PathBuf {
    home.map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config/whelk/stack")
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stack {
    pub files: Files,
    pub table: Option<rungs::RungTable>,
}

pub fn load(location: &Location) -> Result<Stack, Vec<StackError>> {
    let dir = &location.dir;
    let shown = dir.display().to_string();
    if !dir.exists() {
        return match &location.named_by {
            None => Ok(Stack::default()),
            Some(named_by) => Err(vec![StackError::new(
                &shown,
                named_by,
                "the directory does not exist",
                "Create it, or write it from server.env with `whelk server stack export`, or unset the setting to use no stack files",
            )]),
        };
    }
    if !dir.is_dir() {
        return Err(vec![StackError::new(
            &shown,
            location
                .named_by
                .as_deref()
                .unwrap_or("the stack directory"),
            "the path is a file, not a directory",
            "Name a directory that holds the stack files",
        )]);
    }
    if files::anyone_can_write(dir) {
        return Err(vec![StackError::new(
            &shown,
            "the stack directory",
            "any user on this machine can write it, and the stack names the programs that the server runs",
            format!("Run chmod o-w {shown}"),
        )]);
    }
    let (files, mut problems) = Files::read(dir);
    let table = match files
        .rungs
        .as_ref()
        .map(|file| rungs::RungTable::builtin().with(file))
    {
        Some(Ok(table)) => Some(table),
        Some(Err(found)) => {
            problems.extend(found);
            None
        }
        None => None,
    };
    if problems.is_empty() {
        Ok(Stack { files, table })
    } else {
        Err(problems)
    }
}

static INSTALLED: OnceLock<Resolved> = OnceLock::new();

pub fn install(resolved: Resolved) {
    rungs::install(resolved.table.clone());
    let _ = INSTALLED.set(resolved);
}

pub fn installed() -> Option<&'static Resolved> {
    INSTALLED.get()
}

pub fn apply(resolved: &Resolved) {
    for shadow in &resolved.shadowed {
        crate::log_warn!("{shadow}");
    }
    for setting in &resolved.settings {
        match &setting.value {
            Some(value) => std::env::set_var(&setting.env, value),
            None => std::env::remove_var(&setting.env),
        }
    }
}

pub fn report() -> serde_json::Value {
    match installed() {
        Some(resolved) => resolved.report(),
        None => Resolved::new(&Location::from_env(), &Stack::default(), |name| {
            std::env::var(name).ok()
        })
        .report(),
    }
}

pub fn owner_of(env: &str) -> Option<(&'static str, String, PathBuf)> {
    let resolved = installed()?;
    resolved
        .settings
        .iter()
        .find(|setting| setting.env == env)
        .map(|setting| (setting.file, setting.key.clone(), resolved.dir.clone()))
}
