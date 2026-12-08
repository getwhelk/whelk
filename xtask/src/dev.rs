use std::process::{Command, ExitCode};

use crate::tree::Tree;

pub const USAGE: &str = "Usage:
  xtask dev <client> [--print]
    client: apple | android | linux | tui
    --print lists the steps and runs nothing";

#[derive(Debug)]
struct Step {
    label: &'static str,
    dir: &'static str,
    program: &'static str,
    args: &'static [&'static str],
    allow_fail: bool,
}

const SIM: &str = "iPhone 17 Pro";

fn plan(client: &str) -> Result<Vec<Step>, String> {
    let steps = match client {
        "apple" => vec![
            Step {
                label: "build the whelk-core xcframework",
                dir: ".",
                program: "scripts/build-whelk-core-xcframework.sh",
                args: &["debug"],
                allow_fail: false,
            },
            Step {
                label: "generate the Xcode project",
                dir: ".",
                program: "xcodegen",
                args: &["generate"],
                allow_fail: false,
            },
            Step {
                label: "start the mock server",
                dir: ".",
                program: "scripts/mock-server.sh",
                args: &["start"],
                allow_fail: true,
            },
            Step {
                label: "build the app for the simulator",
                dir: ".",
                program: "xcodebuild",
                args: &[
                    "-project",
                    "Whelk.xcodeproj",
                    "-scheme",
                    "Whelk",
                    "-destination",
                    "platform=iOS Simulator,name=iPhone 17 Pro",
                    "-derivedDataPath",
                    "build",
                    "build",
                ],
                allow_fail: false,
            },
            Step {
                label: "open the Simulator",
                dir: ".",
                program: "open",
                args: &["-a", "Simulator"],
                allow_fail: true,
            },
            Step {
                label: "boot the simulator",
                dir: ".",
                program: "xcrun",
                args: &["simctl", "boot", SIM],
                allow_fail: true,
            },
            Step {
                label: "install the app on the simulator",
                dir: ".",
                program: "xcrun",
                args: &[
                    "simctl",
                    "install",
                    "booted",
                    "build/Build/Products/Debug-iphonesimulator/Whelk.app",
                ],
                allow_fail: false,
            },
            Step {
                label: "launch the app",
                dir: ".",
                program: "xcrun",
                args: &["simctl", "launch", "booted", "app.whelk.Whelk"],
                allow_fail: false,
            },
        ],
        "android" => vec![
            Step {
                label: "build the whelk-core .so files",
                dir: ".",
                program: "scripts/build-whelk-core-android.sh",
                args: &[],
                allow_fail: false,
            },
            Step {
                label: "assemble and install the foss debug app",
                dir: "android",
                program: "./gradlew",
                args: &[":app:installFossDebug"],
                allow_fail: false,
            },
            Step {
                label: "launch the app",
                dir: ".",
                program: "adb",
                args: &[
                    "shell",
                    "monkey",
                    "-p",
                    "app.whelk.Whelk",
                    "-c",
                    "android.intent.category.LAUNCHER",
                    "1",
                ],
                allow_fail: false,
            },
        ],
        "linux" => vec![Step {
            label: "build whelk-core and run the GTK client",
            dir: "linux",
            program: "cargo",
            args: &["run", "--bin", "whelk-linux"],
            allow_fail: false,
        }],
        "tui" => vec![Step {
            label: "build whelk-core and run the terminal client",
            dir: ".",
            program: "cargo",
            args: &["run", "--bin", "whelk-tui"],
            allow_fail: false,
        }],
        other => {
            return Err(format!(
            "xtask dev has no client named {other}. The clients are apple, android, linux and tui."
        ))
        }
    };
    Ok(steps)
}

