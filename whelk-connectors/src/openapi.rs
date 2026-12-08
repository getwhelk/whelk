use std::io::Write;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::{Connector, ConnectorError, ConnectorTool};

pub const MAX_DOCUMENT_BYTES: usize = 4 * 1024 * 1024;
const MAX_ANSWER_BYTES: usize = 256 * 1024;
const MAX_OPERATIONS: usize = 256;
const MAX_NAME: usize = 64;
const MAX_SUMMARY: usize = 1024;
const SCHEMA_DEPTH: usize = 6;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Operation {
    pub name: String,
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub path_params: Vec<String>,
    #[serde(default)]
    pub query_params: Vec<String>,
    #[serde(default)]
    pub body: bool,
    pub summary: String,
    pub parameters_schema: Value,
}

impl Operation {
    pub fn reads(&self) -> bool {
        matches!(self.method.as_str(), "get" | "head")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Derived {
    pub title: String,
    pub servers: Vec<String>,
    pub operations: Vec<Operation>,
    pub skipped: Vec<String>,
}

pub fn derive(text: &str) -> Result<Derived, String> {
    let raw = parse_raw(text)?;
    check_version(&raw)?;
    let doc: openapiv3::OpenAPI = serde_json::from_str(json_text(text)).map_err(|e| {
        format!("the document is not a valid OpenAPI 3.0 document: {e}. Check it with an OpenAPI validator, then name it again.")
    })?;
    let mut operations = Vec::new();
    let mut skipped = Vec::new();
    for (path, item) in doc.paths.iter() {
        let Some(item) = item.as_item() else {
            skipped.push(format!(
                "{path}: the path item is a $ref, which Whelk does not follow"
            ));
            continue;
        };
        for (method, op) in item.iter() {
            match operation(&doc, &raw, path, method, &item.parameters, op) {
                Ok(mut found) => {
                    found.name = unique_name(&found.name, &operations);
                    operations.push(found);
                }
                Err(why) => skipped.push(format!("{} {path}: {why}", method.to_uppercase())),
            }
        }
    }
    if operations.is_empty() {
        return Err("the document has no operation that Whelk can call. Each operation needs a JSON request body or none.".to_string());
    }
    if operations.len() > MAX_OPERATIONS {
        return Err(format!(
            "the document has {} operations, and Whelk takes {MAX_OPERATIONS} or fewer from one document. Split the document, or name a smaller one.",
            operations.len()
        ));
    }
    Ok(Derived {
        title: doc.info.title.trim().to_string(),
        servers: doc.servers.iter().map(|s| s.url.clone()).collect(),
        operations,
        skipped,
    })
}

fn json_text(text: &str) -> &str {
    text.trim_start_matches('\u{feff}').trim_start()
}

fn parse_raw(text: &str) -> Result<Value, String> {
    let trimmed = json_text(text);
    if !trimmed.starts_with('{') {
        return Err("the document is not JSON. Whelk reads OpenAPI 3.0 in JSON only. Convert a YAML document to JSON, for example with `yq -o=json`, and name the JSON document.".to_string());
    }
    serde_json::from_str(trimmed).map_err(|e| {
        format!("the document is not valid JSON: {e}. Fix the document, then name it again.")
    })
}

fn check_version(raw: &Value) -> Result<(), String> {
    if raw.get("swagger").is_some() {
        return Err("the document is Swagger 2.0. Whelk reads OpenAPI 3.0 only. Convert it to OpenAPI 3.0, for example with `swagger2openapi`, and name the new document.".to_string());
    }
    let version = raw.get("openapi").and_then(Value::as_str).unwrap_or("");
    if version.starts_with("3.0") {
        return Ok(());
    }
    if version.starts_with("3.1") {
        return Err(format!("the document is OpenAPI {version}. Whelk reads OpenAPI 3.0 only. Ask the API for its 3.0 document, or convert this one to 3.0, and name it again."));
    }
    Err(format!(
        "the document names OpenAPI version {version:?}. Whelk reads OpenAPI 3.0 in JSON only. Name a 3.0 document."
    ))
}

fn operation(
    doc: &openapiv3::OpenAPI,
    raw: &Value,
    path: &str,
    method: &str,
    shared: &[openapiv3::ReferenceOr<openapiv3::Parameter>],
    op: &openapiv3::Operation,
) -> Result<Operation, String> {
    let mut properties = Map::new();
    let mut required = Vec::new();
    let mut path_params = Vec::new();
    let mut query_params = Vec::new();
    for parameter in shared.iter().chain(&op.parameters) {
        let parameter = resolve_parameter(doc, parameter)?;
        let (data, is_path) = match parameter {
            openapiv3::Parameter::Path { parameter_data, .. } => (parameter_data, true),
            openapiv3::Parameter::Query { parameter_data, .. } => (parameter_data, false),
            openapiv3::Parameter::Header { parameter_data, .. }
            | openapiv3::Parameter::Cookie { parameter_data, .. } => {
                if parameter_data.required {
                    return Err(format!(
                        "it needs the header or cookie `{}`, which Whelk does not send",
                        parameter_data.name
                    ));
                }
                continue;
            }
        };
        let list = if is_path {
            &mut path_params
        } else {
            &mut query_params
        };
        if list.contains(&data.name) {
            continue;
        }
        list.push(data.name.clone());
        if is_path || data.required {
            required.push(Value::String(data.name.clone()));
        }
        properties.insert(data.name.clone(), parameter_schema(raw, &data));
    }
    let body = match &op.request_body {
        None => None,
        Some(body) => Some(body_schema(doc, raw, body)?),
    };
    if let Some((schema, needed)) = &body {
        properties.insert("body".to_string(), schema.clone());
        if *needed {
            required.push(json!("body"));
        }
    }
    let summary = [op.summary.as_deref(), op.description.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    Ok(Operation {
        name: tool_name(op.operation_id.as_deref(), method, path),
        method: method.to_string(),
        path: path.to_string(),
        path_params,
        query_params,
        body: body.is_some(),
        summary: clip(&summary, MAX_SUMMARY),
        parameters_schema: json!({
            "type": "object",
            "properties": properties,
            "required": required,
        }),
    })
}

fn resolve_parameter(
    doc: &openapiv3::OpenAPI,
    parameter: &openapiv3::ReferenceOr<openapiv3::Parameter>,
) -> Result<openapiv3::Parameter, String> {
    match parameter {
        openapiv3::ReferenceOr::Item(item) => Ok(item.clone()),
        openapiv3::ReferenceOr::Reference { reference } => reference
            .strip_prefix("#/components/parameters/")
            .and_then(|name| doc.components.as_ref()?.parameters.get(name))
            .and_then(|found| found.as_item().cloned())
            .ok_or_else(|| format!("its parameter {reference} does not resolve")),
    }
}

fn parameter_schema(raw: &Value, data: &openapiv3::ParameterData) -> Value {
    let mut schema = match &data.format {
        openapiv3::ParameterSchemaOrContent::Schema(schema) => {
            inline(raw, &serde_json::to_value(schema).unwrap_or_default(), 0)
        }
        openapiv3::ParameterSchemaOrContent::Content(_) => json!({ "type": "string" }),
    };
    if let (Some(description), Some(object)) = (&data.description, schema.as_object_mut()) {
        object
            .entry("description")
            .or_insert_with(|| json!(clip(description, MAX_SUMMARY)));
    }
    schema
}

fn body_schema(
    doc: &openapiv3::OpenAPI,
    raw: &Value,
    body: &openapiv3::ReferenceOr<openapiv3::RequestBody>,
) -> Result<(Value, bool), String> {
    let body = match body {
        openapiv3::ReferenceOr::Item(item) => item.clone(),
        openapiv3::ReferenceOr::Reference { reference } => reference
            .strip_prefix("#/components/requestBodies/")
            .and_then(|name| doc.components.as_ref()?.request_bodies.get(name))
            .and_then(|found| found.as_item().cloned())
            .ok_or_else(|| format!("its request body {reference} does not resolve"))?,
    };
    let media = body
        .content
        .iter()
        .find(|(kind, _)| kind.contains("json") || kind.as_str() == "*/*")
        .map(|(_, media)| media)
        .ok_or("its request body is not JSON, and Whelk sends JSON only")?;
    let schema = media
        .schema
        .as_ref()
        .map(|schema| inline(raw, &serde_json::to_value(schema).unwrap_or_default(), 0))
        .unwrap_or_else(|| json!({ "type": "object" }));
    Ok((schema, body.required))
}

fn inline(raw: &Value, value: &Value, depth: usize) -> Value {
    match value {
        Value::Object(object) => {
            if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
                let target = reference
                    .strip_prefix('#')
                    .and_then(|pointer| raw.pointer(pointer));
                return match target {
                    Some(target) if depth < SCHEMA_DEPTH => inline(raw, target, depth + 1),
                    _ => json!({ "type": "object" }),
                };
            }
            Value::Object(
                object
                    .iter()
                    .map(|(key, inner)| (key.clone(), inline(raw, inner, depth)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| inline(raw, v, depth)).collect()),
        other => other.clone(),
    }
}

fn tool_name(operation_id: Option<&str>, method: &str, path: &str) -> String {
    let source = match operation_id.map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => snake(id),
        None => snake(&format!("{method}_{path}")),
    };
    let mut name = String::new();
    for c in source.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            name.push(c);
        } else if !name.ends_with('_') && !name.is_empty() {
            name.push('_');
        }
    }
    let name = name.trim_end_matches('_');
    let name = match name.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => name.to_string(),
        _ => format!("op_{name}"),
    };
    name.chars().take(MAX_NAME).collect()
}

