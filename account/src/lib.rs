use serde_json::{json, Map, Value};

pub mod checkout;
pub mod email;
pub mod envelope;
pub mod fonts;
pub mod license;
pub mod module;
pub mod page;
pub mod seat_counter;
pub mod stripe;
pub mod text;
pub mod tokens;

#[cfg(target_arch = "wasm32")]
mod edge;

use email::{can_send, dunning_message, license_message, Email};
use license::{
    expiry_for, import_root_key, mint_org_license, new_org_id, new_sub_key, Claims,
    ENTERPRISE_FEATURE, SIGNER_GRACE_DAYS,
};
use text::{hex, is_integer, js_number, js_string, number_value, or_value, truthy};

pub const LICENSES_FOR_SALE: bool = true;
const THIRTY_DAYS: u64 = 30 * 24 * 60 * 60;
const PASSPHRASE_TTL: u64 = 3600;
const JSON_HEADERS: [(&str, &str); 4] = [
    ("content-type", "application/json"),
    ("cache-control", "no-store"),
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "no-referrer"),
];

#[allow(async_fn_in_trait)]
pub trait Platform {
    async fn kv_get(&self, key: &str) -> Result<Option<String>, String>;
    async fn kv_put(&self, key: &str, value: &str, ttl: Option<u64>) -> Result<(), String>;
    async fn kv_delete(&self, key: &str) -> Result<(), String>;
    async fn ask_seat_counter(
        &self,
        subscription: &str,
        body: &Value,
    ) -> Option<Result<Value, String>>;
    async fn stripe_post(
        &self,
        path: &str,
        form: &str,
        secret_key: &str,
    ) -> Result<(u16, String), String>;
    async fn module_exists(&self, key: &str) -> Result<bool, String>;
    fn has_email(&self) -> bool;
    async fn send_email(&self, email: &Email) -> Result<(), String>;
    fn log(&self, line: &str);
    fn random(&self, buffer: &mut [u8]);
}

pub const ENV_NAMES: [&str; 8] = [
    "STRIPE_WEBHOOK_SECRET",
    "STRIPE_SECRET_KEY",
    "STRIPE_PRICE_MONTH",
    "STRIPE_PRICE_YEAR",
    "WHELK_ROOT_KEY",
    "WHELK_ROOT_KID",
    "WHELK_SUBKEY_WRAP",
    "POSTAL_ADDRESS",
];

#[derive(Default, Clone)]
pub struct Config {
    pub for_sale: bool,
    pub stripe_webhook_secret: Option<String>,
    pub stripe_secret_key: Option<String>,
    pub stripe_price_month: Option<String>,
    pub stripe_price_year: Option<String>,
    pub root_key: Option<String>,
    pub root_kid: Option<String>,
    pub subkey_wrap: Option<String>,
    pub postal_address: Option<String>,
}

fn filled(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !value.is_empty())
}

impl Config {
    pub fn from_env(read: impl Fn(&str) -> Option<String>) -> Self {
        let [webhook, secret_key, month, year, root_key, root_kid, wrap, postal] =
            ENV_NAMES.map(read);
        Self {
            for_sale: LICENSES_FOR_SALE,
            stripe_webhook_secret: webhook,
            stripe_secret_key: secret_key,
            stripe_price_month: month,
            stripe_price_year: year,
            root_key,
            root_kid,
            subkey_wrap: wrap,
            postal_address: postal,
        }
    }

    fn price_for(&self, term: checkout::Term) -> Option<&str> {
        filled(match term {
            checkout::Term::Month => &self.stripe_price_month,
            checkout::Term::Year => &self.stripe_price_year,
        })
    }

    fn postal(&self) -> Option<&str> {
        self.postal_address.as_deref()
    }

    fn root_key(&self) -> Option<&str> {
        self.root_key.as_deref().filter(|key| !key.is_empty())
    }
}

pub struct Incoming<'a> {
    pub method: &'a str,
    pub origin: &'a str,
    pub path: &'a str,
    pub query: Vec<(String, String)>,
    pub authorization: Option<&'a str>,
    pub stripe_signature: Option<&'a str>,
    pub body: &'a [u8],
}

#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    pub stream: Option<String>,
}

