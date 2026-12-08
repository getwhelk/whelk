use std::collections::BTreeMap;
use std::path::Path;

use super::args::plain_run;
use super::text::{plain, read_text};
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "lint-settings-keys";

const RUST: [(&str, &str, &str); 2] = [
    (
        "appearance",
        "whelk-core/src/appearance.rs",
        r#"pub const APPEARANCE_KEY:\s*&str\s*=\s*"(?P<value>[^"]+)""#,
    ),
    (
        "defaultSystemPrompt",
        "whelk-record/src/store.rs",
        r#"pub const DEFAULT_SYSTEM_PROMPT_KEY:\s*&str\s*=\s*"(?P<value>[^"]+)""#,
    ),
];

type Patterns = [(&'static str, &'static str); 2];

const CLIENTS: [(&str, &str, Patterns); 2] = [
    (
        "Apple",
        "Whelk/WhelkApp.swift",
        [
            (
                "appearance",
                r#"static let appearance = "(?P<value>[^"]*)""#,
            ),
            (
                "defaultSystemPrompt",
                r#"static let defaultSystemPrompt = "(?P<value>[^"]*)""#,
            ),
        ],
    ),
    (
        "Android",
        "android/app/src/main/kotlin/app/whelk/settings/WhelkSettings.kt",
        [
            ("appearance", r#"const val APPEARANCE = "(?P<value>[^"]*)""#),
            (
                "defaultSystemPrompt",
                r#"const val DEFAULT_PROMPT = "(?P<value>[^"]*)""#,
            ),
        ],
    ),
];

type Keys = BTreeMap<String, String>;
type ClientKeys = BTreeMap<String, BTreeMap<String, Option<String>>>;

pub fn run(tree: &Tree, args: &[String]) -> Outcome {
    if let Err(problem) = plain_run(GATE, args) {
        return Outcome::usage(problem);
    }
    let read = read_rust(&tree.root).and_then(|rust| Ok((rust, read_clients(&tree.root)?)));
    let (rust, clients) = match read {
        Ok(both) => both,
        Err(problem) => return Outcome::refuse(vec![problem]),
    };
    let problems = findings(&rust, &clients);
    if problems.is_empty() {
        return Outcome::pass(vec![
            "every client stores the appearance and the default prompt under the core's key"
                .to_string(),
        ]);
    }
    Outcome::fail(
        problems
            .into_iter()
            .map(|problem| format!("::error::{problem}"))
            .collect(),
    )
}

fn value(text: &str, pattern: &str) -> Option<String> {
    plain(pattern)
        .captures(text)
        .map(|hit| hit["value"].to_string())
}

fn read_rust(root: &Path) -> Result<Keys, String> {
    let mut keys = Keys::new();
    for (name, relative, pattern) in RUST {
        let path = root.join(relative);
        let text = read_text(&path)?;
        let found = value(&text, pattern).ok_or_else(|| {
            format!(
                "::error::{} no longer declares the {name} key where this gate reads it. \
                 Point the gate at the new home rather than deleting the check.",
                path.file_name()
                    .map(|it| it.to_string_lossy().into_owned())
                    .unwrap_or_default()
            )
        })?;
        keys.insert(name.to_string(), found);
    }
    Ok(keys)
}

fn read_clients(root: &Path) -> Result<ClientKeys, String> {
    let mut out = ClientKeys::new();
    for (client, relative, patterns) in CLIENTS {
        let text = read_text(&root.join(relative))?;
        let found = patterns
            .iter()
            .map(|(name, pattern)| (name.to_string(), value(&text, pattern)))
            .collect();
        out.insert(client.to_string(), found);
    }
    Ok(out)
}

fn findings(rust: &Keys, clients: &ClientKeys) -> Vec<String> {
    let mut out = Vec::new();
    for (client, keys) in clients {
        for (name, wanted) in rust {
            match keys.get(name).cloned().flatten() {
                None => out.push(format!(
                    "{client} names no {name} key where this gate reads it, so \
                     nothing was compared against the core's \"{wanted}\"."
                )),
                Some(found) if &found != wanted => out.push(format!(
                    "{client} stores {name} under \"{found}\" and the core reads \
                     \"{wanted}\". A key that does not match reads nothing, so a \
                     choice a person made does not survive and does not cross \
                     between clients."
                )),
                Some(_) => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn repository() -> PathBuf {
        crate::tree::repo_root()
    }

    fn agreed(rust: &Keys) -> ClientKeys {
        CLIENTS
            .iter()
            .map(|(client, _, _)| {
                (
                    client.to_string(),
                    rust.iter()
                        .map(|(name, value)| (name.clone(), Some(value.clone())))
                        .collect(),
                )
            })
            .collect()
    }

    #[test]
    fn both_keys_are_read_out_of_the_rust_that_owns_them() {
        let rust = read_rust(&repository()).expect("the core declares both keys");
        let expected: Keys = [
            ("appearance", "appearance"),
            ("defaultSystemPrompt", "defaultSystemPrompt"),
        ]
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
        assert_eq!(rust, expected);
    }

    #[test]
    fn quiet_when_every_client_stores_the_same_key() {
        let rust = read_rust(&repository()).expect("the core declares both keys");
        assert!(findings(&rust, &agreed(&rust)).is_empty());
    }

    #[test]
    fn loud_when_one_client_renames_a_key_and_it_names_that_client() {
        let rust = read_rust(&repository()).expect("the core declares both keys");
        let mut drifted = agreed(&rust);
        drifted
            .get_mut("Android")
            .expect("Android")
            .insert("appearance".to_string(), Some("APPEARANCE".to_string()));
        let loud = findings(&rust, &drifted);
        assert_eq!(loud.len(), 1);
        assert!(loud[0].contains("Android stores appearance under \"APPEARANCE\""));
    }

    #[test]
    fn a_key_this_gate_cannot_find_is_a_finding_rather_than_a_pass() {
        let rust = read_rust(&repository()).expect("the core declares both keys");
        let mut missing = agreed(&rust);
        missing
            .get_mut("Apple")
            .expect("Apple")
            .insert("defaultSystemPrompt".to_string(), None);
        let found = findings(&rust, &missing);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("nothing was compared"));
    }

    #[test]
    fn and_the_committed_clients_agree_with_the_core() {
        let root = repository();
        let rust = read_rust(&root).expect("the core declares both keys");
        let clients = read_clients(&root).expect("the clients read");
        assert!(findings(&rust, &clients).is_empty());
    }
}