fn snake(id: &str) -> String {
    let mut out = String::new();
    let mut previous_lower = false;
    for c in id.chars() {
        if c.is_ascii_uppercase() && previous_lower {
            out.push('_');
        }
        previous_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        out.push(c);
    }
    out
}

fn unique_name(name: &str, taken: &[Operation]) -> String {
    let used = |candidate: &str| taken.iter().any(|op| op.name == candidate);
    if !used(name) {
        return name.to_string();
    }
    (2..)
        .map(|n| format!("{name}_{n}"))
        .find(|candidate| !used(candidate))
        .unwrap_or_default()
}

fn clip(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    text.chars().take(limit).collect()
}

pub type Credential = Arc<dyn Fn() -> Option<String> + Send + Sync>;

pub struct OpenApiConnector {
    id: String,
    base_url: String,
    auth_header: Option<String>,
    credential: Credential,
    operations: Vec<Operation>,
    curl: String,
}

impl OpenApiConnector {
    pub fn new(
        id: impl Into<String>,
        base_url: impl Into<String>,
        auth_header: Option<String>,
        credential: Credential,
        operations: Vec<Operation>,
    ) -> Self {
        OpenApiConnector {
            id: id.into(),
            base_url: base_url.into(),
            auth_header,
            credential,
            operations,
            curl: "curl".to_string(),
        }
    }

