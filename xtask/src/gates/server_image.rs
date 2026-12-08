use std::collections::BTreeSet;

use toml::{Table, Value};

use super::args::plain_run;
use super::Outcome;
use crate::tree::Tree;

const ROOT: &str = "Cargo.toml";
const DOCKERFILE: &str = "whelk-server/Dockerfile";

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run("lint-server-image", args) {
        return Outcome::usage(problem);
    }
    let Some(root_text) = tree.read(ROOT) else {
        return Outcome::fail(vec![format!("{ROOT} is missing.")]);
    };
    let Some(dockerfile) = tree.read(DOCKERFILE) else {
        return Outcome::fail(vec![format!("{DOCKERFILE} is missing.")]);
    };
    let members = match members(&root_text) {
        Ok(members) => members,
        Err(problem) => return Outcome::fail(vec![problem]),
    };
    let copied = copied_sources(&dockerfile);
    Outcome::from_findings(
        missing(&members, &copied),
        "uncopied crate",
        &clean(&members),
    )
}

fn clean(members: &BTreeSet<String>) -> String {
    format!(
        "==> {DOCKERFILE} copies all {} workspace member crates.",
        members.len()
    )
}

fn missing(members: &BTreeSet<String>, copied: &BTreeSet<String>) -> Vec<String> {
    members
        .iter()
        .filter(|member| !copied.contains(top_segment(member)))
        .map(|member| {
            format!(
                "  {DOCKERFILE} does not copy {member}, but {ROOT} lists it as a workspace member. \
                 The server image build loads every member manifest, so it fails without it. \
                 Add `COPY {member} ./{member}`."
            )
        })
        .collect()
}

fn members(root_text: &str) -> Result<BTreeSet<String>, String> {
    let table: Table = root_text
        .parse()
        .map_err(|error| format!("{ROOT} is not valid TOML: {error}."))?;
    let list = table
        .get("workspace")
        .and_then(|workspace| workspace.get("members"))
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{ROOT} has no [workspace] members list."))?;
    Ok(list
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect())
}

fn copied_sources(dockerfile: &str) -> BTreeSet<String> {
    let mut sources = BTreeSet::new();
    for line in dockerfile.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("COPY ") else {
            continue;
        };
        if rest.contains("--from") {
            continue;
        }
        let tokens: Vec<&str> = rest.split_whitespace().collect();
        if tokens.len() < 2 {
            continue;
        }
        for token in &tokens[..tokens.len() - 1] {
            sources.insert(token.to_string());
        }
    }
    sources
}

fn top_segment(member: &str) -> &str {
    member.split('/').next().unwrap_or(member)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT_TEXT: &str = r#"
[workspace]
members = ["whelk-core", "whelk-connectors", "whelk-egress"]
"#;

    fn dockerfile(lines: &[&str]) -> String {
        lines.join("\n")
    }

    #[test]
    fn a_member_the_dockerfile_does_not_copy_is_a_finding() {
        let members = members(ROOT_TEXT).unwrap();
        let copied = copied_sources(&dockerfile(&[
            "COPY whelk-core ./whelk-core",
            "COPY whelk-connectors ./whelk-connectors",
        ]));
        let findings = missing(&members, &copied);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(findings[0].contains("whelk-egress"), "{findings:?}");
    }

    #[test]
    fn a_dockerfile_that_copies_every_member_is_clean() {
        let members = members(ROOT_TEXT).unwrap();
        let copied = copied_sources(&dockerfile(&[
            "COPY rust-toolchain.toml Cargo.toml Cargo.lock ./",
            "COPY whelk-core ./whelk-core",
            "COPY whelk-connectors ./whelk-connectors",
            "COPY whelk-egress ./whelk-egress",
            "COPY --from=build /whelk-server /whelk-server",
        ]));
        assert!(missing(&members, &copied).is_empty());
    }
}
