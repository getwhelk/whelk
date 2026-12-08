use futures_executor::block_on;
use serde_json::Value;

use super::{Fake, PRODUCTION_ORIGIN, SENDABLE_ADDRESS};
use crate::email::*;

const LICENSE: &str = "v4.public.aGVsbG8taXMtYS1saWNlbnNl";
const ENVELOPE: &str = "c2VhbGVkLXRlYW0ta2V5LWJhc2U2NA==";
const WRANGLER: &str = include_str!("../../wrangler.jsonc");
const STAGING_ORIGIN: &str = "https://account.whelkinternal.com";

fn license_from(origin: &str, seats: f64, pull_token: Option<&str>) -> Message {
    license_message(origin, "Acme", LICENSE, ENVELOPE, seats, pull_token)
}

fn license(seats: f64, pull_token: Option<&str>) -> Message {
    license_from(PRODUCTION_ORIGIN, seats, pull_token)
}

fn dunning(attempt_at: f64, ends_at: f64) -> Message {
    dunning_message("Acme", attempt_at, ends_at).expect("the dates are in range")
}

fn messages() -> Vec<(&'static str, Message)> {
    vec![
        ("license", license(5.0, None)),
        ("dunning", dunning(1_800_000_000.0, 1_900_000_000.0)),
    ]
}

fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|token| token == word)
}

fn config() -> Value {
    let stripped: String = WRANGLER
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    serde_json::from_str(&stripped)
        .expect("wrangler.jsonc parses as JSON once its line comments are gone")
}

fn send_with(fake: &Fake, postal: Option<&str>, to: &str, text: &str) -> Result<(), String> {
    block_on(send(
        fake,
        postal,
        Some(to),
        Message {
            subject: "s".into(),
            body: vec![Block::Paragraph(text.into())],
        },
    ))
}

#[test]
fn the_voice_rules_hold_in_email_too() {
    for (name, message) in messages() {
        assert!(
            !message.text().contains('\u{2014}') && !message.subject.contains('\u{2014}'),
            "{name}: an em dash"
        );
        let lower = message.text().to_lowercase();
        for word in ["we", "our", "us"] {
            assert!(!has_word(&lower, word), "{name}: says {word}");
        }
        assert!(!message.text().contains('!'), "{name}: an exclamation");
        assert!(
            !message
                .text()
                .chars()
                .any(|c| ('\u{1F300}'..='\u{1FAFF}').contains(&c)
                    || ('\u{2600}'..='\u{27BF}').contains(&c)),
            "{name}: an emoji"
        );
        assert!(!lower.contains("shell"), "{name}: says shell");
        assert!(
            message.subject.len() > 10,
            "{name}: a subject that says something"
        );
        assert!(message.text().contains("Acme"), "{name}: names the team");
    }
}

#[test]
fn the_license_and_the_sealed_key_are_both_in_the_body() {
    let message = license(7.0, None);
    assert!(message.text().contains(LICENSE));
    assert!(message.text().contains(ENVELOPE));
}

#[test]
fn it_states_the_seat_count_and_names_the_team() {
    let message = license(7.0, None);
    assert!(message.text().contains("Acme has 7 seats."));
    assert!(message.subject.contains("Acme"));
}

#[test]
fn one_seat_does_not_read_as_plural() {
    assert!(license(1.0, None).text().contains("Acme has 1 seat."));
    assert!(license(2.0, None).text().contains("Acme has 2 seats."));
}

#[test]
fn it_is_honest_about_where_the_license_and_key_are_held() {
    let text = license(5.0, None).text();
    assert!(text.contains("Nothing is contacted to validate the license"));
    assert!(text.contains("account keeps a copy"));
    assert!(!text.contains("held nowhere else"));
    assert!(!text.contains("re-sent"));
    assert!(text.contains("no record of which device holds a seat"));
}

#[test]
fn it_points_to_the_page_that_showed_the_setup_code_once() {
    let text = license(5.0, None).text();
    assert!(text.contains("one-time setup code"));
    assert!(!text.contains("one time setup code"));
    assert!(text.contains("page Stripe returned you to after payment"));
    assert!(text.contains("shows it once"));
}

