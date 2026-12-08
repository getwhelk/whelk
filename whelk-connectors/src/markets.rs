use crate::{Connector, ConnectorError, ConnectorTool};

const HOST: &str = "api.frankfurter.dev";

const MAX_RESPONSE_BYTES: usize = 128 * 1024;

pub struct MarketsConnector {
    curl: String,
    check_egress: bool,
}

impl Default for MarketsConnector {
    fn default() -> Self {
        MarketsConnector::new()
    }
}

impl MarketsConnector {
    pub fn new() -> Self {
        MarketsConnector {
            curl: "curl".to_string(),
            check_egress: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn stub(curl: impl Into<String>) -> Self {
        MarketsConnector {
            curl: curl.into(),
            check_egress: false,
        }
    }
}

impl Connector for MarketsConnector {
    fn id(&self) -> &str {
        "markets"
    }

    fn badged(&self) -> bool {
        true
    }

    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Declared(vec![HOST.to_string()])
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![ConnectorTool {
            name: "exchange_rate".to_string(),
            description: "Daily reference exchange rates from central banks. Give a base currency \
                 and one or more quote currencies as ISO codes, and optionally an amount to \
                 convert. Currency only: this does not quote shares or crypto."
                .to_string(),
            parameters_schema: serde_json::json!({
                "type": "object",
                "properties": {
                    "base": { "type": "string", "description": "ISO code, e.g. USD" },
                    "quotes": {
                        "type": "string",
                        "description": "one or more ISO codes, comma separated, e.g. EUR,GBP"
                    },
                    "amount": {
                        "type": "number",
                        "description": "optional: convert this much of the base currency"
                    }
                },
                "required": ["base", "quotes"]
            }),
            requires_permission: false,
            reaches_third_party: true,
            cost_micros: None,
        }]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        if tool != "exchange_rate" {
            return Err(ConnectorError::UnknownTool(tool.to_string()));
        }
        let base = currency(args, "base")?;
        let quotes = args
            .get("quotes")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .split(',')
            .map(|c| c.trim().to_ascii_uppercase())
            .filter(|c| !c.is_empty())
            .collect::<Vec<_>>();
        if quotes.is_empty() {
            return Err(ConnectorError::Failed(
                "`quotes` is required: one or more ISO currency codes, comma separated."
                    .to_string(),
            ));
        }
        for quote in &quotes {
            if !is_iso_code(quote) {
                return Err(ConnectorError::Failed(format!(
                    "`{quote}` is not an ISO currency code. Use three letters, like EUR."
                )));
            }
        }
        let amount = args.get("amount").and_then(serde_json::Value::as_f64);

        let body = self.get(&[("base", base.clone()), ("quotes", quotes.join(","))])?;
        format_rates(&body, &base, amount)
    }
}

impl MarketsConnector {
    fn get(&self, params: &[(&str, String)]) -> Result<String, ConnectorError> {
        let url = format!("https://{HOST}/v2/rates");
        let target = crate::egress_guard::parse_http_url(&url).map_err(ConnectorError::Failed)?;
        let policy = self.egress();
        if !policy.admits(&target.host) {
            return Err(ConnectorError::Failed(policy.refusal(&target.host)));
        }
        let mut extra: Vec<String> = Vec::new();
        if self.check_egress {
            let addr = crate::egress_guard::validated_addr(&target.host, target.port)
                .map_err(ConnectorError::Failed)?
                .ip();
            extra.push("--resolve".to_string());
            extra.push(format!("{}:{}:{}", target.host, target.port, addr));
        }

        let mut command = crate::child_env::command(&self.curl);
        command.args([
            "-sS",
            "--connect-timeout",
            "5",
            "--max-time",
            "15",
            "--proto",
            "=https",
            "-G",
        ]);
        command.args(&extra);
        for (key, value) in params {
            command.args(["--data-urlencode", &format!("{key}={value}")]);
        }
        command.arg(&url);

        let output = command.output().map_err(|e| {
            ConnectorError::Failed(format!("Could not run curl for the rate lookup: {e}"))
        })?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(ConnectorError::Failed(format!(
                "The rate service could not be reached. {reason}"
            )));
        }
        let mut body = output.stdout;
        body.truncate(MAX_RESPONSE_BYTES);
        Ok(String::from_utf8_lossy(&body).to_string())
    }
}

fn currency(args: &serde_json::Value, key: &str) -> Result<String, ConnectorError> {
    let raw = args
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    if !is_iso_code(&raw) {
        return Err(ConnectorError::Failed(format!(
            "`{key}` is required and must be an ISO currency code, like USD."
        )));
    }
    Ok(raw)
}

