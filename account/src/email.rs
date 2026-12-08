use crate::text::{escape_html, iso_day};
use crate::tokens::TOKENS;
use crate::Platform;

pub const FROM: &str = "Whelk <hello@mail.getwhelk.com>";
pub const REPLY_TO: &str = "support@getwhelk.com";
pub const POSTAL_ADDRESS_UNSET: &str = "POSTAL_ADDRESS_BEFORE_FIRST_SEND";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Email {
    pub to: String,
    pub from: String,
    pub reply_to: String,
    pub subject: String,
    pub text: String,
    pub html: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub text: String,
    pub commands: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Summary { headline: String, next: String },
    Paragraph(String),
    Steps(Vec<Step>),
    Secret { label: String, value: String },
}

pub struct Message {
    pub subject: String,
    pub body: Vec<Block>,
}

impl Message {
    pub fn text(&self) -> String {
        self.body
            .iter()
            .map(block_text)
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub fn html(&self, address: &str) -> String {
        let body: String = self.body.iter().map(block_html).collect();
        document(&self.subject, &body, address)
    }
}

pub fn postal_address(postal: Option<&str>) -> &str {
    postal.unwrap_or(POSTAL_ADDRESS_UNSET)
}

pub fn can_send(platform: &impl Platform, postal: Option<&str>) -> bool {
    platform.has_email() && postal_address(postal) != POSTAL_ADDRESS_UNSET
}

pub async fn send(
    platform: &impl Platform,
    postal: Option<&str>,
    to: Option<&str>,
    message: Message,
) -> Result<(), String> {
    if !platform.has_email() {
        return Err("no EMAIL binding, so nothing can be sent".into());
    }
    let address = postal_address(postal);
    if address == POSTAL_ADDRESS_UNSET {
        return Err(
            "POSTAL_ADDRESS is unset, so a footer would carry the placeholder. Set it in account/wrangler.jsonc and deploy."
                .into(),
        );
    }
    let Some(to) = to.filter(|to| !to.is_empty()) else {
        return Err("no recipient address".into());
    };
    platform
        .send_email(&Email {
            to: to.to_string(),
            from: FROM.to_string(),
            reply_to: REPLY_TO.to_string(),
            text: format!("{}\n\n--\n{address}\n", message.text().trim()),
            html: message.html(address),
            subject: message.subject,
        })
        .await
}

fn block_text(block: &Block) -> String {
    match block {
        Block::Summary { headline, next } => format!("{headline}\n\n{next}"),
        Block::Paragraph(text) => text.clone(),
        Block::Steps(steps) => steps
            .iter()
            .enumerate()
            .map(|(index, step)| step_text(index + 1, step))
            .collect::<Vec<_>>()
            .join("\n\n"),
        Block::Secret { label, value } => format!("{label}\n\n  {value}"),
    }
}

fn step_text(number: usize, step: &Step) -> String {
    let mut text = format!("{number}. {}", step.text);
    if !step.commands.is_empty() {
        let commands: Vec<String> = step
            .commands
            .iter()
            .map(|line| format!("  {line}"))
            .collect();
        text.push_str(&format!("\n\n{}", commands.join("\n")));
    }
    text
}

struct Palette {
    background: &'static str,
    surface: &'static str,
    foreground: &'static str,
    secondary: &'static str,
    accent: &'static str,
    hairline: &'static str,
}

fn scheme(dark: bool) -> &'static str {
    let (light, dark_block) = TOKENS
        .split_once("@media (prefers-color-scheme: dark)")
        .unwrap_or((TOKENS, ""));
    if dark {
        dark_block
    } else {
        light
    }
}

fn token(dark: bool, name: &str) -> &'static str {
    let key = format!("--{name}:");
    scheme(dark)
        .lines()
        .find_map(|line| line.trim().strip_prefix(key.as_str()))
        .map(|value| value.trim().trim_end_matches(';').trim())
        .unwrap_or("")
}

fn palette(dark: bool) -> Palette {
    Palette {
        background: token(dark, "bg"),
        surface: token(dark, "surface"),
        foreground: token(dark, "fg"),
        secondary: token(dark, "fg-2"),
        accent: token(dark, "accent"),
        hairline: token(dark, "hairline"),
    }
}

fn font(name: &str) -> String {
    token(false, name).replace('"', "'")
}

fn mono_style() -> String {
    let light = palette(false);
    format!(
        "font-family:{};font-size:12px;line-height:1.5;color:{};background-color:{};",
        font("mono"),
        light.foreground,
        light.surface
    )
}

fn pre_html(text: &str, margin: &str) -> String {
    let light = palette(false);
    format!(
        "<pre class=\"w-surface\" style=\"margin:{margin};padding:12px;{}border:1px solid {};border-radius:6px;white-space:pre-wrap;word-break:break-word;overflow-wrap:anywhere;\">{}</pre>",
        mono_style(),
        light.hairline,
        escape_html(text)
    )
}

