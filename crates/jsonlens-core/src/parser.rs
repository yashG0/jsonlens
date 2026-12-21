use serde_json::Value;
use thiserror::Error;

/// Structured JSON parse error with 1-based line and column coordinates.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("Line {line}, column {column}: {message}")]
pub struct JsonError {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl From<serde_json::Error> for JsonError {
    fn from(err: serde_json::Error) -> Self {
        let line = err.line();
        let column = err.column();
        let raw = err.to_string();
        let suffix = format!(" at line {line} column {column}");
        let message = raw.strip_suffix(&suffix).unwrap_or(&raw).to_string();
        Self {
            line,
            column,
            message,
        }
    }
}

/// Parses raw JSON text while preserving object key order.
pub fn parse_json(input: &str) -> Result<Value, JsonError> {
    serde_json::from_str(input).map_err(JsonError::from)
}

/// Validates JSON text without returning the parsed value tree.
pub fn validate_json(input: &str) -> Result<(), JsonError> {
    parse_json(input).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_json_preserving_key_order() {
        let raw = r#"{"z": 1, "a": 2, "m": 3}"#;
        let value = parse_json(raw).expect("valid json should parse");
        let keys: Vec<&str> = value
            .as_object()
            .expect("should be object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, vec!["z", "a", "m"]);
    }

    #[test]
    fn reports_error_line_and_column() {
        let raw = "{\n  \"a\": 1,\n  \"b\": ,\n}";
        let err = parse_json(raw).expect_err("invalid json should fail");
        assert_eq!(err.line, 3);
        assert_eq!(err.column, 8);
        assert!(!err.message.contains("at line"));
        assert_eq!(err.to_string(), format!("Line 3, column 8: {}", err.message));
    }

    #[test]
    fn validate_json_accepts_valid_and_rejects_invalid() {
        assert!(validate_json(r#"{"ok": [1, true, null, "hi"]}"#).is_ok());

        let trailing = validate_json("{\"a\": 1,}").expect_err("trailing comma invalid");
        assert_eq!(trailing.line, 1);
        assert_eq!(trailing.column, 9);

        let empty = validate_json("").expect_err("empty input invalid");
        assert_eq!(empty.line, 1);
        assert_eq!(empty.column, 0);
    }
}
