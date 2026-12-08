use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

pub struct Tree {
    pub root: PathBuf,
    tracked: OnceLock<Result<Vec<String>, String>>,
}

impl Tree {
    pub fn find() -> Result<Tree, String> {
        let here = std::env::current_dir()
            .map_err(|error| format!("Cannot read the working directory: {error}."))?;
        here.ancestors()
            .find(|dir| dir.join("xtask/Cargo.toml").is_file() && dir.join("scripts").is_dir())
            .map(|dir| Tree::at(dir.to_path_buf()))
            .ok_or_else(|| {
                "xtask runs inside the whelk repository. Change to the repository and run it again."
                    .to_string()
            })
    }

    pub fn at(root: PathBuf) -> Tree {
        Tree {
            root,
            tracked: OnceLock::new(),
        }
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    pub fn read(&self, relative: &str) -> Option<String> {
        std::fs::read_to_string(self.path(relative)).ok()
    }

    pub fn exists(&self, relative: &str) -> bool {
        self.path(relative).exists()
    }

    pub fn tracked(&self) -> Result<&[String], String> {
        self.tracked
            .get_or_init(|| list_tracked(&self.root))
            .as_deref()
            .map_err(Clone::clone)
    }

    pub fn tracked_with(&self, suffix: &str) -> Result<Vec<String>, String> {
        Ok(self
            .tracked()?
            .iter()
            .filter(|path| path.ends_with(suffix))
            .cloned()
            .collect())
    }
}

fn list_tracked(root: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z"])
        .output()
        .map_err(|error| {
            format!("git ls-files could not start: {error}. Install git, then run the gates again.")
        })?;
    if !output.status.success() {
        return Err(format!(
            "git ls-files exited {}: {}. Run the gates inside a git checkout, or run git init and git add -A first.",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let mut paths: Vec<String> = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect();
    paths.sort();
    Ok(paths)
}

#[cfg(test)]
pub fn repo_root() -> PathBuf {
    Tree::find()
        .expect("the tests run inside the whelk repository")
        .root
}
