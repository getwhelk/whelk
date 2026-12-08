use serde_json::Value;

/// Check a tool call's arguments against the tool's JSON-schema parameters, and
/// return a human-readable error naming the first problem, so the model can fix
/// the call on a retry (WHK-1801). This covers the mistakes a model makes on an
/// engine with no constrained decoding: a missing required property, a property
/// of the wrong type, and a value outside a declared enum. It does not aim to be
/// a full JSON-schema validator; it never rejects a call the schema allows.
pub fn validate_arguments(arguments: &Value, schema: &Value) -> Result<(), String> {
    let Value::Object(args) = arguments else {
        return Err("the arguments must be a JSON object".to_string());
    };
    let Some(Value::Object(props)) = schema.get("properties") else {
        return Ok(());
    };

    if let Some(Value::Array(required)) = schema.get("required") {
        for name in required.iter().filter_map(Value::as_str) {
            if !args.contains_key(name) {
                return Err(format!("the required property `{name}` is missing"));
            }
        }
    }

    for (name, value) in args {
        let Some(property) = props.get(name) else {
            continue;
        };
        if let Some(expected) = property.get("type").and_then(Value::as_str) {
            if !matches_type(value, expected) {
                return Err(format!(
                    "the property `{name}` must be {}, and was {}",
                    article(expected),
                    actual(value)
                ));
            }
        }
        if let Some(Value::Array(allowed)) = property.get("enum") {
            if !allowed.iter().any(|choice| choice == value) {
                return Err(format!(
                    "the property `{name}` must be one of {}",
                    allowed.iter().map(render).collect::<Vec<_>>().join(", ")
                ));
            }
        }
    }
    Ok(())
}

fn matches_type(value: &Value, expected: &str) -> bool {
    match expected {
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "number" => value.is_number(),
        "integer" => value.is_i64() || value.is_u64(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        "null" => value.is_null(),
        _ => true,
    }
}

fn article(expected: &str) -> String {
    match expected {
        "integer" | "object" | "array" => format!("an {expected}"),
        other => format!("a {other}"),
    }
}

fn actual(value: &Value) -> &'static str {
    match value {
        Value::String(_) => "a string",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
        Value::Null => "null",
    }
}

fn render(value: &Value) -> String {
    match value {
        Value::String(s) => format!("`{s}`"),
        other => format!("`{other}`"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "latitude": { "type": "number" },
                "days": { "type": "integer" },
                "scale": { "type": "string", "enum": ["c", "f"] }
            },
            "required": ["latitude"]
        })
    }

    #[test]
    fn a_well_formed_call_passes() {
        assert!(validate_arguments(
            &json!({"latitude": 51.5, "days": 3, "scale": "f"}),
            &schema()
        )
        .is_ok());
    }

    #[test]
    fn a_missing_required_property_is_named() {
        let err = validate_arguments(&json!({"days": 3}), &schema()).unwrap_err();
        assert!(err.contains("latitude"), "{err}");
        assert!(err.contains("missing"), "{err}");
    }

    #[test]
    fn a_wrong_type_is_named_with_both_types() {
        let err = validate_arguments(&json!({"latitude": "warm"}), &schema()).unwrap_err();
        assert!(err.contains("latitude"), "{err}");
        assert!(err.contains("number"), "{err}");
        assert!(err.contains("string"), "{err}");
    }

    #[test]
    fn a_value_outside_the_enum_is_named() {
        let err = validate_arguments(&json!({"latitude": 1.0, "scale": "kelvin"}), &schema())
            .unwrap_err();
        assert!(err.contains("scale"), "{err}");
        assert!(err.contains("`c`") && err.contains("`f`"), "{err}");
    }

    #[test]
    fn arguments_that_are_not_an_object_are_rejected() {
        assert!(validate_arguments(&json!([1, 2]), &schema()).is_err());
    }

    #[test]
    fn a_schema_without_properties_accepts_anything() {
        assert!(validate_arguments(&json!({"anything": true}), &json!({"type": "object"})).is_ok());
    }

    #[test]
    fn an_extra_property_the_schema_does_not_name_is_allowed() {
        assert!(validate_arguments(&json!({"latitude": 1.0, "extra": 9}), &schema()).is_ok());
    }
}