    pub fn with_curl(mut self, curl: impl Into<String>) -> Self {
        self.curl = curl.into();
        self
    }

    fn auth_line(&self) -> Option<String> {
        let secret = (self.credential)()?;
        Some(auth_line(self.auth_header.as_deref(), &secret))
    }
}

pub fn auth_line(header: Option<&str>, secret: &str) -> String {
    match header.map(str::trim).filter(|h| !h.is_empty()) {
        Some(header) => format!("{header}: {secret}"),
        None => format!("Authorization: Bearer {secret}"),
    }
}

impl Connector for OpenApiConnector {
    fn id(&self) -> &str {
        &self.id
    }

    fn badged(&self) -> bool {
        true
    }

    fn egress(&self) -> crate::egress_guard::HostPolicy {
        crate::egress_guard::HostPolicy::Configured
    }

    fn tools(&self) -> Vec<ConnectorTool> {
        self.operations
            .iter()
            .map(|op| ConnectorTool {
                name: op.name.clone(),
                description: op.summary.clone(),
                parameters_schema: op.parameters_schema.clone(),
                requires_permission: !op.reads(),
                reaches_third_party: true,
                cost_micros: None,
            })
            .collect()
    }

    fn call(&self, tool: &str, args: &Value) -> Result<String, ConnectorError> {
        let op = self
            .operations
            .iter()
            .find(|op| op.name == tool)
            .ok_or_else(|| ConnectorError::UnknownTool(tool.to_string()))?;
        let url = url_for(&self.base_url, op, args).map_err(ConnectorError::Failed)?;
        let body = op
            .body
            .then(|| args.get("body").filter(|b| !b.is_null()))
            .flatten();
        let config = request_config(&url, &op.method, self.auth_line().as_deref(), body);
        let (status, answer) =
            run_curl(&self.curl, &url, &config).map_err(ConnectorError::Failed)?;
        if (300..400).contains(&status) {
            return Err(ConnectorError::Failed(format!(
                "{} answered HTTP {status} for {} {}, a redirect. Whelk does not follow a redirect from an API, so change the base URL of the source to the address it names.",
                self.id,
                op.method.to_uppercase(),
                op.path
            )));
        }
        if !(200..300).contains(&status) {
            return Err(ConnectorError::Failed(format!(
                "{} answered HTTP {status} for {} {}: {}",
                self.id,
                op.method.to_uppercase(),
                op.path,
                clip(answer.trim(), 500)
            )));
        }
        Ok(answer)
    }
}