fn is_iso_code(code: &str) -> bool {
    code.len() == 3 && code.chars().all(|c| c.is_ascii_alphabetic())
}

/// One quote from the `/v2/rates` answer.
///
/// v2 answers with an array of these rather than v1's single object keyed by
/// currency code, and each row carries **its own** date: a rate the central
/// bank has not refreshed today comes back stamped with the day it was, beside
/// rates stamped today. There is no one date for the answer to report.
struct Quote<'a> {
    code: &'a str,
    rate: f64,
    date: &'a str,
}

fn format_rates(body: &str, base: &str, amount: Option<f64>) -> Result<String, ConnectorError> {
    let json: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| ConnectorError::Failed(format!("The rates could not be read: {e}")))?;
    if let Some(message) = json.get("message").and_then(serde_json::Value::as_str) {
        return Err(ConnectorError::Failed(format!(
            "The rate service refused the request: {message}"
        )));
    }
    let rows = json
        .as_array()
        .filter(|rows| !rows.is_empty())
        .ok_or_else(|| {
            ConnectorError::Failed("The rate service answered with no rates in it.".to_string())
        })?;

    // Sorted by code so the same query reads the same way twice, whatever order
    // the host happened to answer in.
    let mut quotes = rows.iter().filter_map(quote).collect::<Vec<_>>();
    quotes.sort_by_key(|q| q.code);
    if quotes.is_empty() {
        return Err(ConnectorError::Failed(
            "The rate service answered with no usable rates in it.".to_string(),
        ));
    }

    let mut out = String::new();
    for Quote { code, rate, date } in quotes {
        match amount {
            Some(amount) => out.push_str(&format!(
                "{amount} {base} is {:.2} {code} ({date} reference rate)\n",
                amount * rate
            )),
            None => out.push_str(&format!("1 {base} is {rate} {code} ({date})\n")),
        }
    }
    Ok(out.trim_end().to_string())
}

fn quote(row: &serde_json::Value) -> Option<Quote<'_>> {
    Some(Quote {
        code: row.get("quote")?.as_str()?,
        rate: row.get("rate")?.as_f64()?,
        date: row
            .get("date")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("an unstated date"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_declared_host_is_the_only_one() {
        let policy = MarketsConnector::new().egress();
        assert!(policy.admits(HOST));
        assert!(!policy.admits("example.com"));
        assert!(!policy.admits("frankfurter.dev"));
    }

    #[test]
    fn the_tool_is_read_only_and_badged() {
        let connector = MarketsConnector::new();
        assert!(connector.badged());
        let tool = &connector.tools()[0];
        assert!(!tool.requires_permission);
        assert!(tool.reaches_third_party);
        assert_eq!(tool.cost_micros, None);
    }

    #[test]
    fn an_unknown_tool_is_refused_by_name() {
        let err = MarketsConnector::new().call("buy", &serde_json::json!({}));
        assert!(matches!(err, Err(ConnectorError::UnknownTool(_))));
    }

    #[test]
    fn a_code_that_is_not_three_letters_is_refused() {
        let connector = MarketsConnector::new();
        for bad in ["US", "USDD", "US/", "U.S", "123", ""] {
            let err = connector.call(
                "exchange_rate",
                &serde_json::json!({ "base": bad, "quotes": "EUR" }),
            );
            assert!(err.is_err(), "{bad} was accepted");
        }
        let err = connector
            .call(
                "exchange_rate",
                &serde_json::json!({ "base": "USD", "quotes": "E/UR" }),
            )
            .unwrap_err();
        assert!(err.to_string().contains("ISO currency code"), "{err}");
    }

    #[test]
    fn quotes_are_required() {
        let err = MarketsConnector::new()
            .call("exchange_rate", &serde_json::json!({ "base": "USD" }))
            .unwrap_err();
        assert!(err.to_string().contains("`quotes` is required"), "{err}");
    }
}

#[cfg(test)]
mod formatting_tests {
    use super::*;

    // The shape `/v2/rates` actually answers with, copied from the live host.
    // The fixture this replaced was v1's `{"date":…,"rates":{…}}`, which no
    // longer matches anything the connector asks for: it kept these tests green
    // while every real call failed.
    const BODY: &str = r#"[{"date":"2026-08-12","base":"USD","quote":"EUR","rate":0.92}]"#;

    #[test]
    fn a_rate_reads_as_a_sentence_and_carries_its_date() {
        let out = format_rates(BODY, "USD", None).expect("formats");
        assert!(out.contains("1 USD is 0.92 EUR"), "{out}");
        assert!(out.contains("2026-08-12"), "{out}");
    }

    #[test]
    fn an_amount_is_converted_rather_than_left_to_the_model() {
        let out = format_rates(BODY, "USD", Some(250.0)).expect("formats");
        assert!(out.contains("250 USD is 230.00 EUR"), "{out}");
    }

    #[test]
    fn every_quote_asked_for_comes_back_in_a_settled_order() {
        let body = r#"[{"date":"2026-08-12","base":"USD","quote":"GBP","rate":0.78},
                       {"date":"2026-08-12","base":"USD","quote":"EUR","rate":0.92}]"#;
        let out = format_rates(body, "USD", None).expect("formats");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2, "{out}");
        assert!(lines[0].contains("EUR"), "{out}");
        assert!(lines[1].contains("GBP"), "{out}");
    }

    #[test]
    fn a_rate_the_bank_has_not_refreshed_keeps_its_own_older_date() {
        let body = r#"[{"date":"2026-08-12","base":"USD","quote":"EUR","rate":0.92},
                       {"date":"2026-08-08","base":"USD","quote":"ALL","rate":79.1}]"#;
        let out = format_rates(body, "USD", None).expect("formats");
        assert!(out.contains("79.1 ALL (2026-08-08)"), "{out}");
        assert!(out.contains("0.92 EUR (2026-08-12)"), "{out}");
    }

    #[test]
    fn the_v1_answer_shape_is_no_longer_read_as_rates() {
        // The bug this file exists to keep fixed: the connector asks `/v2/rates`
        // and got a parser written against `/v1`, so it never answered.
        let v1 = r#"{"amount":1,"base":"USD","date":"2026-08-12","rates":{"EUR":0.92}}"#;
        assert!(format_rates(v1, "USD", None).is_err(), "{v1}");
    }

    #[test]
    fn the_services_own_refusal_is_an_error_and_carries_its_reason() {
        let body = r#"{"status":422,"message":"not found: currency XYZ"}"#;
        let err = format_rates(body, "USD", None).unwrap_err();
        assert!(err.to_string().contains("currency XYZ"), "{err}");
    }

    #[test]
    fn an_answer_with_no_rates_is_an_error_rather_than_an_empty_string() {
        for body in [r#"[]"#, r#"{"base":"USD"}"#, r#"{"rates":{}}"#] {
            assert!(format_rates(body, "USD", None).is_err(), "{body}");
        }
    }

    #[test]
    fn a_row_with_no_usable_rate_in_it_is_an_error_rather_than_an_empty_string() {
        let body = r#"[{"date":"2026-08-12","base":"USD","quote":"EUR","rate":"nope"}]"#;
        let err = format_rates(body, "USD", None).unwrap_err();
        assert!(err.to_string().contains("no usable rates"), "{err}");
    }
}