impl Reply {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

pub fn json_reply(body: Value, status: u16) -> Reply {
    Reply {
        status,
        headers: JSON_HEADERS
            .iter()
            .map(|(k, v)| (*k, v.to_string()))
            .collect(),
        body: body.to_string().into_bytes(),
        stream: None,
    }
}

pub fn page_policy() -> String {
    policy_with("form-action 'none'")
}

pub fn buy_page_policy() -> String {
    policy_with(&format!("form-action 'self' {}", checkout::CHECKOUT_ORIGIN))
}

fn policy_with(form_action: &str) -> String {
    [
        "default-src 'none'",
        "style-src 'unsafe-inline'",
        "font-src 'self'",
        "base-uri 'none'",
        form_action,
        "frame-ancestors 'none'",
    ]
    .join("; ")
}

fn page_reply(status: u16, body: String, policy: String) -> Reply {
    Reply {
        status,
        headers: vec![
            ("content-type", "text/html; charset=utf-8".into()),
            ("cache-control", "no-store".into()),
            ("x-content-type-options", "nosniff".into()),
            ("referrer-policy", "no-referrer".into()),
            ("content-security-policy", policy),
        ],
        body: body.into_bytes(),
        stream: None,
    }
}

fn html(body: String) -> Reply {
    page_reply(200, body, page_policy())
}

fn account_root(config: &Config) -> Reply {
    match config.for_sale {
        true => page_reply(200, page::buy_page(), buy_page_policy()),
        false => html(page::account_page()),
    }
}

fn redirect(location: String) -> Reply {
    Reply {
        status: 303,
        headers: vec![
            ("location", location),
            ("cache-control", "no-store".into()),
            ("referrer-policy", "no-referrer".into()),
        ],
        body: Vec::new(),
        stream: None,
    }
}

pub async fn route(
    request: &Incoming<'_>,
    config: &Config,
    platform: &impl Platform,
    now: i64,
) -> Result<Reply, String> {
    let (method, path) = (request.method, request.path);
    if path == "/stripe/webhook" && method == "POST" {
        return handle_webhook(request, config, platform, now).await;
    }
    if path == "/license" && method == "GET" {
        return handle_license_pull(request, platform).await;
    }
    if let Some(rest) = path.strip_prefix("/module/").filter(|_| method == "GET") {
        return handle_module(rest, request, platform, now).await;
    }
    if method == "GET" {
        if let Some(served) = fonts::font(path) {
            return Ok(Reply {
                status: 200,
                headers: vec![
                    ("content-type", served.content_type.into()),
                    ("cache-control", "public, max-age=604800".into()),
                    ("x-content-type-options", "nosniff".into()),
                ],
                body: served.body.to_vec(),
                stream: None,
            });
        }
    }
    if path == "/" && method == "GET" {
        return Ok(account_root(config));
    }
    if path == "/checkout" && method == "POST" && config.for_sale {
        return handle_checkout(request, config, platform).await;
    }
    if path == "/setup" && method == "GET" {
        return handle_setup_code(request, platform).await;
    }
    if path == "/health" {
        return Ok(json_reply(json!({"ok": true}), 200));
    }
    Ok(json_reply(json!({"error": "not found"}), 404))
}

async fn handle_checkout(
    request: &Incoming<'_>,
    config: &Config,
    platform: &impl Platform,
) -> Result<Reply, String> {
    let Some(order) = checkout::parse_order(request.body) else {
        return Ok(page_reply(400, page::order_refused_page(), page_policy()));
    };
    let secret_key = filled(&config.stripe_secret_key);
    let (Some(secret_key), Some(price)) = (secret_key, config.price_for(order.term)) else {
        return Ok(page_reply(503, page::checkout_failed_page(), page_policy()));
    };
    let fields = checkout::session_fields(&order, price, request.origin);
    let form = checkout::form_body(&fields);
    let answer = platform
        .stripe_post(checkout::SESSIONS_PATH, &form, secret_key)
        .await;
    let url = match &answer {
        Ok((status, body)) => checkout::session_url(*status, body),
        Err(_) => None,
    };
    if let Some(url) = url {
        return Ok(redirect(url));
    }
    let status = answer.as_ref().map_or(0, |(status, _)| *status);
    platform.log(
        &json!({
            "route": "/checkout",
            "stripe_status": status,
            "reason": "Stripe did not return a Checkout Session URL.",
        })
        .to_string(),
    );
    Ok(page_reply(502, page::checkout_failed_page(), page_policy()))
}

fn pass_key(session: &str) -> String {
    format!("pass:{session}")
}

fn pending_key(subscription: &str) -> String {
    format!("pending:{subscription}")
}

fn org_key(org: &str) -> String {
    format!("team:{org}")
}

fn pull_key(token: &str) -> String {
    format!("pull:{token}")
}

fn license_key(subscription: &str) -> String {
    format!("license:{subscription}")
}

fn deleted_key(subscription: &str) -> String {
    format!("deleted:{subscription}")
}

fn making_key(subscription: &str) -> String {
    format!("making:{subscription}")
}

fn shown_key(session: &str) -> String {
    format!("shown:{session}")
}

fn deferred_key(pending: &Value, subscription: &str) -> String {
    let source = pending
        .get("event")
        .and_then(Value::as_str)
        .filter(|event| !event.is_empty())
        .unwrap_or(subscription);
    format!("deferred:{source}")
}

pub fn is_checkout_session(session: &str) -> bool {
    let rest = session
        .strip_prefix("cs_live_")
        .or_else(|| session.strip_prefix("cs_test_"));
    rest.is_some_and(|rest| {
        (1..=255).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

async fn read_passphrase(platform: &impl Platform, session: &str) -> Option<String> {
    platform
        .kv_get(&pass_key(session))
        .await
        .ok()
        .flatten()
        .filter(|code| !code.is_empty())
}

async fn handle_setup_code(
    request: &Incoming<'_>,
    platform: &impl Platform,
) -> Result<Reply, String> {
    let session = request
        .query
        .iter()
        .find(|(key, _)| key == "session_id")
        .map_or("", |(_, value)| value.as_str());
    if !is_checkout_session(session) {
        return Ok(json_reply(json!({"error": "not found"}), 404));
    }
    let code = match read_passphrase(platform, session).await {
        Some(code) if take_setup_code(platform, session).await? => Some(code),
        _ => None,
    };
    Ok(html(match code {
        Some(code) => page::setup_code_page(&code),
        None => page::setup_code_gone_page(),
    }))
}

async fn take_setup_code(platform: &impl Platform, session: &str) -> Result<bool, String> {
    if claim_event(platform, session, &shown_key(session)).await? == Some(false) {
        return Ok(false);
    }
    platform.kv_delete(&pass_key(session)).await?;
    Ok(true)
}

fn issue_refusal(event: &Value, config: &Config, platform: &impl Platform) -> Option<Reply> {
    if !config.for_sale {
        return Some(refuse_issue(event, platform));
    }
    if config.root_key().is_none() {
        return Some(json_reply(json!({"error": "no signing key"}), 503));
    }
    if !can_send(platform, config.postal()) {
        return Some(json_reply(
            json!({"error": "cannot deliver a license yet"}),
            503,
        ));
    }
    None
}

fn refuse_issue(event: &Value, platform: &impl Platform) -> Reply {
    platform.log(
        &json!({
            "route": "/stripe/webhook",
            "stripe_event": or_value(event.get("id")).cloned().unwrap_or(json!("")),
            "type": or_value(event.get("type")).cloned().unwrap_or(json!("")),
            "issued": false,
            "reason": "License issue is off. Set LICENSES_FOR_SALE to issue a license on a paid invoice.",
        })
        .to_string(),
    );
    json_reply(
        json!({"ok": true, "issued": 0, "ignored": "license issue is off"}),
        200,
    )
}

async fn handle_webhook(
    request: &Incoming<'_>,
    config: &Config,
    platform: &impl Platform,
    now: i64,
) -> Result<Reply, String> {
    let body = String::from_utf8_lossy(request.body);
    if !stripe::verify_webhook(
        &body,
        request.stripe_signature,
        config.stripe_webhook_secret.as_deref(),
        now,
    ) {
        return Ok(json_reply(json!({"error": "signature"}), 400));
    }
    let Ok(event) = serde_json::from_str::<Value>(&body) else {
        return Ok(json_reply(json!({"error": "not json"}), 400));
    };
    if event.is_null() {
        return Err("a signed webhook body is the JSON null, which names no event".into());
    }
    match event.get("type").and_then(Value::as_str) {
        Some("checkout.session.completed") => {
            record_organization(&event, request.origin, config, platform, now).await
        }
        Some("invoice.paid") => issue_for(&event, request.origin, config, platform, now).await,
        Some("invoice.payment_failed") => warn_payment_failed(&event, config, platform).await,
        Some("customer.subscription.deleted") => {
            forget_subscription(&event, platform, now).await?;
            Ok(json_reply(json!({"ok": true}), 200))
        }
        _ => {
            let mut answer = Map::new();
            answer.insert("ok".into(), json!(true));
            if let Some(kind) = event.get("type") {
                answer.insert("ignored".into(), kind.clone());
            }
            Ok(json_reply(Value::Object(answer), 200))
        }
    }
}

async fn forget_subscription(
    event: &Value,
    platform: &impl Platform,
    now: i64,
) -> Result<(), String> {
    let subscription = subscription_of(event);
    let record = read_subscription(platform, &subscription).await;
    if truthy(record.get("team_id")) {
        platform
            .kv_delete(&org_key(&js_string(record.get("team_id"))))
            .await?;
    }
    if truthy(record.get("pull_token")) {
        platform
            .kv_delete(&pull_key(&js_string(record.get("pull_token"))))
            .await?;
    }
    platform.kv_delete(&license_key(&subscription)).await?;
    platform.kv_delete(&pending_key(&subscription)).await?;
    platform.kv_delete(&subscription).await?;
    platform
        .kv_put(
            &deleted_key(&subscription),
            &now.to_string(),
            Some(THIRTY_DAYS),
        )
        .await
}

fn object_of(event: &Value) -> &Value {
    static EMPTY: Value = Value::Null;
    or_value(event.get("data").and_then(|data| data.get("object"))).unwrap_or(&EMPTY)
}

fn field<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter()
        .try_fold(value, |value, key| or_value(value.get(*key)))
}

async fn warn_payment_failed(
    event: &Value,
    config: &Config,
    platform: &impl Platform,
) -> Result<Reply, String> {
    let object = object_of(event);
    let subscription = subscription_of(event);
    if subscription_deleted(platform, &subscription).await? {
        return Ok(json_reply(
            json!({"ok": true, "ignored": "subscription cancelled"}),
            200,
        ));
    }
    let record = read_subscription(platform, &subscription).await;
    let team = [record.get("team"), object.get("customer_name")]
        .into_iter()
        .find(|value| truthy(*value))
        .map_or("your organization".to_string(), js_string);
    let to = object.get("customer_email");
    if !truthy(to) {
        return Ok(json_reply(
            json!({"ok": true, "ignored": "no address on the invoice"}),
            200,
        ));
    }
    let start = js_number(field(seat_line(object), &["period", "start"]));
    let first_invoice =
        object.get("billing_reason").and_then(Value::as_str) == Some("subscription_create");
    let ends_at = if first_invoice || start == 0.0 || start.is_nan() {
        0.0
    } else {
        start + (SIGNER_GRACE_DAYS * 24 * 60 * 60) as f64
    };
    let attempt = js_number(object.get("next_payment_attempt"));
    let attempt_at = if attempt.is_nan() { 0.0 } else { attempt };
    let warned = match dunning_message(&team, attempt_at, ends_at) {
        Ok(message) => email::send(platform, config.postal(), Some(&js_string(to)), message)
            .await
            .is_ok(),
        Err(_) => false,
    };
    Ok(json_reply(json!({"ok": true, "warned": warned}), 200))
}

pub fn subscription_of(event: &Value) -> String {
    let object = object_of(event);
    field(object, &["parent", "subscription_details", "subscription"])
        .or_else(|| or_value(object.get("subscription")))
        .or_else(|| or_value(object.get("id")))
        .map_or(String::new(), |value| js_string(Some(value)))
}

fn seat_line(object: &Value) -> &Value {
    static EMPTY: Value = Value::Null;
    or_value(
        object
            .get("lines")
            .and_then(|lines| lines.get("data"))
            .and_then(|data| data.get(0)),
    )
    .unwrap_or(&EMPTY)
}

fn organization_of(object: &Value) -> String {
    let custom = object
        .get("custom_fields")
        .and_then(Value::as_array)
        .and_then(|fields| {
            fields.iter().find(|f| {
                f.get("key").and_then(Value::as_str) == Some(checkout::ORGANIZATION_FIELD)
            })
        });
    [
        custom
            .and_then(|f| f.get("text"))
            .and_then(|t| t.get("value")),
        object.get("customer_details").and_then(|d| d.get("name")),
        object.get("customer_details").and_then(|d| d.get("email")),
    ]
    .into_iter()
    .find(|value| truthy(*value))
    .map_or(String::new(), js_string)
}

async fn record_organization(
    event: &Value,
    origin: &str,
    config: &Config,
    platform: &impl Platform,
    now: i64,
) -> Result<Reply, String> {
    let object = object_of(event);
    let subscription = subscription_of(event);
    if subscription.is_empty() {
        return Ok(json_reply(
            json!({"ok": true, "ignored": "no subscription"}),
            200,
        ));
    }
    if subscription_deleted(platform, &subscription).await? {
        return Ok(json_reply(
            json!({"ok": true, "ignored": "subscription cancelled"}),
            200,
        ));
    }
    let organization = organization_of(object);
    if organization.is_empty() {
        return Ok(json_reply(
            json!({"ok": true, "ignored": "no team name"}),
            200,
        ));
    }

    let record = read_subscription(platform, &subscription).await;
    let wrap = filled(&config.subkey_wrap);
    let first = !truthy(record.get("sub_key_public"));
    if first && wrap.is_none() {
        return Ok(json_reply(
            json!({"error": "no sub-key wrapping secret"}),
            503,
        ));
    }
    let making = making_key(&subscription);
    if first && claim_event(platform, &subscription, &making).await? == Some(false) {
        return Ok(json_reply(
            json!({"error": "another delivery is recording this subscription"}),
            503,
        ));
    }
    let checkout = Checkout {
        object,
        subscription: &subscription,
        organization: &organization,
        wrap: wrap.unwrap_or(""),
    };
    let stored = store_organization(platform, checkout, record, now).await;
    if first && stored.is_err() {
        release_event(platform, &subscription, &making).await;
    }
    let record = stored?;

    let to = field(object, &["customer_details", "email"]).map(|to| js_string(Some(to)));
    let deferred = Deferred {
        event,
        origin,
        subscription: &subscription,
        record: &record,
        to: to.as_deref(),
    };
    issue_deferred(config, platform, deferred, now).await
}

struct Checkout<'a> {
    object: &'a Value,
    subscription: &'a str,
    organization: &'a str,
    wrap: &'a str,
}

async fn store_organization(
    platform: &impl Platform,
    checkout: Checkout<'_>,
    mut record: Map<String, Value>,
    now: i64,
) -> Result<Map<String, Value>, String> {
    let subscription = checkout.subscription;
    let team_id = if truthy(record.get("team_id")) {
        js_string(record.get("team_id"))
    } else {
        new_org_id(&|buffer| platform.random(buffer))
    };
    record.insert("team".into(), json!(checkout.organization));
    record.insert("team_id".into(), json!(team_id));
    record.insert("recorded_at".into(), json!(now));

    if !truthy(record.get("sub_key_public")) {
        let random = |buffer: &mut [u8]| platform.random(buffer);
        let (seed_hex, public_hex) = new_sub_key(&random);
        let passphrase = passphrase_for(platform, checkout.object.get("id")).await?;
        let envelope = envelope::seal_with_passphrase(&seed_hex, &passphrase, &random)?;
        let wrapped = envelope::seal_at_rest(&seed_hex, checkout.wrap, &random)?;
        record.insert("sub_key_public".into(), json!(public_hex));
        record.insert("sub_key_wrapped".into(), json!(wrapped));
        record.insert("sub_key_envelope".into(), json!(envelope));
    }

    if !truthy(record.get("pull_token")) {
        let mut bytes = [0u8; 32];
        platform.random(&mut bytes);
        let pull_token = hex(&bytes);
        platform
            .kv_put(&pull_key(&pull_token), subscription, None)
            .await?;
        record.insert("pull_token".into(), json!(pull_token));
    }

    platform
        .kv_put(&org_key(&team_id), subscription, None)
        .await?;
    platform
        .kv_put(
            subscription,
            &Value::Object(record.clone()).to_string(),
            None,
        )
        .await?;
    Ok(record)
}

async fn passphrase_for(
    platform: &impl Platform,
    session: Option<&Value>,
) -> Result<String, String> {
    if truthy(session) {
        if let Some(existing) = read_passphrase(platform, &js_string(session)).await {
            return Ok(existing);
        }
    }
    let fresh = envelope::new_passphrase(&|buffer| platform.random(buffer));
    platform
        .kv_put(&pass_key(&js_string(session)), &fresh, Some(PASSPHRASE_TTL))
        .await?;
    Ok(fresh)
}

async fn subscription_deleted(
    platform: &impl Platform,
    subscription: &str,
) -> Result<bool, String> {
    Ok(platform
        .kv_get(&deleted_key(subscription))
        .await?
        .is_some_and(|value| !value.is_empty()))
}

pub fn bearer_token(header: Option<&str>) -> Option<String> {
    let header = header.unwrap_or("").trim();
    let rest = header
        .get(..6)
        .filter(|prefix| prefix.eq_ignore_ascii_case("bearer"))
        .map(|_| &header[6..])?;
    let token = rest.trim_start();
    if token.len() == rest.len()
        || token.len() != 64
        || !token.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    Some(token.to_lowercase())
}

async fn handle_license_pull(
    request: &Incoming<'_>,
    platform: &impl Platform,
) -> Result<Reply, String> {
    let Some(token) = bearer_token(request.authorization) else {
        return Ok(json_reply(
            json!({"error": "a bearer token is required"}),
            401,
        ));
    };
    let Some(subscription) = platform
        .kv_get(&pull_key(&token))
        .await?
        .filter(|s| !s.is_empty())
    else {
        return Ok(json_reply(json!({"error": "unknown pull token"}), 404));
    };
    let Some(license) = platform
        .kv_get(&license_key(&subscription))
        .await?
        .filter(|l| !l.is_empty())
    else {
        return Ok(json_reply(json!({"error": "no license issued yet"}), 404));
    };
    let mut body = Map::new();
    body.insert("license".into(), json!(license));
    body.insert("subscription".into(), json!(subscription));
    let record = read_subscription(platform, &subscription).await;
    if truthy(record.get("team_id")) {
        body.insert("org".into(), record["team_id"].clone());
    }
    if record.get("seats").is_some_and(is_integer_value) {
        body.insert("seats".into(), record["seats"].clone());
    }
    if let Some(claims) = license::claims_of(&license) {
        if !body.contains_key("org") && truthy(claims.get("org")) {
            body.insert("org".into(), claims["org"].clone());
        }
        if !body.contains_key("seats") && claims.get("seats").is_some_and(is_integer_value) {
            body.insert("seats".into(), claims["seats"].clone());
        }
        if claims.get("exp").is_some_and(is_integer_value) {
            body.insert("exp".into(), claims["exp"].clone());
        }
    }
    Ok(json_reply(Value::Object(body), 200))
}

fn refuse_module(status: u16, sentence: &str) -> Reply {
    json_reply(json!({"error": sentence}), status)
}

async fn paid_and_current(
    platform: &impl Platform,
    subscription: &str,
    now: i64,
) -> Result<bool, String> {
    if subscription_deleted(platform, subscription).await? {
        return Ok(false);
    }
    let license = platform.kv_get(&license_key(subscription)).await?;
    let expiry = license
        .as_deref()
        .and_then(license::claims_of)
        .and_then(|claims| claims.get("exp").and_then(Value::as_f64));
    Ok(expiry.is_some_and(|exp| exp >= now as f64))
}

async fn handle_module(
    rest: &str,
    request: &Incoming<'_>,
    platform: &impl Platform,
    now: i64,
) -> Result<Reply, String> {
    let Some(download) = module::download_of(rest) else {
        return Ok(refuse_module(
            404,
            "Ask for linux-x86_64, linux-aarch64 or macos-aarch64, because Whelk has no Enterprise module for this platform.",
        ));
    };
    let asked = request
        .query
        .iter()
        .find(|(key, _)| key == "version")
        .map(|(_, value)| value.as_str());
    let Some(version) = module::version_of(asked) else {
        return Ok(refuse_module(
            400,
            "Give a release number such as 1.2.0 as the version, or leave it out to get the latest module.",
        ));
    };
    let subscription = match bearer_token(request.authorization) {
        Some(token) => platform
            .kv_get(&pull_key(&token))
            .await?
            .filter(|subscription| !subscription.is_empty()),
        None => None,
    };
    let Some(subscription) = subscription else {
        return Ok(refuse_module(
            401,
            "Send the pull token from your license email as a Bearer token, then try again.",
        ));
    };
    if !paid_and_current(platform, &subscription, now).await? {
        return Ok(refuse_module(
            402,
            "Pay the open invoice from Stripe and try again, because this subscription is not paid and current.",
        ));
    }
    let key = download.key(version);
    if !platform.module_exists(&key).await? {
        return Ok(refuse_module(
            404,
            "Leave out the version to get the latest module, because no module is published for this platform and version.",
        ));
    }
    Ok(Reply {
        status: 200,
        headers: vec![
            ("content-type", download.content_type().into()),
            (
                "content-disposition",
                format!("attachment; filename=\"{}\"", download.file_name()),
            ),
            ("cache-control", "no-store".into()),
            ("x-content-type-options", "nosniff".into()),
        ],
        body: Vec::new(),
        stream: Some(key),
    })
}

fn is_integer_value(value: &Value) -> bool {
    value.as_f64().is_some_and(is_integer)
}

async fn read_pending(platform: &impl Platform, subscription: &str) -> Option<Value> {
    let raw = platform
        .kv_get(&pending_key(subscription))
        .await
        .ok()
        .flatten()?;
    if raw.is_empty() {
        return None;
    }
    serde_json::from_str::<Value>(&raw)
        .ok()
        .filter(|pending| truthy(Some(pending)))
}

struct Deferred<'a> {
    event: &'a Value,
    origin: &'a str,
    subscription: &'a str,
    record: &'a Map<String, Value>,
    to: Option<&'a str>,
}

async fn issue_deferred(
    config: &Config,
    platform: &impl Platform,
    deferred: Deferred<'_>,
    now: i64,
) -> Result<Reply, String> {
    let subscription = deferred.subscription;
    let Some(pending) = read_pending(platform, subscription).await else {
        return Ok(json_reply(json!({"ok": true}), 200));
    };
    if let Some(refusal) = issue_refusal(deferred.event, config, platform) {
        return Ok(refusal);
    }
    let seen = deferred_key(&pending, subscription);
    if claim_event(platform, subscription, &seen).await? == Some(false) {
        return Ok(json_reply(json!({"ok": true, "duplicate": true}), 200));
    }
    let issue = Issue {
        origin: deferred.origin,
        subscription,
        record: deferred.record,
        seats: pending
            .get("seats")
            .and_then(Value::as_f64)
            .unwrap_or(f64::NAN),
        period_end: pending.get("period_end"),
        to: deferred.to,
    };
    let reply = issue_org_license(config, platform, issue, now).await?;
    if reply.status == 200 {
        remember_event(platform, &seen).await?;
        platform.kv_delete(&pending_key(subscription)).await?;
    } else {
        release_event(platform, subscription, &seen).await;
    }
    Ok(reply)
}

async fn read_subscription(platform: &impl Platform, subscription: &str) -> Map<String, Value> {
    match platform.kv_get(subscription).await {
        Ok(Some(raw)) if !raw.is_empty() => match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Object(record)) => record,
            _ => Map::new(),
        },
        _ => Map::new(),
    }
}