pub fn url_for(base: &str, op: &Operation, args: &Value) -> Result<String, String> {
    let mut path = op.path.clone();
    for name in &op.path_params {
        let value = args
            .get(name)
            .and_then(scalar)
            .ok_or_else(|| format!("`{name}` is required for {}.", op.name))?;
        if value.is_empty() || value == "." || value == ".." {
            return Err(format!(
                "`{name}` is {value:?}, which is not a path segment. Give the value itself."
            ));
        }
        path = path.replace(&format!("{{{name}}}"), &encode(&value));
    }
    let mut query = Vec::new();
    for name in &op.query_params {
        match args.get(name) {
            Some(Value::Array(items)) => {
                for item in items.iter().filter_map(scalar) {
                    query.push(format!("{}={}", encode(name), encode(&item)));
                }
            }
            Some(value) => {
                if let Some(text) = scalar(value) {
                    query.push(format!("{}={}", encode(name), encode(&text)));
                }
            }
            None => {}
        }
    }
    let mut url = format!("{}{path}", base.trim_end_matches('/'));
    if !query.is_empty() {
        url.push('?');
        url.push_str(&query.join("&"));
    }
    Ok(url)
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn request_config(url: &str, method: &str, auth: Option<&str>, body: Option<&Value>) -> String {
    let mut lines = vec![
        format!("url = {}", quote(url)),
        format!("request = {}", quote(&method.to_uppercase())),
        format!("header = {}", quote("Accept: application/json")),
    ];
    if let Some(auth) = auth {
        lines.push(format!("header = {}", quote(auth)));
    }
    if let Some(body) = body {
        lines.push(format!(
            "header = {}",
            quote("Content-Type: application/json")
        ));
        lines.push(format!("data-binary = {}", quote(&body.to_string())));
    }
    lines.push(format!("write-out = {}", quote("\n%{http_code}")));
    lines.join("\n") + "\n"
}

pub fn run_curl(curl: &str, url: &str, config: &str) -> Result<(u16, String), String> {
    let guard = crate::egress_guard::curl_guard_args(url)?;
    let mut command = crate::child_env::command(curl);
    command.args(&guard);
    command.args([
        "-sS",
        "--connect-timeout",
        "5",
        "--max-time",
        "30",
        "--max-filesize",
        &MAX_DOCUMENT_BYTES.to_string(),
        "--proto",
        "=http,https",
        "-K",
        "-",
    ]);
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().map_err(|e| {
        format!("couldn't run curl for the API call: {e}. Install curl on the server.")
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        match stdin.write_all(config.as_bytes()) {
            Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
                return Err(format!("couldn't hand the request to curl: {e}"));
            }
            _ => {}
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("curl stopped before it answered: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "the request to {} failed: {}. Check that the API is up and that its base URL is right.",
            host_of(url),
            stderr.trim()
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (body, code) = text.rsplit_once('\n').unwrap_or(("", &text));
    let status = code.trim().parse::<u16>().unwrap_or(0);
    Ok((status, bounded(body)))
}

fn host_of(url: &str) -> String {
    crate::egress_guard::parse_http_url(url)
        .map(|t| t.host)
        .unwrap_or_else(|_| url.to_string())
}

fn bounded(body: &str) -> String {
    if body.len() <= MAX_ANSWER_BYTES {
        return body.to_string();
    }
    let mut end = MAX_ANSWER_BYTES;
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n[the answer was {} bytes; Whelk kept the first {MAX_ANSWER_BYTES}]",
        &body[..end],
        body.len()
    )
}

pub fn fetch_document(curl: &str, url: &str, auth: Option<&str>) -> Result<String, String> {
    let config = request_config(url, "get", auth, None);
    let (status, body) = run_curl(curl, url, &config)?;
    if status != 200 {
        return Err(format!(
            "{} answered HTTP {status} for the document. Check the document URL and the credential.",
            host_of(url)
        ));
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PETS: &str = r##"{
      "openapi": "3.0.3",
      "info": { "title": "Pets", "version": "1" },
      "servers": [{ "url": "http://10.0.0.5:8080/api" }],
      "paths": {
        "/pets/{petId}": {
          "parameters": [{ "$ref": "#/components/parameters/PetId" }],
          "get": {
            "operationId": "getPet",
            "summary": "Read one pet.",
            "parameters": [{ "name": "fields", "in": "query", "schema": { "type": "string" } }],
            "responses": { "200": { "description": "ok" } }
          },
          "delete": { "responses": { "204": { "description": "gone" } } }
        },
        "/pets": {
          "post": {
            "operationId": "getPet",
            "summary": "Add a pet.",
            "requestBody": {
              "required": true,
              "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Pet" } } }
            },
            "responses": { "201": { "description": "made" } }
          },
          "put": {
            "operationId": "upload",
            "requestBody": { "content": { "image/png": {} } },
            "responses": { "200": { "description": "ok" } }
          }
        }
      },
      "components": {
        "parameters": { "PetId": { "name": "petId", "in": "path", "required": true, "schema": { "type": "string" } } },
        "schemas": { "Pet": { "type": "object", "properties": { "name": { "type": "string" }, "parent": { "$ref": "#/components/schemas/Pet" } } } }
      }
    }"##;

    fn pets() -> Derived {
        derive(PETS).expect("the pets document derives")
    }

    #[test]
    fn each_operation_becomes_one_tool_with_its_parameters() {
        let derived = pets();
        let names: Vec<&str> = derived.operations.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["get_pet", "delete_pets_pet_id", "get_pet_2"]);
        assert_eq!(derived.title, "Pets");
        assert_eq!(derived.servers, ["http://10.0.0.5:8080/api"]);
        let get = &derived.operations[0];
        assert_eq!(get.path_params, ["petId"]);
        assert_eq!(get.query_params, ["fields"]);
        assert!(get.reads());
        assert_eq!(get.parameters_schema["required"], json!(["petId"]));
        let post = &derived.operations[2];
        assert!(post.body && !post.reads());
        assert_eq!(
            post.parameters_schema["properties"]["body"]["properties"]["name"]["type"],
            "string"
        );
        assert_eq!(post.parameters_schema["required"], json!(["body"]));
    }

    #[test]
    fn an_operation_whelk_cannot_call_is_skipped_with_the_reason() {
        let derived = pets();
        assert_eq!(derived.skipped.len(), 1);
        assert!(
            derived.skipped[0].contains("PUT /pets") && derived.skipped[0].contains("not JSON")
        );
    }

    #[test]
    fn a_recursive_schema_stops_at_a_fixed_depth() {
        let post = &pets().operations[2];
        let mut node = &post.parameters_schema["properties"]["body"];
        for _ in 0..SCHEMA_DEPTH {
            node = &node["properties"]["parent"];
        }
        assert_eq!(node, &json!({ "type": "object" }));
    }

    #[test]
    fn yaml_swagger_and_3_1_are_refused_with_the_conversion_to_make() {
        let yaml = derive("openapi: 3.0.0\ninfo: {}").unwrap_err();
        assert!(yaml.contains("not JSON") && yaml.contains("yq"), "{yaml}");
        let swagger = derive(r#"{"swagger":"2.0"}"#).unwrap_err();
        assert!(
            swagger.contains("Swagger 2.0") && swagger.contains("Convert"),
            "{swagger}"
        );
        let newer = derive(r#"{"openapi":"3.1.0"}"#).unwrap_err();
        assert!(
            newer.contains("3.1.0") && newer.contains("3.0 only"),
            "{newer}"
        );
    }

    #[test]
    fn a_path_value_is_encoded_and_cannot_climb_the_path() {
        let get = &pets().operations[0];
        let url = url_for(
            "http://h:1/api/",
            get,
            &json!({ "petId": "a/b c", "fields": "x&y" }),
        )
        .unwrap();
        assert_eq!(url, "http://h:1/api/pets/a%2Fb%20c?fields=x%26y");
        assert!(url_for("http://h:1", get, &json!({ "petId": ".." })).is_err());
        assert!(url_for("http://h:1", get, &json!({}))
            .unwrap_err()
            .contains("petId"));
    }

    #[test]
    fn the_credential_and_body_ride_curl_stdin_never_argv() {
        let config = request_config(
            "http://h:1/p",
            "post",
            Some(&auth_line(None, "s3cret")),
            Some(&json!({ "q": "a\"b" })),
        );
        assert!(config.contains("header = \"Authorization: Bearer s3cret\""));
        assert!(
            config.contains(r#"data-binary = "{\"q\":\"a\\\"b\"}""#),
            "{config}"
        );
        assert!(config.contains("request = \"POST\""));
        assert_eq!(auth_line(Some("X-Api-Key"), "k"), "X-Api-Key: k");
    }

    #[cfg(unix)]
    #[test]
    fn a_call_sends_the_built_request_and_reports_an_http_failure() {
        let ops = pets().operations;
        let echo = crate::stub_process::with_stub("curl-stub", "cat; printf '\\n200'\n", |stub| {
            OpenApiConnector::new(
                "pets",
                "http://127.0.0.1:9",
                None,
                Arc::new(|| Some("tok".to_string())),
                ops.clone(),
            )
            .with_curl(stub.to_string_lossy().to_string())
            .call("get_pet", &json!({ "petId": "7" }))
        })
        .unwrap();
        assert!(
            echo.contains("url = \"http://127.0.0.1:9/pets/7\""),
            "{echo}"
        );
        assert!(echo.contains("Bearer tok"));

        let failed = crate::stub_process::with_stub("curl-stub", "printf 'nope\\n404'\n", |stub| {
            OpenApiConnector::new(
                "pets",
                "http://127.0.0.1:9",
                None,
                Arc::new(|| None),
                ops.clone(),
            )
            .with_curl(stub.to_string_lossy().to_string())
            .call("get_pet", &json!({ "petId": "7" }))
        })
        .unwrap_err();
        assert!(failed.to_string().contains("HTTP 404"), "{failed}");
    }

    #[cfg(unix)]
    #[test]
    fn a_real_call_reaches_the_operator_endpoint_with_the_credential_and_no_redirect() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut heads = Vec::new();
            for answer in [
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}",
                "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buffer = [0u8; 4096];
                let read = stream.read(&mut buffer).unwrap();
                heads.push(String::from_utf8_lossy(&buffer[..read]).to_string());
                stream.write_all(answer.as_bytes()).unwrap();
            }
            heads
        });
        let connector = OpenApiConnector::new(
            "pets",
            format!("http://127.0.0.1:{port}/api"),
            None,
            Arc::new(|| Some("tok".to_string())),
            pets().operations,
        );
        let answer = connector
            .call("get_pet", &json!({ "petId": "a b", "fields": "name" }))
            .unwrap();
        assert_eq!(answer, "{\"ok\":true}");
        let moved = connector
            .call("get_pet", &json!({ "petId": "7" }))
            .unwrap_err()
            .to_string();
        assert!(
            moved.contains("HTTP 302") && moved.contains("does not follow"),
            "{moved}"
        );
        let heads = server.join().unwrap();
        assert!(
            heads[0].starts_with("GET /api/pets/a%20b?fields=name HTTP/1.1"),
            "{}",
            heads[0]
        );
        assert!(
            heads[0].contains("Authorization: Bearer tok"),
            "{}",
            heads[0]
        );
        assert_eq!(heads.len(), 2, "no third request followed the redirect");
    }

    #[test]
    fn a_write_asks_and_every_tool_is_configured_and_badged() {
        let connector = OpenApiConnector::new(
            "pets",
            "http://h:1",
            None,
            Arc::new(|| None),
            pets().operations,
        );
        let tools = connector.tools();
        assert!(!tools[0].requires_permission);
        assert!(tools[1].requires_permission && tools[2].requires_permission);
        assert!(tools.iter().all(|t| t.reaches_third_party));
        assert!(connector.badged());
        assert_eq!(
            connector.egress(),
            crate::egress_guard::HostPolicy::Configured
        );
    }
}
