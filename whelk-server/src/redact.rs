use regex::Regex;
use std::sync::OnceLock;
use whelk_core::event::Redacted;

pub const PERSONAL_SETTING: &str = "REDACT_PERSONAL";
pub const PATTERNS_SETTING: &str = "REDACT_PATTERNS";
pub const SERVER_SECRET: &str = "server-secret";

const CREDENTIALS: &[(&str, &str)] = &[
    (
        "private-key",
        r"-----BEGIN[ A-Z0-9_-]{0,100}PRIVATE KEY(?: BLOCK)?-----(?:[\s\S]*?-----END[ A-Z0-9_-]{0,100}PRIVATE KEY(?: BLOCK)?-----|[A-Za-z0-9+/=\s\\]*)",
    ),
    (
        "aws-access-key-id",
        r"\b(?:A3T[A-Z0-9]|AKIA|ASIA|ABIA|ACCA)[A-Z2-7]{16}\b",
    ),
    (
        "aws-secret-access-key",
        r#"(?i)aws_?secret_?access_?key["']?\s*[:=]\s*["']?([A-Za-z0-9/+=]{40})"#,
    ),
    ("github-fine-grained-pat", r"\bgithub_pat_[0-9A-Za-z_]{82}"),
    ("github-token", r"\bgh[pousr]_[0-9A-Za-z]{36}\b"),
    ("gitlab-pat", r"\bglpat-[0-9A-Za-z_-]{20,}"),
    ("slack-token", r"\bxox[abposr]-[0-9A-Za-z-]{10,}"),
    (
        "slack-webhook",
        r"hooks\.slack\.com/(?:services|workflows|triggers)/[A-Za-z0-9+/]{43,}",
    ),
    (
        "stripe-key",
        r"\b(?:sk|rk)_(?:test|live|prod)_[0-9A-Za-z]{10,99}\b",
    ),
    (
        "anthropic-api-key",
        r"\bsk-ant-(?:api|admin)\d{2}-[A-Za-z0-9_-]{80,}",
    ),
    (
        "openai-api-key",
        r"\bsk-(?:proj-|svcacct-|admin-)?[A-Za-z0-9_-]{20,}T3BlbkFJ[A-Za-z0-9_-]{20,}",
    ),
    ("google-api-key", r"\bAIza[0-9A-Za-z_-]{35}"),
    ("huggingface-token", r"\bhf_[A-Za-z]{34}\b"),
    ("npm-token", r"\bnpm_[A-Za-z0-9]{36}\b"),
    (
        "sendgrid-api-key",
        r"\bSG\.[A-Za-z0-9_-]{22}\.[A-Za-z0-9_-]{43}",
    ),
    (
        "jwt",
        r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
    ),
    (
        "url-password",
        r"\b[A-Za-z][A-Za-z0-9+.-]*://[^\s/:@]+:([^\s/@]+)@",
    ),
    (
        "whelk-setting",
        r#"\bWHELK_[A-Z0-9_]*_(?:TOKEN|KEY|SECRET|PASSWORD)=([^\s"',;]+)"#,
    ),
    ("bearer-token", r"\bBearer +([A-Za-z0-9._~+/-]{16,}=*)"),
    ("sk-key", r#"(?:^|[^\w-])(sk-[^\s"',;]{9,})"#),
    (
        "secret-assignment",
        r#"(?i)\b[A-Z0-9_]*(?:api_?key|secret|token|password|passwd)["']?\s*[:=]\s*["']?([^\s"',;]{8,})"#,
    ),
];

pub const PERSONAL: &[&str] = &["email", "phone", "card", "iban"];

type Check = fn(&str) -> bool;

fn personal(class: &str) -> Option<(&'static str, Check)> {
    let pick = |pattern: &'static str, check: Check| Some((pattern, check));
    match class {
        "email" => pick(
            r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}\b",
            always,
        ),
        "phone" => pick(
            r"\+\d{1,3}[ .-]?\d{1,4}(?:[ .-]?\d{2,4}){2,4}\b|(?:\(\d{3}\) ?|\b\d{3}[ .-])\d{3}[ .-]\d{4}\b",
            always,
        ),
        "card" => pick(r"\b\d(?:[ -]?\d){12,18}\b", passes_luhn),
        "iban" => pick(r"\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]){11,30}\b", passes_mod_97),
        _ => None,
    }
}

