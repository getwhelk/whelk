mod dev;
mod gates;
mod module_key;
mod tree;

use std::process::ExitCode;
use std::time::Instant;

use tree::Tree;

const USAGE: &str = "Usage:
  xtask gates                 run every gate at once
  xtask <gate> [args]         run one gate
  xtask list                  name every gate
  xtask dev <client> [--print] build the core and run one client app, or list the steps
  xtask module-key new --out <dir>
                              make an Enterprise module key pair, print its table entry
  xtask module-sign --key <private> --kid <kid> <module-file>
                              write <module-file>.sig for the Enterprise load gate";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("module-key") => return module_key::run_key(&args[1..]),
        Some("module-sign") => return module_key::run_sign(&args[1..]),
        _ => {}
    }
    let tree = match Tree::find() {
        Ok(tree) => tree,
        Err(problem) => {
            eprintln!("{problem}");
            return ExitCode::from(2);
        }
    };
    match args.first().map(String::as_str) {
        Some("gates") => run_all(&tree),
        Some("list") => {
            for gate in gates::ALL {
                println!("{}", gate.name);
            }
            ExitCode::SUCCESS
        }
        Some("dev") => dev::run(&tree, &args[1..]),
        Some(name) => match gates::ALL.iter().find(|gate| gate.name == name) {
            Some(gate) => {
                let outcome = (gate.run)(&tree, &args[1..]);
                outcome.print();
                outcome.code()
            }
            None => {
                eprintln!("xtask has no gate named {name}. Run `xtask list` to see each name.");
                ExitCode::from(2)
            }
        },
        None => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn run_all(tree: &Tree) -> ExitCode {
    let started = Instant::now();
    let outcomes: Vec<(&str, gates::Outcome)> = std::thread::scope(|scope| {
        let running: Vec<_> = gates::ALL
            .iter()
            .filter(|gate| gate.in_gates)
            .map(|gate| {
                let args: Vec<String> = gate.gate_args.iter().map(|arg| arg.to_string()).collect();
                (gate.name, scope.spawn(move || (gate.run)(tree, &args)))
            })
            .collect();
        running
            .into_iter()
            .map(|(name, handle)| {
                let outcome = handle.join().unwrap_or_else(|_| {
                    gates::Outcome::fail(vec![format!(
                        "{name} panicked. Run `xtask {name}` to see why."
                    )])
                });
                (name, outcome)
            })
            .collect()
    });
    let mut failed = 0;
    for (name, outcome) in &outcomes {
        if outcome.ok {
            println!("  {name} ok");
        } else {
            failed += 1;
            println!("\x1b[31m  {name}\x1b[0m");
            let lines: Vec<&String> = outcome.lines.iter().chain(&outcome.errors).collect();
            for line in &lines[lines.len().saturating_sub(12)..] {
                println!("{line}");
            }
        }
    }
    println!(
        "{} gate(s), {failed} failed, in {:.1}s.",
        outcomes.len(),
        started.elapsed().as_secs_f64()
    );
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
