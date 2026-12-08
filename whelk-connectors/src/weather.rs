use crate::{Connector, ConnectorError, ConnectorTool};

const FORECAST_HOST: &str = "api.open-meteo.com";

const GEOCODING_HOST: &str = "geocoding-api.open-meteo.com";

const FORECAST: &str = "forecast";

const FIND_PLACE: &str = "find_place";

const MAX_PLACES: usize = 5;

const MAX_RESPONSE_BYTES: usize = 256 * 1024;

pub struct WeatherConnector {
    curl: String,
    check_egress: bool,
}

impl Default for WeatherConnector {
    fn default() -> Self {
        WeatherConnector::new()
    }
}

impl WeatherConnector {
    pub fn new() -> Self {
        WeatherConnector {
            curl: "curl".to_string(),
            check_egress: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn stub(curl: impl Into<String>) -> Self {
        WeatherConnector {
            curl: curl.into(),
            check_egress: false,
        }
    }
}

impl Connector for WeatherConnector {
    fn id(&self) -> &str {
        "weather"
    }

    fn badged(&self) -> bool {
        true
    }

    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Declared(vec![
            FORECAST_HOST.to_string(),
            GEOCODING_HOST.to_string(),
        ])
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        vec![
            ConnectorTool {
                name: FORECAST.to_string(),
                description: "Current conditions and a short daily forecast for a latitude and \
                     longitude. Use find_place first when the person named a place rather than \
                     giving coordinates."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "latitude": { "type": "number", "description": "degrees north, -90 to 90" },
                        "longitude": { "type": "number", "description": "degrees east, -180 to 180" },
                        "days": {
                            "type": "integer",
                            "description": "how many days of daily forecast, 1 to 7. Defaults to 3."
                        }
                    },
                    "required": ["latitude", "longitude"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
            ConnectorTool {
                name: FIND_PLACE.to_string(),
                description: "Find the coordinates of a place by name. Returns candidates with \
                     their country and region, so an ambiguous name can be disambiguated before \
                     asking for a forecast."
                    .to_string(),
                parameters_schema: serde_json::json!({
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "the place name. A postal code resolves in some countries (a US ZIP does) and not in others (a UK postcode does not); when it does not, ask by town." }
                    },
                    "required": ["name"]
                }),
                requires_permission: false,
                reaches_third_party: true,
                cost_micros: None,
            },
        ]
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            FORECAST => self.forecast(&self.egress(), args, false),
            FIND_PLACE => self.find_place(&self.egress(), args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }

    fn call_with(
        &self,
        tool: &str,
        args: &serde_json::Value,
        _workspace: &std::path::Path,
        imperial: bool,
    ) -> Result<String, ConnectorError> {
        match tool {
            FORECAST => self.forecast(&self.egress(), args, imperial),
            FIND_PLACE => self.find_place(&self.egress(), args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }
}

pub struct PlacesConnector {
    inner: WeatherConnector,
}

impl Default for PlacesConnector {
    fn default() -> Self {
        PlacesConnector::new()
    }
}

impl PlacesConnector {
    pub fn new() -> Self {
        PlacesConnector {
            inner: WeatherConnector::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn stub(curl: impl Into<String>) -> Self {
        PlacesConnector {
            inner: WeatherConnector::stub(curl),
        }
    }
}

impl Connector for PlacesConnector {
    fn id(&self) -> &str {
        "places"
    }

    fn badged(&self) -> bool {
        true
    }

    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Declared(vec![GEOCODING_HOST.to_string()])
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        self.inner
            .tools()
            .into_iter()
            .filter(|t| t.name == FIND_PLACE)
            .collect()
    }

    fn call(&self, tool: &str, args: &serde_json::Value) -> Result<String, ConnectorError> {
        match tool {
            FIND_PLACE => self.inner.find_place(&self.egress(), args),
            other => Err(ConnectorError::UnknownTool(other.to_string())),
        }
    }
}

impl WeatherConnector {
    fn forecast(
        &self,
        policy: &crate::egress_guard::HostPolicy,
        args: &serde_json::Value,
        imperial: bool,
    ) -> Result<String, ConnectorError> {
        let latitude = number(args, "latitude")?;
        let longitude = number(args, "longitude")?;
        if !(-90.0..=90.0).contains(&latitude) {
            return Err(ConnectorError::Failed(format!(
                "`latitude` must be between -90 and 90, and was {latitude}."
            )));
        }
        if !(-180.0..=180.0).contains(&longitude) {
            return Err(ConnectorError::Failed(format!(
                "`longitude` must be between -180 and 180, and was {longitude}."
            )));
        }
        let days = args
            .get("days")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(3)
            .clamp(1, 7);

        let mut params = vec![
            ("latitude", latitude.to_string()),
            ("longitude", longitude.to_string()),
            (
                "current",
                "temperature_2m,relative_humidity_2m,precipitation,wind_speed_10m".to_string(),
            ),
            (
                "daily",
                "temperature_2m_max,temperature_2m_min,precipitation_sum".to_string(),
            ),
            ("forecast_days", days.to_string()),
            ("timezone", "auto".to_string()),
        ];
        // The service defaults to metric. For imperial, ask it to return
        // Fahrenheit, miles per hour and inches, so temperature, wind and
        // precipitation all arrive in one system (WHK-1806).
        if imperial {
            params.push(("temperature_unit", "fahrenheit".to_string()));
            params.push(("wind_speed_unit", "mph".to_string()));
            params.push(("precipitation_unit", "inch".to_string()));
        }
        let body = self.get(
            policy,
            &format!("https://{FORECAST_HOST}/v1/forecast"),
            &params,
        )?;
        format_forecast(&body)
    }

    fn find_place(
        &self,
        policy: &crate::egress_guard::HostPolicy,
        args: &serde_json::Value,
    ) -> Result<String, ConnectorError> {
        let name = args
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .trim();
        if name.is_empty() {
            return Err(ConnectorError::Failed("`name` is required.".to_string()));
        }
        let body = self.get(
            policy,
            &format!("https://{GEOCODING_HOST}/v1/search"),
            &[
                ("name", name.to_string()),
                ("count", MAX_PLACES.to_string()),
                ("language", "en".to_string()),
                ("format", "json".to_string()),
            ],
        )?;
        format_places(&body)
    }

    fn get(
        &self,
        policy: &crate::egress_guard::HostPolicy,
        url: &str,
        params: &[(&str, String)],
    ) -> Result<String, ConnectorError> {
        let target = crate::egress_guard::parse_http_url(url).map_err(ConnectorError::Failed)?;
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
        command.arg(url);

        let output = command.output().map_err(|e| {
            ConnectorError::Failed(format!("Could not run curl for the weather lookup: {e}"))
        })?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(ConnectorError::Failed(format!(
                "The weather service could not be reached. {reason}"
            )));
        }
        let mut body = output.stdout;
        body.truncate(MAX_RESPONSE_BYTES);
        Ok(String::from_utf8_lossy(&body).to_string())
    }
}

fn number(args: &serde_json::Value, key: &str) -> Result<f64, ConnectorError> {
    args.get(key)
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| ConnectorError::Failed(format!("`{key}` is required and must be a number.")))
}

fn format_forecast(body: &str) -> Result<String, ConnectorError> {
    let json: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| ConnectorError::Failed(format!("The forecast could not be read: {e}")))?;
    if json.get("error").and_then(serde_json::Value::as_bool) == Some(true) {
        let reason = json
            .get("reason")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("no reason given");
        return Err(ConnectorError::Failed(format!(
            "The forecast service refused the request: {reason}"
        )));
    }

    // Read every unit from the response, so temperature, precipitation and
    // wind match the system the request asked for (WHK-1806).
    let current_units = json.get("current_units");
    let temperature_unit = unit_of(current_units, "temperature_2m");
    let precipitation_unit = unit_of(current_units, "precipitation");
    let wind_unit = unit_of(current_units, "wind_speed_10m");
    let daily_units = json.get("daily_units");
    let daily_temperature_unit = or_else(
        unit_of(daily_units, "temperature_2m_max"),
        &temperature_unit,
    );
    let daily_precipitation_unit = or_else(
        unit_of(daily_units, "precipitation_sum"),
        &precipitation_unit,
    );
    let mut out = String::new();

    if let Some(current) = json.get("current") {
        let temperature = current.get("temperature_2m");
        let wind = current.get("wind_speed_10m");
        let rain = current.get("precipitation");
        out.push_str("Now: ");
        out.push_str(&describe(temperature, &temperature_unit));
        if let Some(humidity) = current
            .get("relative_humidity_2m")
            .and_then(serde_json::Value::as_f64)
        {
            out.push_str(&format!(", {humidity:.0}% humidity"));
        }
        out.push_str(&format!(
            ", {} precipitation",
            describe(rain, &precipitation_unit)
        ));
        out.push_str(&format!(", wind {}", describe(wind, &wind_unit)));
        out.push('\n');
    }

    let daily = json.get("daily");
    let dates = daily
        .and_then(|d| d.get("time"))
        .and_then(serde_json::Value::as_array);
    if let Some(dates) = dates {
        let highs = daily.and_then(|d| d.get("temperature_2m_max"));
        let lows = daily.and_then(|d| d.get("temperature_2m_min"));
        let rain = daily.and_then(|d| d.get("precipitation_sum"));
        for (i, date) in dates.iter().enumerate() {
            let date = date.as_str().unwrap_or("");
            out.push_str(&format!(
                "{date}: high {}, low {}, {} precipitation\n",
                describe(highs.and_then(|v| v.get(i)), &daily_temperature_unit),
                describe(lows.and_then(|v| v.get(i)), &daily_temperature_unit),
                describe(rain.and_then(|v| v.get(i)), &daily_precipitation_unit),
            ));
        }
    }

    if out.is_empty() {
        return Err(ConnectorError::Failed(
            "The forecast service answered with no conditions in it.".to_string(),
        ));
    }
    Ok(out.trim_end().to_string())
}

fn or_else(unit: String, fallback: &str) -> String {
    if unit.is_empty() {
        fallback.to_string()
    } else {
        unit
    }
}

fn unit_of(units: Option<&serde_json::Value>, key: &str) -> String {
    units
        .and_then(|u| u.get(key))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn describe(value: Option<&serde_json::Value>, unit: &str) -> String {
    match value.and_then(serde_json::Value::as_f64) {
        Some(n) if unit.is_empty() => format!("{n}"),
        Some(n) => format!("{n}{unit}"),
        None => "unknown".to_string(),
    }
}

fn format_places(body: &str) -> Result<String, ConnectorError> {
    let json: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| ConnectorError::Failed(format!("The place search could not be read: {e}")))?;
    let results = json
        .get("results")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if results.is_empty() {
        return Ok("No places matched that name.".to_string());
    }
    let mut out = String::new();
    for place in results.iter().take(MAX_PLACES) {
        let name = place
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        let country = place
            .get("country")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let region = place
            .get("admin1")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let latitude = place.get("latitude").and_then(serde_json::Value::as_f64);
        let longitude = place.get("longitude").and_then(serde_json::Value::as_f64);
        let where_it_is = [region, country]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        match (latitude, longitude) {
            (Some(lat), Some(lon)) => {
                out.push_str(&format!("{name} ({where_it_is}): {lat}, {lon}\n"));
            }
            _ => out.push_str(&format!("{name} ({where_it_is}): no coordinates\n")),
        }
    }
    Ok(out.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_declared_hosts_are_both_of_open_meteos() {
        let policy = WeatherConnector::new().egress();
        assert!(policy.admits(FORECAST_HOST));
        assert!(policy.admits(GEOCODING_HOST));
        assert!(!policy.admits("example.com"));
        assert!(!policy.admits("open-meteo.com"));
    }

    #[test]
    fn both_tools_are_read_only_and_badged() {
        let connector = WeatherConnector::new();
        assert!(connector.badged());
        for tool in connector.tools() {
            assert!(!tool.requires_permission, "{}", tool.name);
            assert!(tool.reaches_third_party, "{}", tool.name);
            assert_eq!(tool.cost_micros, None, "{}", tool.name);
        }
    }

    #[test]
    fn an_unknown_tool_is_refused_by_name() {
        let err = WeatherConnector::new().call("rain_dance", &serde_json::json!({}));
        assert!(matches!(err, Err(ConnectorError::UnknownTool(_))));
    }

    #[test]
    fn an_impossible_coordinate_says_which_one_and_what_it_was() {
        let connector = WeatherConnector::new();
        let err = connector
            .call(
                "forecast",
                &serde_json::json!({"latitude": 91, "longitude": 0}),
            )
            .unwrap_err();
        assert!(err.to_string().contains("latitude"), "{err}");
        assert!(err.to_string().contains("91"), "{err}");

        let err = connector
            .call(
                "forecast",
                &serde_json::json!({"latitude": 0, "longitude": 181}),
            )
            .unwrap_err();
        assert!(err.to_string().contains("longitude"), "{err}");
    }

    #[test]
    fn a_missing_coordinate_names_the_argument() {
        let err = WeatherConnector::new()
            .call("forecast", &serde_json::json!({"latitude": 51.5}))
            .unwrap_err();
        assert!(err.to_string().contains("longitude"), "{err}");
    }

    #[test]
    fn a_place_search_needs_a_name() {
        let err = WeatherConnector::new()
            .call("find_place", &serde_json::json!({"name": "   "}))
            .unwrap_err();
        assert!(err.to_string().contains("`name` is required"), "{err}");
    }
}

#[cfg(test)]
mod subprocess_tests {
    use super::*;

    const ECHO_ARGV: &str = "for a in \"$@\"; do printf '%s\\n' \"$a\"; done\n";

    #[cfg(unix)]
    #[test]
    fn a_place_name_with_an_ampersand_stays_one_parameter() {
        let printed = crate::stub_process::with_stub("curl-stub", ECHO_ARGV, |stub| {
            let connector = WeatherConnector::stub(stub.to_string_lossy().to_string());
            connector.get(
                &connector.egress(),
                &format!("https://{GEOCODING_HOST}/v1/search"),
                &[("name", "Foo & Bar".to_string())],
            )
        })
        .unwrap();
        assert!(printed.contains("name=Foo & Bar"), "{printed}");
        assert!(
            !printed.contains("Bar="),
            "the ampersand became a parameter: {printed}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_request_is_pinned_to_https_and_encodes_its_parameters() {
        let out = crate::stub_process::with_stub("curl-stub", ECHO_ARGV, |stub| {
            Ok::<String, ConnectorError>({
                let connector = WeatherConnector::stub(stub.to_string_lossy().to_string());
                connector
                    .get(
                        &connector.egress(),
                        "https://api.open-meteo.com/v1/forecast",
                        &[("latitude", "51.5".to_string())],
                    )
                    .unwrap()
            })
        })
        .unwrap();
        assert!(out.contains("--proto"), "{out}");
        assert!(out.contains("=https"), "{out}");
        assert!(out.contains("--data-urlencode"), "{out}");
        assert!(out.contains("latitude=51.5"), "{out}");
        assert!(!out.contains("-L"), "{out}");
    }

    #[cfg(unix)]
    #[test]
    fn an_undeclared_host_is_refused_before_curl_runs() {
        let err = crate::stub_process::with_stub("curl-stub", ECHO_ARGV, |stub| {
            let connector = WeatherConnector::stub(stub.to_string_lossy().to_string());
            connector.get(&connector.egress(), "https://evil.example/v1/forecast", &[])
        })
        .unwrap_err();
        let message = err.to_string();
        assert!(message.contains("evil.example"), "{message}");
        assert!(message.contains("open-meteo.com"), "{message}");
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_curl_becomes_a_sentence_that_keeps_the_reason() {
        let err = crate::stub_process::with_stub(
            "curl-stub",
            "printf 'could not resolve host\\n' 1>&2; exit 6\n",
            |stub| {
                WeatherConnector::stub(stub.to_string_lossy().to_string()).call(
                    "forecast",
                    &serde_json::json!({ "latitude": 51.5, "longitude": -0.12 }),
                )
            },
        )
        .unwrap_err();
        let message = err.to_string();
        assert!(message.contains("could not be reached"), "{message}");
        assert!(message.contains("could not resolve host"), "{message}");
    }

    #[cfg(unix)]
    #[test]
    fn a_forecast_comes_back_through_the_subprocess() {
        let json = r#"{"current_units":{"temperature_2m":"°C"},"current":{"temperature_2m":14.2}}"#;
        let out = crate::stub_process::with_stub(
            "curl-stub",
            &format!("cat <<'EOF'\n{json}\nEOF\n"),
            |stub| {
                WeatherConnector::stub(stub.to_string_lossy().to_string()).call(
                    "forecast",
                    &serde_json::json!({ "latitude": 51.5, "longitude": -0.12 }),
                )
            },
        )
        .unwrap();
        assert!(out.contains("14.2°C"), "{out}");
    }
}

#[cfg(test)]
mod formatting_tests {
    use super::*;

    #[test]
    fn a_forecast_reads_as_sentences_with_units() {
        let body = serde_json::json!({
            "current_units": { "temperature_2m": "°C" },
            "current": {
                "temperature_2m": 14.2,
                "relative_humidity_2m": 71,
                "precipitation": 0.0,
                "wind_speed_10m": 11.3
            },
            "daily": {
                "time": ["2026-08-12", "2026-08-13"],
                "temperature_2m_max": [19.1, 21.0],
                "temperature_2m_min": [11.0, 12.4],
                "precipitation_sum": [0.2, 0.0]
            }
        })
        .to_string();
        let out = format_forecast(&body).expect("formats");
        assert!(out.contains("14.2°C"), "{out}");
        assert!(out.contains("71% humidity"), "{out}");
        assert!(out.contains("2026-08-12: high 19.1°C, low 11°C"), "{out}");
        assert!(out.contains("2026-08-13"), "{out}");
    }

    #[test]
    fn imperial_units_from_the_response_reach_every_reading() {
        let body = serde_json::json!({
            "current_units": {
                "temperature_2m": "°F",
                "precipitation": "inch",
                "wind_speed_10m": "mp/h"
            },
            "current": {
                "temperature_2m": 68.0,
                "relative_humidity_2m": 40,
                "precipitation": 0.1,
                "wind_speed_10m": 7.0
            },
            "daily_units": {
                "temperature_2m_max": "°F",
                "temperature_2m_min": "°F",
                "precipitation_sum": "inch"
            },
            "daily": {
                "time": ["2026-08-12"],
                "temperature_2m_max": [79.0],
                "temperature_2m_min": [61.0],
                "precipitation_sum": [0.2]
            }
        })
        .to_string();
        let out = format_forecast(&body).expect("formats");
        assert!(out.contains("68°F"), "{out}");
        assert!(out.contains("0.1inch precipitation"), "{out}");
        assert!(out.contains("wind 7mp/h"), "{out}");
        assert!(
            out.contains("high 79°F, low 61°F, 0.2inch precipitation"),
            "{out}"
        );
        assert!(!out.contains("°C"), "{out}");
        assert!(!out.contains("mm"), "{out}");
    }

    #[test]
    fn a_missing_reading_is_not_a_zero() {
        let body = serde_json::json!({
            "current_units": { "temperature_2m": "°C" },
            "current": { "relative_humidity_2m": 60 }
        })
        .to_string();
        let out = format_forecast(&body).expect("formats");
        assert!(out.contains("unknown"), "{out}");
        assert!(
            !out.contains(" 0°C"),
            "a missing temperature became a zero: {out}"
        );
    }

    #[test]
    fn the_services_own_refusal_is_an_error_and_carries_its_reason() {
        let body = serde_json::json!({
            "error": true,
            "reason": "Latitude must be in range of -90 to 90°."
        })
        .to_string();
        let err = format_forecast(&body).unwrap_err();
        assert!(
            err.to_string().contains("Latitude must be in range"),
            "{err}"
        );
    }

    #[test]
    fn an_answer_with_no_conditions_is_an_error_rather_than_an_empty_string() {
        let err = format_forecast(&serde_json::json!({}).to_string()).unwrap_err();
        assert!(err.to_string().contains("no conditions"), "{err}");
    }

    #[test]
    fn places_carry_enough_to_tell_two_of_the_same_name_apart() {
        let body = serde_json::json!({
            "results": [
                {"name": "Springfield", "country": "United States", "admin1": "Illinois",
                 "latitude": 39.8, "longitude": -89.65},
                {"name": "Springfield", "country": "United States", "admin1": "Missouri",
                 "latitude": 37.21, "longitude": -93.29}
            ]
        })
        .to_string();
        let out = format_places(&body).expect("formats");
        assert!(out.contains("Illinois, United States"), "{out}");
        assert!(out.contains("Missouri, United States"), "{out}");
        assert!(out.contains("39.8, -89.65"), "{out}");
    }

    #[test]
    fn no_match_is_a_sentence_rather_than_an_error() {
        let out = format_places(&serde_json::json!({"results": []}).to_string()).expect("formats");
        assert!(out.contains("No places matched"), "{out}");
        let out = format_places(&serde_json::json!({}).to_string()).expect("formats");
        assert!(out.contains("No places matched"), "{out}");
    }

    #[test]
    fn a_place_with_no_coordinates_says_so_rather_than_printing_a_useless_line() {
        let body = serde_json::json!({
            "results": [{"name": "Nowhere", "country": "Elsewhere"}]
        })
        .to_string();
        let out = format_places(&body).expect("formats");
        assert!(out.contains("no coordinates"), "{out}");
    }

    #[test]
    fn places_advertises_find_place_alone() {
        let names: Vec<String> = PlacesConnector::new()
            .tools()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, vec!["find_place".to_string()], "{names:?}");
    }

    #[test]
    fn places_refuses_the_tool_whose_host_it_does_not_declare() {
        let err = PlacesConnector::stub("/bin/false")
            .call(
                "forecast",
                &serde_json::json!({"latitude": 0.0, "longitude": 0.0}),
            )
            .expect_err("forecast must not be reachable through the places entry");
        assert!(
            matches!(err, ConnectorError::UnknownTool(ref t) if t == "forecast"),
            "{err:?}"
        );
    }

    #[test]
    fn places_declares_only_the_geocoding_host() {
        let crate::egress_guard::HostPolicy::Declared(hosts) = PlacesConnector::new().egress()
        else {
            panic!("places must declare its hosts");
        };
        assert_eq!(hosts, vec![GEOCODING_HOST.to_string()], "{hosts:?}");
        assert!(!hosts.contains(&FORECAST_HOST.to_string()), "{hosts:?}");
    }

    #[test]
    fn a_places_call_is_bounded_by_the_places_declaration() {
        let places = PlacesConnector::stub("curl");
        let refusal = places
            .inner
            .forecast(
                &places.egress(),
                &serde_json::json!({"latitude": 51.5, "longitude": -0.1}),
                false,
            )
            .unwrap_err()
            .to_string();
        assert!(refusal.contains(FORECAST_HOST), "{refusal}");
        assert!(
            WeatherConnector::new().egress().admits(FORECAST_HOST),
            "the weather entry must still admit its own forecast host"
        );
    }

    #[test]
    fn both_entries_advertise_the_geocoder_under_their_own_names() {
        let mut registry = crate::ConnectorRegistry::new();
        registry
            .register(std::sync::Arc::new(WeatherConnector::new()))
            .expect("one id");
        registry
            .register(std::sync::Arc::new(PlacesConnector::new()))
            .expect("one id");
        let names: Vec<String> = registry
            .advertised_tools()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert!(
            names.contains(&"weather.find_place".to_string()),
            "{names:?}"
        );
        assert!(
            names.contains(&"places.find_place".to_string()),
            "{names:?}"
        );
        assert!(names.contains(&"weather.forecast".to_string()), "{names:?}");
        assert!(!names.contains(&"places.forecast".to_string()), "{names:?}");
    }
}
