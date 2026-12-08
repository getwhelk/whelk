use toml::Value;

use super::text::py_repr;

pub fn py_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Datetime(datetime) => datetime.to_string().replace('T', " "),
        other => py_value_repr(other),
    }
}

pub fn py_value_repr(value: &Value) -> String {
    match value {
        Value::String(text) => py_repr(text),
        Value::Integer(number) => number.to_string(),
        Value::Float(number) => py_float(*number),
        Value::Boolean(true) => "True".to_string(),
        Value::Boolean(false) => "False".to_string(),
        Value::Datetime(datetime) => py_datetime_repr(datetime),
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(py_value_repr).collect();
            format!("[{}]", inner.join(", "))
        }
        Value::Table(table) => {
            let inner: Vec<String> = table
                .iter()
                .map(|(key, item)| format!("{}: {}", py_repr(key), py_value_repr(item)))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
}

pub fn truthy(value: Option<&Value>) -> bool {
    match value {
        None => false,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Integer(number)) => *number != 0,
        Some(Value::Float(number)) => *number != 0.0,
        Some(Value::Boolean(flag)) => *flag,
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Table(table)) => !table.is_empty(),
        Some(Value::Datetime(_)) => true,
    }
}

fn py_float(number: f64) -> String {
    if number.is_nan() {
        "nan".to_string()
    } else if number.is_infinite() {
        if number > 0.0 { "inf" } else { "-inf" }.to_string()
    } else if number == number.trunc() && number.abs() < 1e16 {
        format!("{number:.1}")
    } else {
        format!("{number}")
    }
}

fn py_datetime_repr(datetime: &toml::value::Datetime) -> String {
    let time_parts = |time: &toml::value::Time| -> Vec<String> {
        let mut parts = vec![time.hour.to_string(), time.minute.to_string()];
        let second = time.second.unwrap_or(0);
        let micro = time.nanosecond.unwrap_or(0) / 1000;
        if second != 0 || micro != 0 {
            parts.push(second.to_string());
        }
        if micro != 0 {
            parts.push(micro.to_string());
        }
        parts
    };
    match (&datetime.date, &datetime.time) {
        (Some(date), None) => format!("datetime.date({}, {}, {})", date.year, date.month, date.day),
        (None, Some(time)) => format!("datetime.time({})", time_parts(time).join(", ")),
        (Some(date), Some(time)) => {
            let mut parts = vec![
                date.year.to_string(),
                date.month.to_string(),
                date.day.to_string(),
            ];
            parts.extend(time_parts(time));
            format!("datetime.datetime({})", parts.join(", "))
        }
        (None, None) => datetime.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> Value {
        let table: toml::Table = format!("v = {text}").parse().expect("toml");
        table["v"].clone()
    }

    #[test]
    fn python_reprs_of_toml_values() {
        assert_eq!(py_value_repr(&value("\"a\"")), "'a'");
        assert_eq!(py_value_repr(&value("14")), "14");
        assert_eq!(py_value_repr(&value("14.0")), "14.0");
        assert_eq!(py_value_repr(&value("true")), "True");
        assert_eq!(
            py_value_repr(&value("2026-10-13")),
            "datetime.date(2026, 10, 13)"
        );
        assert_eq!(py_value_repr(&value("[1, \"x\"]")), "[1, 'x']");
        assert_eq!(py_value_repr(&value("{ a = 1 }")), "{'a': 1}");
        assert_eq!(py_str(&value("\"a\"")), "a");
        assert!(!truthy(Some(&value("\"\""))));
    }
}
