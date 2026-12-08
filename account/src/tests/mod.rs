use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

use futures_executor::block_on;
use futures_util::lock::Mutex;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;

use crate::email::Email;
use crate::seat_counter::{self, Storage};
use crate::text::hex;
use crate::{issue_for, route, Config, Incoming, Platform, Reply};

mod checkout;
mod email;
mod envelope;
mod fonts;
mod license;
mod module;
mod seat_counter_tests;
mod stripe;
mod worker;

pub const NOW: i64 = 1_760_000_000;
pub const SECRET: &str = "whsec_test";
pub const ROOT_KEY: &str = "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20";
pub const SUBKEY_WRAP: &str = "202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f";
pub const SENDABLE_ADDRESS: &str = "Whelk, 1 Example Street, Testville";
pub const STRIPE_KEY: &str = "sk_test_account";
pub const PRICE_MONTH: &str = "price_test_month";
pub const PRICE_YEAR: &str = "price_test_year";
pub const CHECKOUT_URL: &str = "https://checkout.stripe.com/c/pay/cs_test_a1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripeCall {
    pub path: String,
    pub form: String,
    pub secret_key: String,
}

pub struct Yield(bool);

impl Future for Yield {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            return Poll::Ready(());
        }
        self.0 = true;
        context.waker().wake_by_ref();
        Poll::Pending
    }
}

pub fn pause() -> Yield {
    Yield(false)
}

#[derive(Default)]
pub struct MemoryStorage {
    pub map: RefCell<HashMap<String, Value>>,
}

impl Storage for MemoryStorage {
    async fn get(&self, key: &str) -> Result<Option<Value>, String> {
        pause().await;
        Ok(self.map.borrow().get(key).cloned())
    }

    async fn put(&self, key: &str, value: Value) -> Result<(), String> {
        pause().await;
        self.map.borrow_mut().insert(key.to_string(), value);
        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<(), String> {
        pause().await;
        self.map.borrow_mut().remove(key);
        Ok(())
    }
}

#[derive(Default)]
pub struct CounterInstance {
    pub storage: MemoryStorage,
    gate: Mutex<()>,
}

impl CounterInstance {
    pub async fn fetch(&self, body: &[u8]) -> (u16, Value) {
        let body = match seat_counter::parse(body) {
            Ok(body) => body,
            Err(refusal) => return refusal,
        };
        let _gate = self.gate.lock().await;
        seat_counter::answer(&self.storage, &body)
            .await
            .expect("memory storage does not fail")
    }
}

#[derive(Default)]
pub struct Counters {
    instances: RefCell<HashMap<String, Rc<CounterInstance>>>,
}

impl Counters {
    pub fn get(&self, name: &str) -> Rc<CounterInstance> {
        self.instances
            .borrow_mut()
            .entry(name.to_string())
            .or_default()
            .clone()
    }
}

pub struct Fake {
    pub kv: Option<RefCell<HashMap<String, String>>>,
    pub counters: Option<Rc<Counters>>,
    pub email: bool,
    pub email_fails: Cell<bool>,
    pub sent: RefCell<Vec<Email>>,
    pub logs: RefCell<Vec<String>>,
    pub stripe_calls: RefCell<Vec<StripeCall>>,
    pub stripe_answer: RefCell<Result<(u16, String), String>>,
    pub modules: RefCell<Vec<String>>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            kv: Some(RefCell::default()),
            counters: None,
            email: true,
            email_fails: Cell::new(false),
            sent: RefCell::default(),
            logs: RefCell::default(),
            stripe_calls: RefCell::default(),
            stripe_answer: RefCell::new(Ok((
                200,
                json!({"id": "cs_test_a1", "url": CHECKOUT_URL}).to_string(),
            ))),
            modules: RefCell::default(),
        }
    }
}

impl Fake {
    pub fn with(entries: &[(&str, &str)]) -> Self {
        let fake = Self::default();
        for (key, value) in entries {
            fake.put(key, value);
        }
        fake
    }

    pub fn store(&self) -> HashMap<String, String> {
        self.kv
            .as_ref()
            .map(|kv| kv.borrow().clone())
            .unwrap_or_default()
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.store().get(key).cloned()
    }

    pub fn has(&self, key: &str) -> bool {
        self.store().contains_key(key)
    }

