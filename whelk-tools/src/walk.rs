use crate::{resolve_in_workspace, ToolError};
use ignore::overrides::{Override, OverrideBuilder};
use ignore::types::{Types, TypesBuilder};
use std::path::{Path, PathBuf};

pub struct Filters<'a> {
    pub path: &'a str,
    pub glob: Option<&'a str>,
    pub file_type: Option<&'a str>,
}

pub struct WorkspaceFiles {
    pub base: PathBuf,
    target: PathBuf,
    glob: Option<Override>,
    types: Option<Types>,
}

impl WorkspaceFiles {
    pub fn new(workspace: &Path, filters: &Filters) -> Result<Self, ToolError> {
        let target = resolve_in_workspace(workspace, filters.path)?;
        if !target.exists() {
            return Err(ToolError::NotFound(filters.path.to_string()));
        }
        let base = workspace
            .canonicalize()
            .unwrap_or_else(|_| workspace.to_path_buf());
        let glob = filters
            .glob
            .map(|pattern| glob_matcher(&base, pattern))
            .transpose()?;
        let types = filters.file_type.map(type_matcher).transpose()?;
        Ok(WorkspaceFiles {
            base,
            target,
            glob,
            types,
        })
    }

    pub fn relative<'p>(&self, path: &'p Path) -> std::path::Display<'p> {
        path.strip_prefix(&self.base).unwrap_or(path).display()
    }

    pub fn files(&self) -> Box<dyn Iterator<Item = PathBuf> + '_> {
        if self.target.is_file() {
            return Box::new(
                Some(self.target.clone())
                    .into_iter()
                    .filter(|path| self.wanted(path)),
            );
        }
        let target = self.target.clone();
        let walk = ignore::WalkBuilder::new(&self.base)
            .parents(false)
            .git_global(false)
            .require_git(false)
            .sort_by_file_name(|a, b| a.cmp(b))
            .filter_entry(move |entry| {
                let path = entry.path();
                let on_route = target.starts_with(path) || path.starts_with(&target);
                on_route && !is_cache_dir(entry)
            })
            .build()
            .flatten()
            .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
            .map(ignore::DirEntry::into_path)
            .filter(move |path| path.starts_with(&self.target) && self.wanted(path));
        Box::new(walk)
    }

    fn wanted(&self, path: &Path) -> bool {
        let glob_ok = self
            .glob
            .as_ref()
            .is_none_or(|glob| glob.matched(path, false).is_whitelist());
        let type_ok = self
            .types
            .as_ref()
            .is_none_or(|types| types.matched(path, false).is_whitelist());
        glob_ok && type_ok
    }
}

fn is_cache_dir(entry: &ignore::DirEntry) -> bool {
    entry.file_type().is_some_and(|t| t.is_dir()) && entry.path().join("CACHEDIR.TAG").is_file()
}

fn glob_matcher(base: &Path, pattern: &str) -> Result<Override, ToolError> {
    let mut builder = OverrideBuilder::new(base);
    builder
        .add(pattern)
        .map_err(|e| ToolError::InvalidArguments(format!("glob {pattern:?} is not valid: {e}")))?;
    builder
        .build()
        .map_err(|e| ToolError::InvalidArguments(format!("glob {pattern:?} is not valid: {e}")))
}

fn type_matcher(name: &str) -> Result<Types, ToolError> {
    let mut builder = TypesBuilder::new();
    builder.add_defaults().select(name);
    builder.build().map_err(|_| {
        ToolError::InvalidArguments(format!(
            "type {name:?} is not a known file type. Use a name such as rust, swift, kotlin, py, js, ts, md or toml, or use glob instead."
        ))
    })
}