#[cfg(test)]
mod subprocess_tests {
    use super::*;

    const ECHO_ARGV: &str = "for a in \"$@\"; do printf '%s\\n' \"$a\"; done\n";

    #[cfg(unix)]
    #[test]
    fn the_request_is_pinned_to_https_and_encodes_its_parameters() {
        let printed = crate::stub_process::with_stub("curl-stub", ECHO_ARGV, |stub| {
            MarketsConnector::stub(stub.to_string_lossy().to_string()).get(&[
                ("base", "USD".to_string()),
                ("quotes", "EUR,GBP".to_string()),
            ])
        })
        .unwrap();
        assert!(printed.contains("--proto"), "{printed}");
        assert!(printed.contains("=https"), "{printed}");
        assert!(printed.contains("base=USD"), "{printed}");
        assert!(printed.contains("quotes=EUR,GBP"), "{printed}");
        assert!(!printed.contains("-L"), "{printed}");
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_curl_becomes_a_sentence_that_keeps_the_reason() {
        let err = crate::stub_process::with_stub(
            "curl-stub",
            "printf 'could not resolve host\\n' 1>&2; exit 6\n",
            |stub| {
                MarketsConnector::stub(stub.to_string_lossy().to_string()).call(
                    "exchange_rate",
                    &serde_json::json!({ "base": "USD", "quotes": "EUR" }),
                )
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("could not be reached"), "{err}");
        assert!(err.to_string().contains("could not resolve host"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn a_rate_comes_back_through_the_subprocess() {
        let out = crate::stub_process::with_stub(
            "curl-stub",
            &format!("cat <<'EOF'\n{BODY}\nEOF\n"),
            |stub| {
                MarketsConnector::stub(stub.to_string_lossy().to_string()).call(
                    "exchange_rate",
                    &serde_json::json!({ "base": "USD", "quotes": "EUR" }),
                )
            },
        )
        .unwrap();
        assert!(out.contains("0.92 EUR"), "{out}");
    }

    const BODY: &str = r#"[{"date":"2026-08-12","base":"USD","quote":"EUR","rate":0.92}]"#;
}