fn shown(step: &Step) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(step.args.len() + 1);
    parts.push(step.program.to_string());
    for arg in step.args {
        if arg.contains(' ') {
            parts.push(format!("'{arg}'"));
        } else {
            parts.push((*arg).to_string());
        }
    }
    let command = parts.join(" ");
    if step.dir == "." {
        command
    } else {
        format!("(cd {}) {command}", step.dir)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum StepOutcome {
    Proceed,
    Skip,
    Stop,
}

fn step_outcome(ran: Result<bool, ()>, allow_fail: bool) -> StepOutcome {
    match ran {
        Ok(true) => StepOutcome::Proceed,
        Ok(false) | Err(()) if allow_fail => StepOutcome::Skip,
        Ok(false) | Err(()) => StepOutcome::Stop,
    }
}

pub fn run(tree: &Tree, args: &[String]) -> ExitCode {
    let Some(client) = args.first().map(String::as_str) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let print_only = args[1..].iter().any(|arg| arg == "--print");
    if let Some(unknown) = args[1..].iter().find(|arg| *arg != "--print") {
        eprintln!("xtask dev does not know the option {unknown}.\n{USAGE}");
        return ExitCode::from(2);
    }
    let steps = match plan(client) {
        Ok(steps) => steps,
        Err(problem) => {
            eprintln!("{problem}");
            return ExitCode::from(2);
        }
    };
    if print_only {
        for step in &steps {
            println!("{}: {}", step.label, shown(step));
        }
        return ExitCode::SUCCESS;
    }
    for step in &steps {
        println!("==> {}: {}", step.label, shown(step));
        let status = Command::new(step.program)
            .args(step.args)
            .current_dir(tree.path(step.dir))
            .status();
        let ran = match &status {
            Ok(exit) => Ok(exit.success()),
            Err(_) => Err(()),
        };
        match step_outcome(ran, step.allow_fail) {
            StepOutcome::Proceed => {}
            StepOutcome::Skip => println!(
                "    {} did not succeed; the step allows this, so dev continues.",
                step.program
            ),
            StepOutcome::Stop => {
                match status {
                    Ok(exit) => eprintln!(
                        "xtask dev {client} stopped: `{}` exited {exit}. Fix the cause and run it again.",
                        shown(step)
                    ),
                    Err(error) => eprintln!(
                        "xtask dev {client} stopped: could not run `{}`: {error}. Install it, or check your PATH.",
                        step.program
                    ),
                }
                return ExitCode::FAILURE;
            }
        }
    }
    println!("xtask dev {client} finished.");
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn programs(client: &str) -> Vec<&'static str> {
        plan(client)
            .unwrap()
            .iter()
            .map(|step| step.program)
            .collect()
    }

    #[test]
    fn each_client_has_a_plan() {
        for client in ["apple", "android", "linux", "tui"] {
            assert!(!plan(client).unwrap().is_empty(), "{client} has no steps");
        }
    }

    #[test]
    fn an_unknown_client_names_the_four() {
        let problem = plan("windows").unwrap_err();
        assert!(
            problem.contains("apple, android, linux and tui"),
            "{problem}"
        );
    }

    #[test]
    fn apple_builds_the_core_then_runs_on_the_simulator() {
        let steps = plan("apple").unwrap();
        assert_eq!(
            steps.first().unwrap().program,
            "scripts/build-whelk-core-xcframework.sh"
        );
        assert_eq!(
            steps.last().unwrap().args,
            &["simctl", "launch", "booted", "app.whelk.Whelk"]
        );
    }

    #[test]
    fn android_builds_the_core_then_installs_the_foss_debug_app() {
        assert_eq!(
            programs("android"),
            vec!["scripts/build-whelk-core-android.sh", "./gradlew", "adb"]
        );
        let steps = plan("android").unwrap();
        assert_eq!(steps[1].args, &[":app:installFossDebug"]);
        assert_eq!(steps[1].dir, "android");
    }

    #[test]
    fn linux_and_tui_run_their_own_binaries() {
        assert_eq!(
            plan("linux").unwrap()[0].args,
            &["run", "--bin", "whelk-linux"]
        );
        assert_eq!(plan("linux").unwrap()[0].dir, "linux");
        assert_eq!(plan("tui").unwrap()[0].args, &["run", "--bin", "whelk-tui"]);
    }

    #[test]
    fn a_failing_step_stops_unless_it_may_fail() {
        assert_eq!(step_outcome(Ok(true), false), StepOutcome::Proceed);
        assert_eq!(step_outcome(Ok(true), true), StepOutcome::Proceed);
        assert_eq!(step_outcome(Ok(false), false), StepOutcome::Stop);
        assert_eq!(step_outcome(Ok(false), true), StepOutcome::Skip);
        assert_eq!(step_outcome(Err(()), false), StepOutcome::Stop);
        assert_eq!(step_outcome(Err(()), true), StepOutcome::Skip);
    }

    #[test]
    fn a_step_with_a_spaced_argument_quotes_it() {
        let steps = plan("apple").unwrap();
        let build = steps
            .iter()
            .find(|step| step.program == "xcodebuild")
            .unwrap();
        assert!(shown(build).contains("'platform=iOS Simulator,name=iPhone 17 Pro'"));
    }
}