    pub fn put(&self, key: &str, value: &str) {
        if let Some(kv) = &self.kv {
            kv.borrow_mut().insert(key.into(), value.into());
        }
    }

    pub fn record(&self, subscription: &str) -> Value {
        serde_json::from_str(&self.get(subscription).expect("a stored record"))
            .expect("the record is JSON")
    }

    pub fn last_sent(&self) -> Option<Email> {
        self.sent.borrow().last().cloned()
    }
}

impl Platform for Fake {
    async fn kv_get(&self, key: &str) -> Result<Option<String>, String> {
        pause().await;
        Ok(self
            .kv
            .as_ref()
            .and_then(|kv| kv.borrow().get(key).cloned()))
    }

    async fn kv_put(&self, key: &str, value: &str, _: Option<u64>) -> Result<(), String> {
        pause().await;
        self.put(key, value);
        Ok(())
    }

    async fn kv_delete(&self, key: &str) -> Result<(), String> {
        pause().await;
        if let Some(kv) = &self.kv {
            kv.borrow_mut().remove(key);
        }
        Ok(())
    }

    async fn ask_seat_counter(
        &self,
        subscription: &str,
        body: &Value,
    ) -> Option<Result<Value, String>> {
        let counters = self.counters.as_ref()?;
        let instance = counters.get(subscription);
        Some(Ok(instance.fetch(body.to_string().as_bytes()).await.1))
    }

    async fn stripe_post(
        &self,
        path: &str,
        form: &str,
        secret_key: &str,
    ) -> Result<(u16, String), String> {
        pause().await;
        self.stripe_calls.borrow_mut().push(StripeCall {
            path: path.into(),
            form: form.into(),
            secret_key: secret_key.into(),
        });
        self.stripe_answer.borrow().clone()
    }

    async fn module_exists(&self, key: &str) -> Result<bool, String> {
        pause().await;
        Ok(self.modules.borrow().iter().any(|held| held == key))
    }

    fn has_email(&self) -> bool {
        self.email
    }

    async fn send_email(&self, email: &Email) -> Result<(), String> {
        if self.email_fails.get() {
            return Err("provider is down".into());
        }
        self.sent.borrow_mut().push(email.clone());
        Ok(())
    }

    fn log(&self, line: &str) {
        self.logs.borrow_mut().push(line.to_string());
    }

    fn random(&self, buffer: &mut [u8]) {
        getrandom::getrandom(buffer).expect("the host supplies randomness");
    }
}

pub fn keys() -> Config {
    Config {
        for_sale: true,
        stripe_webhook_secret: Some(SECRET.into()),
        stripe_secret_key: Some(STRIPE_KEY.into()),
        stripe_price_month: Some(PRICE_MONTH.into()),
        stripe_price_year: Some(PRICE_YEAR.into()),
        root_key: Some(ROOT_KEY.into()),
        root_kid: None,
        subkey_wrap: Some(SUBKEY_WRAP.into()),
        postal_address: Some(SENDABLE_ADDRESS.into()),
    }
}

pub fn closed() -> Config {
    Config {
        for_sale: false,
        ..keys()
    }
}

pub fn signed(body: &str, secret: &str, timestamp: i64) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any key length");
    mac.update(format!("{timestamp}.{body}").as_bytes());
    format!("t={timestamp},v1={}", hex(&mac.finalize().into_bytes()))
}

pub const PRODUCTION_ORIGIN: &str = "https://account.getwhelk.com";

pub struct Call<'a> {
    pub method: &'a str,
    pub origin: &'a str,
    pub path: &'a str,
    pub authorization: Option<&'a str>,
    pub signature: Option<&'a str>,
    pub body: &'a str,
}

impl Default for Call<'_> {
    fn default() -> Self {
        Self {
            method: "GET",
            origin: PRODUCTION_ORIGIN,
            path: "/",
            authorization: None,
            signature: None,
            body: "",
        }
    }
}

pub fn fetch(call: Call<'_>, config: &Config, fake: &Fake) -> Reply {
    block_on(fetch_async(call, config, fake))
}

pub async fn fetch_async(call: Call<'_>, config: &Config, fake: &Fake) -> Reply {
    let (path, query) = call.path.split_once('?').unwrap_or((call.path, ""));
    let query = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    let request = Incoming {
        method: call.method,
        origin: call.origin,
        path,
        query,
        authorization: call.authorization,
        stripe_signature: call.signature,
        body: call.body.as_bytes(),
    };
    route(&request, config, fake, NOW)
        .await
        .expect("the route answers")
}

