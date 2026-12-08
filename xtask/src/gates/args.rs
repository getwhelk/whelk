pub struct Parsed {
    values: Vec<(String, String)>,
    flags: Vec<String>,
}

impl Parsed {
    pub fn value(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(flag, _)| flag == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|flag| flag == name)
    }
}

pub fn parse(
    gate: &str,
    args: &[String],
    value_flags: &[&str],
    bool_flags: &[&str],
) -> Result<Parsed, String> {
    let mut parsed = Parsed {
        values: Vec::new(),
        flags: Vec::new(),
    };
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        if value_flags.contains(&name) {
            let value = match inline {
                Some(value) => value,
                None => {
                    index += 1;
                    args.get(index).cloned().ok_or_else(|| {
                        format!(
                            "xtask {gate}: {name} needs a value. Run it as `xtask {gate} {name} <value>`."
                        )
                    })?
                }
            };
            parsed.values.push((name.to_string(), value));
        } else if bool_flags.contains(&name) && inline.is_none() {
            parsed.flags.push(name.to_string());
        } else {
            return Err(unknown(gate, arg, value_flags, bool_flags));
        }
        index += 1;
    }
    Ok(parsed)
}

fn unknown(gate: &str, arg: &str, value_flags: &[&str], bool_flags: &[&str]) -> String {
    let mut known: Vec<String> = value_flags
        .iter()
        .map(|flag| format!("{flag} <value>"))
        .collect();
    known.extend(bool_flags.iter().map(|flag| flag.to_string()));
    if known.is_empty() {
        return format!(
            "xtask {gate} takes no arguments, and it was given {arg}. Run it with none."
        );
    }
    format!(
        "xtask {gate} does not take {arg}. It takes {}. Run it again with one of those.",
        known.join(", ")
    )
}

pub fn self_test_moved(gate: &str) -> String {
    format!(
        "xtask {gate} has no --self-test. Its cases are cargo tests now: run `cargo test --release` in xtask/."
    )
}

pub fn plain_run(gate: &str, args: &[String]) -> Result<(), String> {
    if args.iter().any(|arg| arg == "--self-test") {
        return Err(self_test_moved(gate));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn values_flags_and_refusals() {
        let parsed = parse(
            "g",
            &strings(&["--print", "apple", "--x=1", "--on"]),
            &["--print", "--x"],
            &["--on"],
        )
        .expect("known arguments parse");
        assert_eq!(parsed.value("--print"), Some("apple"));
        assert_eq!(parsed.value("--x"), Some("1"));
        assert!(parsed.flag("--on"));
        assert!(parse("g", &strings(&["--print"]), &["--print"], &[]).is_err());
        assert!(parse("g", &strings(&["--nope"]), &["--print"], &[]).is_err());
        assert!(parse("g", &strings(&["x"]), &[], &[]).is_err());
        assert!(plain_run("g", &strings(&["--self-test"])).is_err());
        assert!(plain_run("g", &strings(&["--other"])).is_ok());
    }
}
