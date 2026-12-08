use super::{export, invalid, load, Location, Resolved};

const USAGE: &str = "usage: whelk-server stack check [DIR], or whelk-server stack export [DIR]. With no DIR, each reads WHELK_SERVER_STACK_DIR, or ~/.config/whelk/stack.";

pub fn run(args: &[String]) -> i32 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["check"] => check(&Location::from_env()),
        ["check", dir] => check(&Location::at(dir)),
        ["export"] => write_export(&Location::from_env()),
        ["export", dir] => write_export(&Location::at(dir)),
        _ => {
            eprintln!("{USAGE}");
            2
        }
    }
}

fn check(location: &Location) -> i32 {
    match load(location) {
        Ok(stack) => {
            let resolved = Resolved::new(location, &stack, |name| std::env::var(name).ok());
            println!(
                "{}",
                serde_json::to_string_pretty(&resolved.report()).unwrap_or_default()
            );
            0
        }
        Err(problems) => {
            eprintln!("{}", invalid(&location.dir, &problems));
            1
        }
    }
}

fn write_export(location: &Location) -> i32 {
    let export = export(|name| std::env::var(name).ok());
    let written = match export.write(&location.dir) {
        Ok(written) => written,
        Err(why) => {
            eprintln!("{why}");
            return 1;
        }
    };
    let names: Vec<String> = written.iter().map(|p| p.display().to_string()).collect();
    println!("Wrote {}.", names.join(", "));
    if !export.covered.is_empty() {
        println!(
            "A stack file now holds each of these settings, and a stack file wins over the environment: {}.",
            export.covered.join(", ")
        );
        println!(
            "Read the files. Then remove those lines from server.env, and restart Whelk Server."
        );
    }
    for note in &export.notes {
        println!("Not moved: {note}");
    }
    println!("Secrets, ports and paths stay in server.env.");
    if let Err(problems) = load(location) {
        eprintln!("{}", invalid(&location.dir, &problems));
        return 1;
    }
    0
}