pub async fn issue_for(
    event: &Value,
    origin: &str,
    config: &Config,
    platform: &impl Platform,
    now: i64,
) -> Result<Reply, String> {
    if let Some(refusal) = issue_refusal(event, config, platform) {
        return Ok(refusal);
    }
    let event_id = or_value(event.get("id"))
        .map(|id| js_string(Some(id)))
        .unwrap_or_default();
    let seen = if event_id.is_empty() {
        String::new()
    } else {
        format!("event:{event_id}")
    };
    if claim_event(platform, &subscription_of(event), &seen).await? == Some(false) {
        return Ok(json_reply(json!({"ok": true, "duplicate": true}), 200));
    }

    let object = object_of(event);
    let line = seat_line(object);
    let quantity = or_value(line.get("quantity"))
        .or_else(|| or_value(object.get("quantity")))
        .cloned()
        .unwrap_or(json!(0));
    let seats = js_number(Some(&quantity));
    if !is_integer(seats) || seats < 1.0 {
        return Ok(json_reply(
            json!({"error": "no seat count in the event"}),
            400,
        ));
    }

    let subscription = subscription_of(event);
    if subscription_deleted(platform, &subscription).await? {
        return Ok(json_reply(
            json!({"ok": true, "ignored": "subscription cancelled"}),
            200,
        ));
    }
    let record = read_subscription(platform, &subscription).await;
    let period_end = field(line, &["period", "end"]).cloned().unwrap_or(json!(0));

    let missing_sub_key = !truthy(record.get("sub_key_public"));
    let first_without_team = object.get("billing_reason").and_then(Value::as_str)
        == Some("subscription_create")
        && !truthy(record.get("team"));
    if missing_sub_key || first_without_team {
        platform
            .kv_put(
                &pending_key(&subscription),
                &json!({"seats": number_value(seats), "period_end": period_end, "event": seen})
                    .to_string(),
                None,
            )
            .await?;
        remember_event(platform, &seen).await?;
        return Ok(json_reply(
            json!({"ok": true, "deferred": "waiting for the team and sub-key"}),
            200,
        ));
    }

    let to = or_value(object.get("customer_email")).map(|to| js_string(Some(to)));
    let issue = Issue {
        origin,
        subscription: &subscription,
        record: &record,
        seats,
        period_end: Some(&period_end),
        to: to.as_deref(),
    };
    let reply = issue_org_license(config, platform, issue, now).await?;
    if reply.status == 200 {
        remember_event(platform, &seen).await?;
    } else {
        release_event(platform, &subscription, &seen).await;
    }
    Ok(reply)
}