fn inline_html(text: &str) -> String {
    text.split('`')
        .enumerate()
        .map(|(index, part)| {
            if index % 2 == 0 {
                escape_html(part)
            } else {
                format!(
                    "<code class=\"w-surface\" style=\"{}padding:1px 4px;border-radius:4px;\">{}</code>",
                    mono_style(),
                    escape_html(part)
                )
            }
        })
        .collect()
}

fn block_html(block: &Block) -> String {
    match block {
        Block::Summary { headline, next } => format!(
            "<p style=\"margin:0 0 8px;font-size:20px;line-height:1.3;font-weight:600;\">{}</p><p style=\"margin:0 0 24px;\">{}</p>",
            escape_html(headline),
            escape_html(next)
        ),
        Block::Paragraph(text) => format!("<p style=\"margin:0 0 16px;\">{}</p>", escape_html(text)),
        Block::Steps(steps) => steps_html(steps),
        Block::Secret { label, value } => format!(
            "<p style=\"margin:0 0 6px;font-weight:600;\">{}</p>{}",
            escape_html(label),
            pre_html(value, "0 0 20px")
        ),
    }
}

fn steps_html(steps: &[Step]) -> String {
    let accent = palette(false).accent;
    let rows: String = steps
        .iter()
        .enumerate()
        .map(|(index, step)| {
            let commands = if step.commands.is_empty() {
                String::new()
            } else {
                pre_html(&step.commands.join("\n"), "12px 0 0")
            };
            format!(
                "<tr><td class=\"w-accent\" valign=\"top\" style=\"width:28px;padding:0 0 16px;font-weight:600;color:{accent};\">{}.</td><td valign=\"top\" style=\"padding:0 0 16px;\">{}{commands}</td></tr>",
                index + 1,
                inline_html(&step.text)
            )
        })
        .collect();
    format!(
        "<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" style=\"border-collapse:collapse;margin:0 0 8px;\">{rows}</table>"
    )
}

fn dark_style() -> String {
    let dark = palette(true);
    format!(
        ":root{{color-scheme:light dark;supported-color-schemes:light dark;}}\
@media (prefers-color-scheme: dark){{\
.w-page{{background-color:{bg}!important;color:{fg}!important;}}\
.w-surface{{background-color:{surface}!important;color:{fg}!important;border-color:{hairline}!important;}}\
.w-secondary{{color:{secondary}!important;}}\
.w-accent{{color:{accent}!important;}}\
.w-rule{{border-color:{hairline}!important;}}\
}}",
        bg = dark.background,
        fg = dark.foreground,
        surface = dark.surface,
        hairline = dark.hairline,
        secondary = dark.secondary,
        accent = dark.accent,
    )
}

fn document(subject: &str, body: &str, address: &str) -> String {
    let light = palette(false);
    let page = format!(
        "background-color:{};color:{};",
        light.background, light.foreground
    );
    let footer = escape_html(address).replace('\n', "<br>");
    format!(
        "<!doctype html>\
<html lang=\"en\">\
<head>\
<meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<meta name=\"color-scheme\" content=\"light dark\">\
<meta name=\"supported-color-schemes\" content=\"light dark\">\
<title>{title}</title>\
<style>{style}</style>\
</head>\
<body class=\"w-page\" style=\"margin:0;padding:0;{page}\">\
<table role=\"presentation\" class=\"w-page\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" style=\"{page}\">\
<tr><td align=\"center\" class=\"w-page\" style=\"padding:32px 16px;{page}\">\
<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" style=\"max-width:560px;\">\
<tr><td class=\"w-page\" style=\"font-family:{ui};font-size:15px;line-height:1.55;text-align:left;{page}\">\
<p style=\"margin:0 0 24px;font-family:{display};font-size:20px;font-weight:600;\">Whelk</p>\
{body}\
<p class=\"w-secondary w-rule\" style=\"margin:32px 0 0;padding:16px 0 0;border-top:1px solid {hairline};font-size:13px;color:{secondary};\">{footer}</p>\
</td></tr>\
</table>\
</td></tr>\
</table>\
</body>\
</html>\n",
        title = escape_html(subject),
        style = dark_style(),
        ui = font("ui"),
        display = font("display"),
        hairline = light.hairline,
        secondary = light.secondary,
    )
}

pub const LICENSE_LABEL: &str = "Your org license. Store it on the Server in step 1.";
pub const KEY_LABEL: &str =
    "Your sealed organization key. Paste it on /enterprise/admin/key in step 4.";
pub const PULL_TOKEN_HEADING: &str = "Your pull token. Your Whelk Server pulls each renewed license with it, and it downloads the module. Keep it on the Server. It does not expire.";
pub const ADMIN_KEY_PATH: &str = "/enterprise/admin/key";

