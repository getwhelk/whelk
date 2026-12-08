use super::args;
use super::text::read_text;
use super::Outcome;
use crate::tree::Tree;

const GATE: &str = "build-account-tokens";
const SOURCE: &str = "site/whelk.css";
const TARGET: &str = "account/src/tokens.rs";
const SELECTORS: [&str; 2] = [":root", "@media (prefers-color-scheme: dark)"];
const REQUIRED: [&str; 11] = [
    "--bg:",
    "--surface:",
    "--fg:",
    "--fg-2:",
    "--accent:",
    "--accent-text:",
    "--hairline:",
    "--hairline-emphasis:",
    "--display:",
    "--ui:",
    "--mono:",
];

fn block<'a>(css: &'a str, selector: &str) -> Result<&'a str, String> {
    let start = css
        .find(&format!("{selector} {{"))
        .ok_or_else(|| format!("whelk.css: no `{selector}` block found."))?;
    let open_at = start
        + css[start..]
            .find('{')
            .expect("the selector ends in a brace");
    let mut depth = 0;
    for (index, byte) in css.bytes().enumerate().skip(open_at) {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(css[open_at + 1..index].trim_matches('\n'));
                }
            }
            _ => {}
        }
    }
    Err(format!("whelk.css: `{selector}` block is not closed."))
}

fn render(css: &str) -> Result<String, String> {
    let mut parts = Vec::new();
    for selector in SELECTORS {
        parts.push(format!("{selector} {{\n{}\n}}", block(css, selector)?));
    }
    let tokens = parts.join("\n\n");
    if tokens.contains("\"#") {
        return Err(
            "whelk.css: a token block contains `\"#`, which would end the raw string in tokens.rs. Rewrite the comment without it."
                .to_string(),
        );
    }
    Ok(format!("pub const TOKENS: &str = r#\"\n{tokens}\n\"#;\n"))
}

pub fn run(tree: &Tree, raw: &[String]) -> Outcome {
    let parsed = match args::parse(GATE, raw, &[], &["--check"]) {
        Ok(parsed) => parsed,
        Err(problem) => return Outcome::usage(problem),
    };
    let rendered = match read_text(&tree.path(SOURCE)).and_then(|css| render(&css)) {
        Ok(rendered) => rendered,
        Err(why) => return Outcome::refuse(vec![why]),
    };
    if let Some(required) = REQUIRED.iter().find(|name| !rendered.contains(*name)) {
        return Outcome::refuse(vec![format!(
            "generated tokens are missing `{required}`, so the account page would render wrongly. Read whelk.css's :root block."
        )]);
    }
    if parsed.flag("--check") {
        let current = read_text(&tree.path(TARGET)).unwrap_or_default();
        if current != rendered {
            return Outcome::refuse(vec![
                format!("{TARGET} is stale."),
                format!("`{SOURCE}` changed and the account service's copy was not regenerated, so the two would ship different identities."),
                format!("Run: xtask {GATE}"),
            ]);
        }
        return Outcome::pass(vec![format!("{TARGET} is current.")]);
    }
    if let Err(error) = std::fs::write(tree.path(TARGET), &rendered) {
        return Outcome::refuse(vec![format!(
            "{TARGET} cannot be written: {error}. Check its permissions, then run it again."
        )]);
    }
    Outcome::pass(vec![format!("wrote {TARGET} from {SOURCE}")])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_brace_counted() {
        let css = ":root {\n  --a: 1; /* { } */\n}\n@media (prefers-color-scheme: dark) {\n  :root { --a: 2; }\n}\n";
        assert_eq!(block(css, ":root").expect("found"), "  --a: 1; /* { } */");
        assert_eq!(
            block(css, "@media (prefers-color-scheme: dark)").expect("found"),
            "  :root { --a: 2; }"
        );
        assert!(block(css, ".x").is_err());
        assert!(block(":root { --a: 1;", ":root").is_err());
        assert!(render(":root { a: \"#x }\n@media (prefers-color-scheme: dark) {}").is_err());
        assert!(render(":root { a: `x` }\n@media (prefers-color-scheme: dark) {}").is_ok());
    }
}