async fn claim_event(
    platform: &impl Platform,
    subscription: &str,
    seen: &str,
) -> Result<Option<bool>, String> {
    if seen.is_empty() {
        return Ok(None);
    }
    let ask = json!({"op": seat_counter::CLAIM, "key": seen});
    if let Some(Ok(answer)) = platform.ask_seat_counter(subscription, &ask).await {
        match answer.get("claimed") {
            Some(Value::Bool(false)) => return Ok(Some(false)),
            Some(Value::Bool(true)) => return Ok(Some(true)),
            _ => {}
        }
    }
    if platform
        .kv_get(seen)
        .await?
        .is_some_and(|value| !value.is_empty())
    {
        return Ok(Some(false));
    }
    Ok(Some(true))
}

async fn remember_event(platform: &impl Platform, seen: &str) -> Result<(), String> {
    if seen.is_empty() {
        return Ok(());
    }
    platform.kv_put(seen, "1", Some(THIRTY_DAYS)).await
}

async fn release_event(platform: &impl Platform, subscription: &str, seen: &str) {
    if seen.is_empty() {
        return;
    }
    let release = json!({"op": seat_counter::RELEASE, "key": seen});
    let _ = platform.ask_seat_counter(subscription, &release).await;
}

struct Issue<'a> {
    origin: &'a str,
    subscription: &'a str,
    record: &'a Map<String, Value>,
    seats: f64,
    period_end: Option<&'a Value>,
    to: Option<&'a str>,
}

