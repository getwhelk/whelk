use serde_json::Value;

pub const SESSIONS_PATH: &str = "/v1/checkout/sessions";
pub const STRIPE_API: &str = "https://api.stripe.com";
pub const CHECKOUT_ORIGIN: &str = "https://checkout.stripe.com";
pub const ORGANIZATION_FIELD: &str = "team";
const MOST_SEAT_DIGITS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Term {
    Month,
    Year,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    pub seats: u32,
    pub term: Term,
}

fn form_value<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    body.split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

fn seats_of(text: &str) -> Option<u32> {
    if text.is_empty() || text.len() > MOST_SEAT_DIGITS || !text.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    text.parse().ok().filter(|seats| *seats >= 1)
}

fn term_of(text: &str) -> Option<Term> {
    match text {
        "month" => Some(Term::Month),
        "year" => Some(Term::Year),
        _ => None,
    }
}

pub fn parse_order(body: &[u8]) -> Option<Order> {
    let body = std::str::from_utf8(body).ok()?;
    Some(Order {
        seats: seats_of(form_value(body, "seats")?)?,
        term: term_of(form_value(body, "term")?)?,
    })
}

fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

pub fn success_url(origin: &str) -> String {
    format!("{origin}/setup?session_id={{CHECKOUT_SESSION_ID}}")
}

pub fn cancel_url(origin: &str) -> String {
    format!("{origin}/")
}

pub fn session_fields(order: &Order, price: &str, origin: &str) -> Vec<(&'static str, String)> {
    vec![
        ("mode", "subscription".into()),
        ("line_items[0][price]", price.into()),
        ("line_items[0][quantity]", order.seats.to_string()),
        ("success_url", success_url(origin)),
        ("cancel_url", cancel_url(origin)),
        ("custom_fields[0][key]", ORGANIZATION_FIELD.into()),
        ("custom_fields[0][type]", "text".into()),
        ("custom_fields[0][label][type]", "custom".into()),
        (
            "custom_fields[0][label][custom]",
            "Organization name".into(),
        ),
    ]
}

pub fn form_body(fields: &[(&str, String)]) -> String {
    fields
        .iter()
        .map(|(key, value)| format!("{}={}", percent_encode(key), percent_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

pub fn session_url(status: u16, body: &str) -> Option<String> {
    if status != 200 {
        return None;
    }
    let session: Value = serde_json::from_str(body).ok()?;
    session
        .get("url")
        .and_then(Value::as_str)
        .filter(|url| url.starts_with(&format!("{CHECKOUT_ORIGIN}/")))
        .map(str::to_string)
}
