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
        Self {
            line: err.line(),
            column: err.column(),
            message: err.to_string(),
        }
    }
}

/// Parses raw JSON text while preserving object key order.
pub fn parse_json(input: &str) -> Result<Value, JsonError> {
    serde_json::from_str(input).map_err(JsonError::from)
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
        assert!(err.column >= 1);
    }
}