struct Rule {
    name: String,
    pattern: Regex,
    check: Check,
}

pub struct Redactor {
    rules: Vec<Rule>,
}

impl Redactor {
    pub fn credentials() -> Redactor {
        Redactor {
            rules: CREDENTIALS
                .iter()
                .map(|(name, pattern)| Rule {
                    name: name.to_string(),
                    pattern: Regex::new(pattern).expect("a built-in redaction pattern compiles"),
                    check: if *name == "secret-assignment" {
                        looks_like_a_secret
                    } else {
                        always
                    },
                })
                .collect(),
        }
    }

    pub fn from_env() -> Result<Redactor, String> {
        Self::read(crate::config::setting)
    }

    pub fn read(setting: impl Fn(&str) -> Option<String>) -> Result<Redactor, String> {
        let mut redactor = Redactor::credentials();
        let classes = setting(PERSONAL_SETTING).unwrap_or_default();
        for class in classes.split(',').map(str::trim).filter(|c| !c.is_empty()) {
            let Some((pattern, check)) = personal(class) else {
                return Err(format!(
                    "WHELK_SERVER_{PERSONAL_SETTING} names {class:?}, which is not a class. Use any of {}, with commas between them.",
                    PERSONAL.join(", ")
                ));
            };
            redactor.add(class, pattern, check)?;
        }
        let patterns = setting(PATTERNS_SETTING).unwrap_or_default();
        for entry in patterns.split_whitespace() {
            let Some((name, pattern)) = entry.split_once('=') else {
                return Err(format!(
                    "WHELK_SERVER_{PATTERNS_SETTING} holds {entry:?}, which is not name=pattern. Write each entry as name=pattern, with a space between entries."
                ));
            };
            redactor.add(name, pattern, always)?;
        }
        Ok(redactor)
    }

    fn add(&mut self, name: &str, pattern: &str, check: Check) -> Result<(), String> {
        let usable = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
        if !usable || name == SERVER_SECRET || self.rules.iter().any(|rule| rule.name == name) {
            return Err(format!(
                "the redaction rule name {name:?} is not usable. Use lowercase letters, digits, - and _, and a name that no other rule has."
            ));
        }
        let pattern = Regex::new(pattern).map_err(|why| {
            format!("the redaction pattern for {name} does not compile: {why}. Correct it in WHELK_SERVER_{PATTERNS_SETTING}.")
        })?;
        self.rules.push(Rule {
            name: name.to_string(),
            pattern,
            check,
        });
        Ok(())
    }

    pub fn apply(&self, text: &str, server_secrets: &[String]) -> (String, Vec<Redacted>) {
        let mut spans: Vec<(usize, usize, usize)> = Vec::new();
        for value in server_secrets.iter().filter(|value| !value.is_empty()) {
            spans.extend(
                text.match_indices(value.as_str())
                    .map(|(at, found)| (at, at + found.len(), 0)),
            );
        }
        for (index, rule) in self.rules.iter().enumerate() {
            for caps in rule.pattern.captures_iter(text) {
                let Some(found) = caps.get(1).or_else(|| caps.get(0)) else {
                    continue;
                };
                if !found.is_empty() && (rule.check)(found.as_str()) {
                    spans.push((found.start(), found.end(), index + 1));
                }
            }
        }
        spans.sort_by_key(|&(start, _, rule)| (start, rule));
        let mut out = String::with_capacity(text.len());
        let mut redacted: Vec<Redacted> = Vec::new();
        let mut at = 0;
        for (start, end, rule) in spans {
            if start < at {
                continue;
            }
            let name = match rule {
                0 => SERVER_SECRET,
                n => self.rules[n - 1].name.as_str(),
            };
            out.push_str(&text[at..start]);
            out.push_str(&format!("[redacted: {name}]"));
            at = end;
            match redacted.iter_mut().find(|r| r.rule == name) {
                Some(seen) => seen.count += 1,
                None => redacted.push(Redacted {
                    rule: name.to_string(),
                    count: 1,
                }),
            }
        }
        out.push_str(&text[at..]);
        (out, redacted)
    }
}

