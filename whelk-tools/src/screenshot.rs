use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use whelk_core::codec::{base64_encode, Alphabet};
use whelk_core::event::ToolResultPart;
use whelk_sandbox::{default_sandbox, which, CommandSpec, Sandbox};

use crate::{Limits, OutputSink, Tool, ToolError, ToolOutput};

pub struct Screenshot;

impl Screenshot {
    pub const NAME: &'static str = "screenshot";
    const TOOL: &'static str = "xcrun";
    const TIMEOUT_SECS: u64 = 30;

    fn capture(
        &self,
        args: &serde_json::Value,
        workspace: &Path,
        sandbox: &dyn Sandbox,
    ) -> Result<ToolOutput, ToolError> {
        let device = args
            .get("device")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let label = args
            .get("label")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let target = device.unwrap_or("booted");

        let Some(xcrun) = which(Self::TOOL) else {
            return Err(missing_tool_error());
        };

        let out_name = temp_name();
        let out_path = workspace.join(&out_name);
        let _ = std::fs::remove_file(&out_path);
        let spec = CommandSpec::new(xcrun, workspace)
            .args(["simctl", "io", target, "screenshot", &out_name])
            .timeout(Duration::from_secs(Self::TIMEOUT_SECS));
        let output = sandbox.run(&spec).map_err(|error| {
            ToolError::Io(format!(
                "the screenshot command could not start: {error}. Check that Xcode and the iOS simulator are installed on this server."
            ))
        })?;
        if output.timed_out {
            let _ = std::fs::remove_file(&out_path);
            return Err(ToolError::Io(format!(
                "xcrun simctl screenshot did not finish within {} seconds. Check that the simulator responds.",
                Self::TIMEOUT_SECS
            )));
        }
        if !output.success() {
            let _ = std::fs::remove_file(&out_path);
            return Err(ToolError::Io(format!(
                "xcrun simctl could not capture the screen of {target:?}: {}. Boot a simulator with `xcrun simctl boot`, or name a booted device.",
                output.stderr.trim()
            )));
        }
        let png = std::fs::read(&out_path).map_err(|error| {
            ToolError::Io(format!(
                "the screenshot file could not be read: {error}. Check the disk space of the server, and that the simulator wrote the file."
            ))
        });
        let _ = std::fs::remove_file(&out_path);
        Ok(image_output(note(target, label), &png?))
    }
}

impl Tool for Screenshot {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn description(&self) -> &'static str {
        "Capture the screen of a booted iOS or macOS simulator and attach the image. Name a device to pick one simulator. This is an action, so it asks each time."
    }

    fn requires_permission(&self) -> bool {
        true
    }

    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "device": {
                    "type": "string",
                    "description": "The simulator udid or name. Omit it to capture the booted simulator."
                },
                "label": {
                    "type": "string",
                    "description": "A short caption for the capture."
                }
            }
        })
    }

    fn execute(&self, args: &serde_json::Value, workspace: &Path) -> Result<String, ToolError> {
        self.capture(args, workspace, &*default_sandbox())
            .map(|output| output.text)
    }

    fn run(
        &self,
        args: &serde_json::Value,
        workspace: &Path,
        _limits: Limits,
        sandbox: &dyn Sandbox,
        _stream: Option<&OutputSink>,
    ) -> Result<ToolOutput, ToolError> {
        self.capture(args, workspace, sandbox)
    }
}

fn missing_tool_error() -> ToolError {
    ToolError::Io(
        "xcrun is not on this server, so the screenshot tool cannot reach a simulator. Install the Xcode command line tools, then try again."
            .to_string(),
    )
}

fn temp_name() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    format!("whelk-screenshot-{}-{nanos}.png", std::process::id())
}

fn note(target: &str, label: Option<&str>) -> String {
    let subject = if target == "booted" {
        "the booted simulator".to_string()
    } else {
        format!("the simulator {target:?}")
    };
    match label {
        Some(label) => {
            format!("The tool captured the screen of {subject}: {label}. The image is attached.")
        }
        None => format!("The tool captured the screen of {subject}. The image is attached."),
    }
}

pub(crate) fn image_output(note: String, png: &[u8]) -> ToolOutput {
    ToolOutput {
        text: note,
        parts: vec![ToolResultPart::Image {
            media_type: "image/png".to_string(),
            data: base64_encode(png, Alphabet::Standard),
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

    #[test]
    fn the_bytes_become_one_image_part_with_a_png_media_type() {
        let output = image_output(note("booted", None), PNG);
        assert!(output.text.contains("booted simulator"));
        assert_eq!(output.parts.len(), 1);
        match &output.parts[0] {
            ToolResultPart::Image { media_type, data } => {
                assert_eq!(media_type, "image/png");
                assert_eq!(data, &base64_encode(PNG, Alphabet::Standard));
            }
            other => panic!("the part is not an image: {other:?}"),
        }
    }

    #[test]
    fn a_label_names_the_capture_in_the_note() {
        let output = image_output(note("iPhone 17 Pro", Some("the setup screen")), PNG);
        assert!(output.text.contains("iPhone 17 Pro"));
        assert!(output.text.contains("the setup screen"));
    }

    #[test]
    fn a_missing_simulator_tool_names_what_to_install() {
        let why = missing_tool_error().to_string();
        assert!(why.contains("Xcode command line tools"), "{why}");
        assert!(why.contains("xcrun"), "{why}");
    }
}
