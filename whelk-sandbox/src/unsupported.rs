use crate::{CommandSpec, Sandbox, SandboxError, SandboxOutput};

pub struct UnsupportedSandbox;

impl Sandbox for UnsupportedSandbox {
    fn run(&self, _spec: &CommandSpec) -> Result<SandboxOutput, SandboxError> {
        Err(unsupported())
    }

    fn command(&self, _spec: &CommandSpec) -> Result<std::process::Command, SandboxError> {
        Err(unsupported())
    }
}

fn unsupported() -> SandboxError {
    SandboxError::Unsupported(format!(
        "no sandbox backend for target_os `{}`",
        std::env::consts::OS
    ))
}