fn module_platforms() -> String {
    match crate::module::PLATFORMS.split_last() {
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    }
}

pub fn module_download(origin: &str, out: &str, suffix: &str) -> String {
    format!(
        "curl -fsSL -H \"Authorization: Bearer $PULL_TOKEN\" -o {out} {origin}/module/<platform>{suffix}"
    )
}

fn license_steps(origin: &str) -> Vec<Step> {
    let step = |text: String| Step {
        text,
        commands: Vec::new(),
    };
    vec![
        step("Store the org license below on the Server, with `whelk server license activate` or in the Enterprise license section of its admin page.".into()),
        Step {
            text: format!(
                "Download the Enterprise module and its signature for your platform: {}. Use the pull token below as PULL_TOKEN:",
                module_platforms()
            ),
            commands: vec![
                module_download(origin, "whelk-enterprise", ""),
                module_download(origin, "whelk-enterprise.sig", ".sig"),
            ],
        },
        step("Set WHELK_SERVER_ENTERPRISE_MODULE to the path of the module in server.env, and restart the Server.".into()),
        step(format!("When the Server has loaded the module, open {ADMIN_KEY_PATH} on the Server. Paste the sealed organization key below, and enter the one-time setup code. The module then signs your org policy. The code is on the page Stripe returned you to after payment, and that page shows it once. It is not in this message.")),
    ]
}

pub fn license_message(
    origin: &str,
    team: &str,
    license: &str,
    envelope: &str,
    seats: f64,
    pull_token: Option<&str>,
) -> Message {
    let count = if seats.is_nan() { 0.0 } else { seats };
    let noun = if count == 1.0 { "seat" } else { "seats" };
    let pull_token = pull_token.filter(|token| !token.is_empty());
    let held = if pull_token.is_some() {
        "The org license, the sealed organization key and the pull token that the steps use are at the end of this message."
    } else {
        "The org license and the sealed organization key that the steps use are at the end of this message."
    };
    let mut body = vec![
        Block::Summary {
            headline: format!("{team} has {} {noun}.", crate::text::number_text(count)),
            next: format!("Set up your Whelk Server on a Mac or Linux machine your organization owns, then follow the four steps below. {held}"),
        },
        Block::Steps(license_steps(origin)),
        Block::Secret {
            label: LICENSE_LABEL.into(),
            value: license.into(),
        },
        Block::Secret {
            label: KEY_LABEL.into(),
            value: envelope.into(),
        },
    ];
    body.push(match pull_token {
        Some(token) => Block::Secret {
            label: PULL_TOKEN_HEADING.into(),
            value: token.into(),
        },
        None => Block::Paragraph("This message carries no pull token. Email support@getwhelk.com for one, so you can download the module.".into()),
    });
    body.extend([
        Block::Paragraph("The Server verifies the license against a key built into it, and no client ever contacts anything to check it. From the Server you invite people by link or QR, and each person keeps a seat that renews from your Server. No license is ever forwarded.".into()),
        Block::Paragraph(
            if pull_token.is_some() {
                "While you keep the pull token above, your Server asks the account for a renewed license on a timer. That is one request, from your Server, scoped to this subscription, carrying no device identity, and you can point it elsewhere or drop the token to stop it. The account keeps your license and sealed key so it can answer that pull. Nothing else holds them, and Whelk keeps no record of which device holds a seat."
            } else {
                "Nothing is contacted to validate the license, then or ever after. The account keeps a copy of your license and sealed key. Nothing else holds them, and Whelk keeps no record of which device holds a seat."
            }
            .into(),
        ),
        Block::Paragraph("Keep this message.".into()),
    ]);
    Message {
        subject: format!("Your Whelk Server Enterprise license for {team}"),
        body,
    }
}

pub fn dunning_message(team: &str, attempt_at: f64, ends_at: f64) -> Result<Message, String> {
    let retry = if attempt_at != 0.0 && !attempt_at.is_nan() {
        format!(
            "Stripe tries again on {}. Nothing changes before then.",
            iso_day(attempt_at)?
        )
    } else {
        "Stripe tries again. Nothing changes before then.".into()
    };
    let ends = if ends_at != 0.0 && !ends_at.is_nan() {
        format!(
            "The license already issued keeps working until {}.",
            iso_day(ends_at)?
        )
    } else {
        "The license already issued keeps working until its term ends.".into()
    };
    Ok(Message {
        subject: format!("A payment for {team} did not go through"),
        body: vec![
            Block::Summary {
                headline: format!("The card on file for {team} was declined."),
                next: retry,
            },
            Block::Paragraph(format!(
                "{ends} It is verified on your Whelk Server, so it does not stop the moment a payment does."
            )),
            Block::Paragraph(
                "To fix it, open any Stripe receipt for this subscription and update the card there."
                    .into(),
            ),
        ],
    })
}
