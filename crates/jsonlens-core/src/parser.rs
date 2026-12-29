use std::time::{Duration, Instant};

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

/// Summary metrics for a parsed JSON document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentStats {
    pub byte_len: usize,
    pub node_count: usize,
    pub key_count: usize,
    pub parse_duration: Duration,
}

/// Strips a single leading UTF-8 Byte Order Mark (`\u{FEFF}`) if present.
pub fn strip_utf8_bom(input: &str) -> &str {
    input.strip_prefix('\u{FEFF}').unwrap_or(input)
}

/// Parses raw JSON text while preserving object key order.
/// A leading UTF-8 BOM (`\u{FEFF}`) is ignored when present.
pub fn parse_json(input: &str) -> Result<Value, JsonError> {
    serde_json::from_str(strip_utf8_bom(input)).map_err(JsonError::from)
}

/// Parses JSON and collects size, node/key counts, and measured parse duration.
pub fn parse_json_with_stats(input: &str) -> Result<(Value, DocumentStats), JsonError> {
    let start = Instant::now();
    let value = parse_json(input)?;
    let parse_duration = start.elapsed();
    let stats = compute_stats(&value, input.len(), parse_duration);
    Ok((value, stats))
}

/// Computes node and key counts iteratively to avoid overflowing the call stack on deep JSON.
pub fn compute_stats(root: &Value, byte_len: usize, parse_duration: Duration) -> DocumentStats {
    let mut node_count = 0usize;
    let mut key_count = 0usize;
    let mut stack = vec![root];

    while let Some(value) = stack.pop() {
        node_count += 1;
        match value {
            Value::Object(map) => {
                key_count += map.len();
                for child in map.values() {
                    stack.push(child);
                }
            }
            Value::Array(items) => {
                for child in items {
                    stack.push(child);
                }
            }
            _ => {}
        }
    }

    DocumentStats {
        byte_len,
        node_count,
        key_count,
        parse_duration,
    }
}

/// Formats a byte count into a human-readable string (B / KB / MB / GB).
pub fn format_bytes(bytes: usize) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.2} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

/// Formats a duration into a compact millisecond or second string.
pub fn format_duration(duration: Duration) -> String {
    let micros = duration.as_micros();
    if micros < 1_000 {
        format!("{:.2} ms", micros as f64 / 1000.0)
    } else if micros < 1_000_000 {
        format!("{:.1} ms", micros as f64 / 1000.0)
    } else {
        format!("{:.2} s", duration.as_secs_f64())
    }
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
        assert_eq!(
            err.to_string(),
            format!("Line 3, column 8: {}", err.message)
        );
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

    #[test]
    fn computes_document_stats_accurately() {
        let raw = r#"{"a": 1, "b": [true, {"c": "hi"}]}"#;
        let (_val, stats) = parse_json_with_stats(raw).expect("should parse");
        assert_eq!(stats.byte_len, raw.len());
        // Nodes: root obj, 1, array, true, inner obj, "hi" = 6
        assert_eq!(stats.node_count, 6);
        // Keys: "a", "b", "c" = 3
        assert_eq!(stats.key_count, 3);
    }

    #[test]
    fn parses_valid_json_with_utf8_bom() {
        let raw = "\u{FEFF}{\n  \"bom\": true,\n  \"count\": 2\n}";
        let (value, stats) = parse_json_with_stats(raw).expect("BOM-prefixed JSON should parse");
        assert_eq!(value["bom"], Value::Bool(true));
        assert_eq!(value["count"], Value::from(2));
        assert_eq!(stats.byte_len, raw.len());
        assert_eq!(stats.node_count, 3);
        assert_eq!(stats.key_count, 2);
        assert!(validate_json(raw).is_ok());

        // Only a single leading BOM should be stripped.
        assert!(parse_json("\u{FEFF}\u{FEFF}{}").is_err());
    }

    #[test]
    fn formats_bytes_and_durations() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.00 MB");
        assert_eq!(format_duration(Duration::from_micros(420)), "0.42 ms");
        assert_eq!(format_duration(Duration::from_millis(15)), "15.0 ms");
        assert_eq!(format_duration(Duration::from_millis(1500)), "1.50 s");
    }
}