static INSTALLED: OnceLock<Redactor> = OnceLock::new();

pub fn install(redactor: Redactor) {
    let _ = INSTALLED.set(redactor);
}

pub fn apply(text: &str) -> (String, Vec<Redacted>) {
    INSTALLED
        .get_or_init(Redactor::credentials)
        .apply(text, &crate::log::withheld_values())
}

fn always(_: &str) -> bool {
    true
}

fn looks_like_a_secret(value: &str) -> bool {
    value
        .chars()
        .any(|c| c.is_ascii_digit() || !c.is_ascii_alphanumeric())
        && !value.starts_with("${")
}

fn passes_luhn(number: &str) -> bool {
    let digits: Vec<u32> = number.chars().filter_map(|c| c.to_digit(10)).collect();
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &d)| match (i % 2, d * 2) {
            (0, _) => d,
            (_, doubled) if doubled > 9 => doubled - 9,
            (_, doubled) => doubled,
        })
        .sum();
    sum.is_multiple_of(10)
}

fn passes_mod_97(iban: &str) -> bool {
    let compact: String = iban.chars().filter(|c| !c.is_whitespace()).collect();
    let (head, tail) = compact.split_at(4);
    let mut remainder = 0u32;
    for c in tail.chars().chain(head.chars()) {
        let Some(value) = c.to_digit(36) else {
            return false;
        };
        remainder = if value > 9 {
            (remainder * 100 + value) % 97
        } else {
            (remainder * 10 + value) % 97
        };
    }
    remainder == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn redacted(text: &str) -> (String, Vec<Redacted>) {
        Redactor::credentials().apply(text, &[])
    }

    fn rules(found: &[Redacted]) -> Vec<&str> {
        found.iter().map(|r| r.rule.as_str()).collect()
    }

    #[test]
    fn each_major_provider_key_is_redacted_under_its_own_rule() {
        let body = "A".repeat(93);
        let keys = [
            ("aws-access-key-id", "AKIAQWERTYUIOPASDFGH".to_string()),
            (
                "github-token",
                "ghp_8sDk2LmQ9vXc4RtY7uWb1NzE6hJ3pKa0FgTo".to_string(),
            ),
            (
                "github-fine-grained-pat",
                format!("github_pat_11ABCDEFG0{}", "x".repeat(72)),
            ),
            ("gitlab-pat", "glpat-Zx8vQm2LkP9rTy4WbN1c".to_string()),
            (
                "slack-token",
                "xoxb-2048123456-4096123456789-Qw3Er5Ty7Ui9Op".to_string(),
            ),
            (
                "stripe-key",
                "sk_live_51HxQwErTyUiOpAsDfGhJkLz".to_string(),
            ),
            ("anthropic-api-key", format!("sk-ant-api03-{body}")),
            (
                "openai-api-key",
                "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".to_string(),
            ),
            (
                "google-api-key",
                "AIzaSyD4mQ8vXc2LkP9rTy4WbN1cZx8vQm2LkP9".to_string(),
            ),
            (
                "huggingface-token",
                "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".to_string(),
            ),
            (
                "jwt",
                "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U".to_string(),
            ),
        ];
        for (rule, key) in keys {
            let (sent, found) = redacted(&format!("config: {{\"value\": \"{key}\"}} ok"));
            assert!(!sent.contains(&key), "{rule}: {sent}");
            assert_eq!(rules(&found), [rule], "{key}");
            assert!(sent.contains(&format!("[redacted: {rule}]")), "{sent}");
        }
    }

    #[test]
    fn a_private_key_block_goes_whole_and_its_label_stays() {
        let pem = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAAB\n-----END OPENSSH PRIVATE KEY-----";
        let (sent, found) = redacted(&format!("id_ed25519:\n{pem}\ndone"));
        assert_eq!(sent, "id_ed25519:\n[redacted: private-key]\ndone");
        assert_eq!(
            found,
            [Redacted {
                rule: "private-key".into(),
                count: 1
            }]
        );
    }

    #[test]
    fn only_the_secret_half_of_an_assignment_or_url_goes() {
        let (sent, found) =
            redacted("DATABASE_PASSWORD=hunter2hunter2 at postgres://app:s3cr3t-pw@db.lan/app");
        assert_eq!(
            sent,
            "DATABASE_PASSWORD=[redacted: secret-assignment] at postgres://app:[redacted: url-password]@db.lan/app"
        );
        assert_eq!(rules(&found), ["secret-assignment", "url-password"]);
    }

    #[test]
    fn a_near_miss_is_left_alone() {
        for text in [
            "ghp_short and AKIA lowercase akiaqwertyuiopasdfgh",
            "max_tokens=4096 and token_count: 12",
            "password: required, secret = ${{ secrets.DEPLOY }}",
            "task-1 asks for sk-1 at desk-abcdefghijklmnop",
            "MYWHELK_HUB_TOKEN=x and Bearer short",
            "commit 9fceb02d0ae598e95dc970b74767f19372d61af8",
            "4111 1111 1111 1112 and alice at example dot com",
        ] {
            let (sent, found) = redacted(text);
            assert_eq!(sent, text);
            assert!(found.is_empty(), "{text}: {found:?}");
        }
    }

    #[test]
    fn the_secret_shapes_that_the_archive_scrubs_are_redacted_here_too() {
        for text in [
            "Be terse. WHELK_SERVER_TOKEN=abc123",
            "Bearer whk_first_token_value then sk-abcdefghijklmnop after",
        ] {
            let scrubbed = whelk_core::session_archive::scrub_secrets(text);
            assert_ne!(scrubbed, text);
            let (sent, found) = redacted(text);
            assert!(!found.is_empty(), "{text}");
            assert!(!sent.contains("abc123") && !sent.contains("whk_first_token_value"));
            assert!(!sent.contains("sk-abcdefghijklmnop"), "{sent}");
        }
    }

    #[test]
    fn a_server_secret_goes_by_value_and_is_counted() {
        let secrets = ["relay-token-value".to_string()];
        let (sent, found) =
            Redactor::credentials().apply("a=relay-token-value b=relay-token-value", &secrets);
        assert_eq!(
            sent,
            "a=[redacted: server-secret] b=[redacted: server-secret]"
        );
        assert_eq!(
            found,
            [Redacted {
                rule: SERVER_SECRET.into(),
                count: 2
            }]
        );
    }

    #[test]
    fn personal_data_goes_only_for_the_classes_the_operator_chose() {
        let text = "mail ada@example.org, call +44 20 7946 0958, card 4111 1111 1111 1111, iban GB82 WEST 1234 5698 7654 32";
        let (untouched, none) = redacted(text);
        assert_eq!(untouched, text);
        assert!(none.is_empty());

        let chosen = Redactor::read(|name| {
            (name == PERSONAL_SETTING).then(|| "email, phone, card, iban".to_string())
        })
        .unwrap();
        let (sent, found) = chosen.apply(text, &[]);
        assert_eq!(
            sent,
            "mail [redacted: email], call [redacted: phone], card [redacted: card], iban [redacted: iban]"
        );
        assert_eq!(rules(&found), ["email", "phone", "card", "iban"]);
    }

    #[test]
    fn an_operator_pattern_is_named_and_a_bad_one_is_refused_by_name() {
        let operator = Redactor::read(|name| {
            (name == PATTERNS_SETTING).then(|| r"acct=ACCT-\d{8}".to_string())
        })
        .unwrap();
        let (sent, found) = operator.apply("pay ACCT-12345678 now", &[]);
        assert_eq!(sent, "pay [redacted: acct] now");
        assert_eq!(rules(&found), ["acct"]);

        let bad = |value: &'static str, setting: &'static str| {
            Redactor::read(move |name| (name == setting).then(|| value.to_string()))
                .err()
                .unwrap()
        };
        assert!(bad("acct=(", PATTERNS_SETTING).contains("does not compile"));
        assert!(bad("no-equals", PATTERNS_SETTING).contains("name=pattern"));
        assert!(bad("jwt=x", PATTERNS_SETTING).contains("not usable"));
        assert!(bad("email,postcode", PERSONAL_SETTING).contains("\"postcode\""));
    }
}