async fn issue_org_license(
    config: &Config,
    platform: &impl Platform,
    issue: Issue<'_>,
    now: i64,
) -> Result<Reply, String> {
    let Some(root_key) = config.root_key() else {
        return Ok(json_reply(json!({"error": "no signing key"}), 503));
    };
    if !can_send(platform, config.postal()) {
        return Ok(json_reply(
            json!({"error": "cannot deliver a license yet"}),
            503,
        ));
    }
    let record = issue.record;
    let key = import_root_key(root_key)?;
    let org = or_value(record.get("team_id"))
        .map(|v| js_string(Some(v)))
        .unwrap_or_default();
    let sub_key = record
        .get("sub_key_public")
        .and_then(Value::as_str)
        .unwrap_or("");
    let period_end = match issue.period_end {
        None | Some(Value::Null) => 0.0,
        other => js_number(other),
    };
    let token = mint_org_license(
        &key,
        &Claims {
            org: &org,
            seats: issue.seats,
            features: vec![ENTERPRISE_FEATURE],
            sub_key_public_hex: sub_key,
            issued_at: now as f64,
            not_before: 0.0,
            expires_at: expiry_for(period_end, now),
            kid: config.root_kid.as_deref().unwrap_or(""),
        },
    )?;

    let message = license_message(
        issue.origin,
        &js_string(record.get("team")),
        &token,
        &js_string(record.get("sub_key_envelope")),
        issue.seats,
        record.get("pull_token").and_then(Value::as_str),
    );
    if email::send(platform, config.postal(), issue.to, message)
        .await
        .is_err()
    {
        return Ok(json_reply(
            json!({"error": "could not send the license"}),
            503,
        ));
    }

    platform
        .kv_put(&org_key(&org), issue.subscription, None)
        .await?;
    platform
        .kv_put(&license_key(issue.subscription), &token, None)
        .await?;
    let mut stored = record.clone();
    stored.insert("seats".into(), number_value(issue.seats));
    stored.insert("issued_at".into(), json!(now));
    platform
        .kv_put(issue.subscription, &Value::Object(stored).to_string(), None)
        .await?;

    Ok(json_reply(
        json!({"ok": true, "issued": 1, "seats": number_value(issue.seats)}),
        200,
    ))
}

#[cfg(test)]
mod tests;