pub fn get(path: &str, fake: &Fake) -> Reply {
    fetch(
        Call {
            path,
            ..Call::default()
        },
        &Config::default(),
        fake,
    )
}

pub fn deliver(body: &str, config: &Config, fake: &Fake) -> Reply {
    let signature = signed(body, SECRET, NOW);
    fetch(
        Call {
            method: "POST",
            path: "/stripe/webhook",
            signature: Some(&signature),
            body,
            ..Call::default()
        },
        config,
        fake,
    )
}

pub async fn pay_async(body: &str, config: &Config, fake: &Fake) -> Reply {
    let event: Value = serde_json::from_str(body).expect("the event is JSON");
    issue_for(&event, PRODUCTION_ORIGIN, config, fake, NOW)
        .await
        .expect("issue answers")
}

pub fn pay(body: &str, config: &Config, fake: &Fake) -> Reply {
    block_on(pay_async(body, config, fake))
}

pub struct Invoice<'a> {
    pub id: &'a str,
    pub subscription: &'a str,
    pub seats: i64,
    pub customer_name: &'a str,
    pub period_end: i64,
    pub legacy_subscription_field: bool,
    pub billing_reason: &'a str,
}

impl Default for Invoice<'_> {
    fn default() -> Self {
        Self {
            id: "evt_invoice",
            subscription: "sub_1",
            seats: 5,
            customer_name: "Ada Lovelace",
            period_end: 2_000_000_000,
            legacy_subscription_field: false,
            billing_reason: "subscription_cycle",
        }
    }
}

pub fn paid_invoice(invoice: Invoice<'_>) -> String {
    let mut object = json!({
        "object": "invoice",
        "id": "in_1",
        "billing_reason": invoice.billing_reason,
        "customer_name": invoice.customer_name,
        "customer_email": "ada@example.com",
        "lines": {"data": [{
            "quantity": invoice.seats,
            "period": {"start": 1_900_000_000, "end": invoice.period_end},
            "pricing": {"price_details": {"price": "price_month"}},
        }]},
    });
    if invoice.legacy_subscription_field {
        object["subscription"] = json!(invoice.subscription);
    } else {
        object["parent"] = json!({"subscription_details": {"subscription": invoice.subscription}});
    }
    json!({"id": invoice.id, "type": "invoice.paid", "data": {"object": object}}).to_string()
}

pub fn invoice() -> String {
    paid_invoice(Invoice::default())
}

pub fn completed_checkout(subscription: &str, team: &str, session: &str) -> String {
    json!({
        "id": "evt_checkout",
        "type": "checkout.session.completed",
        "data": {"object": {
            "object": "checkout.session",
            "id": session,
            "subscription": subscription,
            "customer_details": {"name": "Ada Lovelace", "email": "ada@example.com"},
            "custom_fields": [{"key": "team", "text": {"value": team}}],
        }},
    })
    .to_string()
}

pub fn checkout() -> String {
    completed_checkout("sub_1", "Acme", "cs_1")
}

pub fn indented_line_after(text: &str, label: &str) -> String {
    let mut lines = text.lines().skip_while(|line| *line != label);
    lines.next();
    lines
        .find(|line| line.starts_with("  "))
        .map(|line| line.trim().to_string())
        .unwrap_or_default()
}

pub fn sent_license(email: &Email) -> String {
    indented_line_after(&email.text, crate::email::LICENSE_LABEL)
}

pub fn sent_envelope(email: &Email) -> String {
    indented_line_after(&email.text, crate::email::KEY_LABEL)
}

pub fn sent_pull_token(email: &Email) -> String {
    indented_line_after(&email.text, crate::email::PULL_TOKEN_HEADING)
}

pub fn sent_seats(email: &Email) -> i64 {
    let first = email.text.lines().next().unwrap_or("");
    first
        .split_whitespace()
        .rev()
        .nth(1)
        .and_then(|count| count.parse().ok())
        .unwrap_or(-1)
}

pub fn org_claims(token: &str) -> Value {
    crate::license::claims_of(token).expect("the token carries claims")
}