#[test]
fn it_names_the_module_download_for_each_platform() {
    let text = license(5.0, Some(&"a".repeat(64))).text();
    assert!(text.contains(
        "curl -fsSL -H \"Authorization: Bearer $PULL_TOKEN\" -o whelk-enterprise https://account.getwhelk.com/module/<platform>"
    ));
    assert!(
        text.contains("-o whelk-enterprise.sig https://account.getwhelk.com/module/<platform>.sig")
    );
    for platform in crate::module::PLATFORMS {
        assert!(text.contains(platform), "{platform}");
    }
}

#[test]
fn the_module_download_names_the_origin_that_issued_the_license() {
    let download = |origin: &str| {
        let text = license_from(origin, 5.0, Some(&"a".repeat(64))).text();
        text.lines()
            .filter(|line| line.contains("curl "))
            .map(|line| line.split_whitespace().last().unwrap_or("").to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        download(STAGING_ORIGIN),
        [
            "https://account.whelkinternal.com/module/<platform>",
            "https://account.whelkinternal.com/module/<platform>.sig",
        ]
    );
    assert_eq!(
        download(PRODUCTION_ORIGIN),
        [
            "https://account.getwhelk.com/module/<platform>",
            "https://account.getwhelk.com/module/<platform>.sig",
        ]
    );
}

#[test]
fn it_says_to_paste_the_sealed_key_on_the_enterprise_admin_page() {
    let text = license(5.0, None).text();
    assert!(text.contains("open /enterprise/admin/key on the Server"));
    assert!(text.contains("Paste the sealed organization key below"));
    assert!(text.contains("The module then signs your org policy"));
    assert!(text.contains("Email support@getwhelk.com for one"));
}

#[test]
fn no_license_is_ever_forwarded_because_the_server_mints_the_leases() {
    let text = license(5.0, None).text();
    assert!(text.contains("Whelk Server"));
    assert!(text.contains("No license is ever forwarded"));
}

#[test]
fn it_hands_over_the_pull_token_when_one_is_given() {
    let pull_token = "a".repeat(64);
    let text = license(5.0, Some(&pull_token)).text();
    assert!(text.contains(&pull_token));
    assert!(text.contains("pulls each renewed license"));
    assert!(text.contains("asks the account for a renewed license on a timer"));
    assert!(text.contains("no device identity"));
    assert!(!text.contains('\u{2014}'));
}

#[test]
fn no_pull_token_block_appears_when_none_is_given() {
    for text in [license(5.0, None).text(), license(5.0, Some("")).text()] {
        assert!(!text.contains("pulls each renewed license"));
        assert!(!text.contains("undefined"));
    }
}

#[test]
fn the_dunning_message_gives_the_retry_date_and_the_date_access_ends() {
    let text = dunning(1_800_000_000.0, 1_900_000_000.0).text();
    assert!(text.contains("2027-01-15"));
    assert!(text.contains("2030-03-17"));
}

#[test]
fn with_no_dates_it_still_says_what_happens_without_inventing_one() {
    let text = dunning(0.0, 0.0).text();
    assert!(text.contains("Stripe tries again"));
    for invented in ["1970", "NaN", "Invalid"] {
        assert!(!text.contains(invented));
    }
}

#[test]
fn it_says_the_license_already_issued_keeps_working() {
    let text = dunning(0.0, 0.0).text();
    assert!(text.contains("keeps working"));
    assert!(text.contains("verified on your Whelk Server"));
    assert!(!text.contains("on the device"));
}

#[test]
fn it_never_sends_anybody_to_a_billing_portal_only_a_receipt() {
    let text = dunning(0.0, 0.0).text().to_lowercase();
    assert!(!text.contains("portal"));
    assert!(text.contains("receipt"));
}

#[test]
fn a_date_out_of_range_is_refused_rather_than_written() {
    assert!(dunning_message("Acme", 1e20, 0.0).is_err());
}

#[test]
fn no_message_links_to_an_unserved_account_route() {
    let served = ["/", "/done", "/health", "/module/"];
    for (_, message) in messages() {
        let parts = [message.text(), message.html(SENDABLE_ADDRESS)];
        for (part, at) in parts.iter().flat_map(|part| {
            part.to_lowercase()
                .match_indices("account.getwhelk.com")
                .map(|(at, _)| (part.clone(), at))
                .collect::<Vec<_>>()
        }) {
            let route: String = part[at + "account.getwhelk.com".len()..]
                .chars()
                .take_while(|c| c.is_ascii_lowercase() || *c == '/' || *c == '-')
                .collect();
            let route = if route.is_empty() {
                "/".to_string()
            } else {
                route
            };
            assert!(served.contains(&route.as_str()), "{route} is not served");
        }
    }
}

#[test]
fn it_refuses_without_a_binding_rather_than_pretending() {
    let unbound = Fake {
        email: false,
        ..Fake::default()
    };
    assert!(!can_send(&unbound, Some(SENDABLE_ADDRESS)));
    assert!(can_send(&Fake::default(), Some(SENDABLE_ADDRESS)));
}

#[test]
fn an_unfilled_postal_address_refuses_too_and_it_is_the_shipped_default() {
    let bound = Fake::default();
    assert!(!can_send(&bound, Some(POSTAL_ADDRESS_UNSET)));
    assert!(!can_send(&bound, None));
    assert!(can_send(&bound, Some(SENDABLE_ADDRESS)));
}

#[test]
fn the_shipped_wrangler_config_can_send() {
    let shipped = config()["vars"]["POSTAL_ADDRESS"]
        .as_str()
        .expect("a postal address")
        .to_string();
    assert_ne!(shipped, POSTAL_ADDRESS_UNSET);
    assert!(can_send(&Fake::default(), Some(&shipped)));
}

#[test]
fn staging_shares_no_binding_with_production() {
    let parsed = config();
    let staging = &parsed["env"]["staging"];
    assert_ne!(
        staging["kv_namespaces"][0]["id"],
        parsed["kv_namespaces"][0]["id"]
    );
    assert_ne!(staging["name"], parsed["name"]);
    let host = |route: &Value| {
        route["pattern"]
            .as_str()
            .expect("a pattern")
            .split('/')
            .next()
            .unwrap_or("")
            .to_string()
    };
    let production: Vec<String> = parsed["routes"]
        .as_array()
        .expect("routes")
        .iter()
        .map(host)
        .collect();
    for route in staging["routes"].as_array().expect("staging routes") {
        let host = host(route);
        assert!(!production.contains(&host));
        assert!(host != "getwhelk.com" && !host.ends_with(".getwhelk.com"));
    }
}

#[test]
fn the_shipped_config_names_the_price_secrets_but_holds_no_price_id() {
    let shipped = config().to_string();
    assert!(!shipped.contains("STRIPE_PRICE"));
    assert!(!shipped.contains("STRIPE_SECRET_KEY"));
    let has_price_id = WRANGLER.match_indices("price_").any(|(at, _)| {
        WRANGLER[at + 6..]
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .count()
            >= 8
    });
    assert!(!has_price_id);
}

#[test]
fn an_unfilled_address_throws_and_says_which_half_is_wrong() {
    let refused = send_with(&Fake::default(), None, "a@b.c", "t").expect_err("refused");
    assert!(refused.contains("POSTAL_ADDRESS"));
}

#[test]
fn no_recipient_throws_and_is_not_a_retryable_send_failure() {
    let refused =
        send_with(&Fake::default(), Some(SENDABLE_ADDRESS), "", "t").expect_err("refused");
    assert!(refused.contains("recipient"));
}

#[test]
fn no_binding_throws_and_says_so() {
    let unbound = Fake {
        email: false,
        ..Fake::default()
    };
    let refused = send_with(&unbound, Some(SENDABLE_ADDRESS), "a@b.c", "t").expect_err("refused");
    assert!(refused.contains("EMAIL binding"));
}

#[test]
fn the_footer_and_the_sender_ride_on_every_message() {
    let fake = Fake::default();
    send_with(&fake, Some(SENDABLE_ADDRESS), "a@b.c", "  body \n").expect("sent");
    let sent = fake.last_sent().expect("a message");
    assert_eq!(sent.from, FROM);
    assert_eq!(sent.to, "a@b.c");
    assert_eq!(sent.text, format!("body\n\n--\n{SENDABLE_ADDRESS}\n"));
}

#[test]
fn every_message_carries_a_text_part_an_html_part_and_a_reply_to() {
    let fake = Fake::default();
    send_with(&fake, Some(SENDABLE_ADDRESS), "a@b.c", "body").expect("sent");
    let Email {
        to,
        from,
        reply_to,
        subject,
        text,
        html,
    } = fake.last_sent().expect("a message");
    assert!([&to, &from, &reply_to, &subject, &text, &html]
        .iter()
        .all(|field| !field.is_empty()));
    assert_eq!(reply_to, "support@getwhelk.com");
    assert_eq!(from, FROM);
    assert!(html.starts_with("<!doctype html>"));
    assert!(visible(&html).contains("body"));
    assert!(visible(&html).contains(SENDABLE_ADDRESS));
}

const VOID: [&str; 4] = ["meta", "br", "hr", "img"];

fn tag_name(tag: &str) -> String {
    tag.trim_start_matches('/')
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

fn well_formed(html: &str) -> Result<(), String> {
    let mut open: Vec<String> = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        let end = after
            .find('>')
            .ok_or_else(|| format!("an unclosed tag near {:?}", &after[..after.len().min(40)]))?;
        let tag = &after[..end];
        rest = &after[end + 1..];
        if tag.starts_with('!') {
            continue;
        }
        let name = tag_name(tag);
        if name.is_empty() {
            return Err(format!("a stray < before {tag:?}"));
        }
        if tag.starts_with('/') {
            match open.pop() {
                Some(top) if top == name => {}
                other => return Err(format!("</{name}> closes {other:?}")),
            }
        } else if !VOID.contains(&name.as_str()) {
            open.push(name);
        }
        if rest.contains('>') && rest.find('>') < rest.find('<') {
            return Err(format!("a stray > after <{tag}>"));
        }
    }
    if open.is_empty() {
        Ok(())
    } else {
        Err(format!("unclosed: {open:?}"))
    }
}

fn without_element(html: &str, name: &str) -> String {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    match (html.find(&open), html.find(&close)) {
        (Some(start), Some(end)) => format!("{}{}", &html[..start], &html[end + close.len()..]),
        _ => html.to_string(),
    }
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn visible(html: &str) -> String {
    let body = without_element(&without_element(html, "style"), "title");
    let mut shown = String::new();
    let mut in_tag = false;
    for c in body.chars() {
        match c {
            '<' => {
                in_tag = true;
                shown.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => shown.push(c),
            _ => {}
        }
    }
    collapse(&unescape(&shown))
}

fn html_of(message: &Message) -> String {
    message.html(SENDABLE_ADDRESS)
}

fn all_messages() -> Vec<(&'static str, Message)> {
    let mut all = messages();
    all.push(("license with a token", license(5.0, Some(&"a".repeat(64)))));
    all.push(("dunning without dates", dunning(0.0, 0.0)));
    all
}

#[test]
fn every_html_part_parses_as_balanced_markup() {
    for (name, message) in all_messages() {
        let html = html_of(&message);
        well_formed(&html).unwrap_or_else(|why| panic!("{name}: {why}"));
        assert!(html.contains("<html lang=\"en\">"), "{name}");
        assert!(html.contains("<meta charset=\"utf-8\">"), "{name}");
    }
}

#[test]
fn the_markup_check_catches_what_it_is_for() {
    assert!(well_formed("<p>a</p>").is_ok());
    assert!(well_formed("<p>a").is_err());
    assert!(well_formed("<p><b>a</p></b>").is_err());
    assert!(well_formed("<p>curl /module/<platform></p>").is_err());
    assert!(well_formed("<p>a > b</p>").is_err());
}

#[test]
fn the_html_part_states_every_line_the_text_part_states() {
    for (name, message) in all_messages() {
        let shown = visible(&html_of(&message));
        for line in message.text().lines() {
            let line = collapse(&line.replace('`', " "));
            assert!(
                line.is_empty() || shown.contains(&line),
                "{name}: the HTML lacks {line:?}"
            );
        }
    }
}

#[test]
fn the_html_part_holds_the_license_the_key_the_token_and_the_downloads() {
    let token = "a".repeat(64);
    for origin in [PRODUCTION_ORIGIN, STAGING_ORIGIN] {
        let message = license_from(origin, 5.0, Some(&token));
        let shown = visible(&html_of(&message));
        for held in [LICENSE, ENVELOPE, token.as_str()] {
            assert!(shown.contains(held), "{origin}: {held}");
        }
        for (out, suffix) in [("whelk-enterprise", ""), ("whelk-enterprise.sig", ".sig")] {
            let command = module_download(origin, out, suffix);
            assert!(
                message.text().contains(&command),
                "{origin}: text {command}"
            );
            assert!(shown.contains(&command), "{origin}: html {command}");
        }
        for label in [LICENSE_LABEL, KEY_LABEL, PULL_TOKEN_HEADING] {
            assert!(shown.contains(label), "{label}");
        }
        assert!(shown.contains(ADMIN_KEY_PATH));
        assert!(shown.contains(SENDABLE_ADDRESS));
    }
}

#[test]
fn the_org_name_is_escaped_in_the_html_part() {
    let message = license_message(PRODUCTION_ORIGIN, "<script>", LICENSE, ENVELOPE, 5.0, None);
    let html = html_of(&message);
    assert!(!html.to_lowercase().contains("<script"));
    assert!(html.contains("&lt;script&gt; has 5 seats."));
    assert!(html.contains("<title>Your Whelk Server Enterprise license for &lt;script&gt;</title>"));
    well_formed(&html).expect("the escaped name keeps the markup balanced");
    let dunning = html_of(&dunning_message("A&B \"x\" 'y'", 0.0, 0.0).expect("no dates"));
    assert!(dunning.contains("A&amp;B &quot;x&quot; &#39;y&#39;"));
}

#[test]
fn the_postal_address_is_escaped_in_the_html_footer() {
    let html = license(5.0, None).html("1 <Main> St");
    assert!(html.contains("1 &lt;Main&gt; St"));
    well_formed(&html).expect("balanced");
}

#[test]
fn the_html_part_loads_nothing_remote_and_tracks_nothing() {
    for (name, message) in all_messages() {
        let html = html_of(&message).to_lowercase();
        for refused in [
            "<img",
            "src=",
            "url(",
            "@import",
            "<link",
            "<script",
            "@font-face",
            "href=",
        ] {
            assert!(!html.contains(refused), "{name}: {refused}");
        }
        for (at, _) in html.match_indices("http") {
            let rest = &html[at..];
            assert!(
                [PRODUCTION_ORIGIN, STAGING_ORIGIN]
                    .iter()
                    .any(|origin| rest.starts_with(&format!("{origin}/module/"))),
                "{name}: a remote URL {:?}",
                &rest[..rest.len().min(60)]
            );
        }
    }
}

fn hex_colors(text: &str) -> Vec<String> {
    text.match_indices('#')
        .map(|(at, _)| {
            text[at + 1..]
                .chars()
                .take_while(char::is_ascii_hexdigit)
                .collect::<String>()
                .to_lowercase()
        })
        .filter(|digits| digits.len() == 6)
        .collect()
}

fn brand_colors() -> Vec<(String, String)> {
    let tokens: Value = serde_json::from_str(include_str!("../../../design/tokens.json"))
        .expect("design/tokens.json parses");
    tokens["colors"]
        .as_object()
        .expect("a colors object")
        .values()
        .map(|pair| {
            let hex = |mode: &str| {
                pair[mode]
                    .as_str()
                    .unwrap_or("")
                    .trim_start_matches('#')
                    .to_lowercase()
            };
            (hex("light"), hex("dark"))
        })
        .collect()
}

#[test]
fn every_html_color_is_a_brand_color_in_both_appearances() {
    let brand = brand_colors();
    let known: Vec<&String> = brand
        .iter()
        .flat_map(|(light, dark)| [light, dark])
        .collect();
    let tokens: Value = serde_json::from_str(include_str!("../../../design/tokens.json"))
        .expect("design/tokens.json parses");
    for (name, message) in all_messages() {
        let html = html_of(&message);
        let used = hex_colors(&html);
        assert!(used.len() >= 10, "{name}: the HTML names its colors");
        for color in &used {
            assert!(
                known.contains(&color),
                "{name}: #{color} is not a brand color"
            );
        }
        for role in ["background", "foreground", "secondary", "hairline"] {
            for mode in ["light", "dark"] {
                let value = tokens["colors"][role][mode]
                    .as_str()
                    .expect("a token")
                    .trim_start_matches('#')
                    .to_lowercase();
                assert!(used.contains(&value), "{name}: {role} {mode}");
            }
        }
        assert!(html.contains("@media (prefers-color-scheme: dark)"));
        assert!(html.contains("<meta name=\"color-scheme\" content=\"light dark\">"));
    }
    let license_colors = hex_colors(&html_of(&license(5.0, None)));
    for mode in ["light", "dark"] {
        let surface = tokens["colors"]["surface"][mode]
            .as_str()
            .expect("a surface token")
            .trim_start_matches('#')
            .to_lowercase();
        assert!(license_colors.contains(&surface), "license: surface {mode}");
    }
}

#[test]
fn the_license_email_opens_with_a_summary_and_numbers_its_steps() {
    let text = license(7.0, Some(&"a".repeat(64))).text();
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("Acme has 7 seats."));
    let summary = lines.find(|line| !line.is_empty()).expect("a next step");
    assert!(summary.contains("follow the four steps below"));
    assert!(summary.contains("pull token"));
    for number in 1..=4 {
        assert!(text.contains(&format!("\n{number}. ")), "step {number}");
    }
    let license_at = text.find(LICENSE).expect("the license");
    let key_at = text.find(ENVELOPE).expect("the key");
    let steps_end = text.find("\n4. ").expect("step 4");
    assert!(steps_end < license_at && license_at < key_at);
    assert!(!license(7.0, None)
        .text()
        .lines()
        .nth(2)
        .unwrap_or("")
        .contains("pull token"));
}

#[test]
fn the_voice_rules_hold_in_the_html_part_too() {
    for (name, message) in all_messages() {
        let shown = visible(&html_of(&message));
        assert!(!shown.contains('\u{2014}'), "{name}: an em dash");
        assert!(!shown.contains('!'), "{name}: an exclamation");
        let lower = shown.to_lowercase();
        for word in ["we", "our", "us"] {
            assert!(!has_word(&lower, word), "{name}: says {word}");
        }
    }
}

#[test]
fn a_provider_failure_reaches_the_caller() {
    let fake = Fake::default();
    fake.email_fails.set(true);
    let refused = send_with(&fake, Some(SENDABLE_ADDRESS), "a@b.c", "t").expect_err("refused");
    assert!(refused.contains("down"));
}

#[test]
fn license_issue_is_gated_on_the_binding_and_on_the_postal_address() {
    let unbound = Fake {
        email: false,
        ..Fake::default()
    };
    assert!(!can_send(&unbound, None));
    assert!(!can_send(&unbound, Some(SENDABLE_ADDRESS)));
    assert!(!can_send(&Fake::default(), None));
    assert!(!can_send(&Fake::default(), Some(POSTAL_ADDRESS_UNSET)));
    assert!(can_send(&Fake::default(), Some(SENDABLE_ADDRESS)));
}
