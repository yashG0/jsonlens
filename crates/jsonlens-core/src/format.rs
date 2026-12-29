use serde_json::Value;

use crate::parser::{compute_stats, parse_json, parse_json_with_stats, DocumentStats, JsonError};

/// Pretty-prints JSON with 2-space indentation while preserving object key order.
pub fn format_pretty(input: &str) -> Result<String, JsonError> {
    let value = parse_json(input)?;
    serde_json::to_string_pretty(&value).map_err(JsonError::from)
}

/// Minifies JSON into compact single-line output while preserving object key order.
pub fn format_minified(input: &str) -> Result<String, JsonError> {
    let value = parse_json(input)?;
    serde_json::to_string(&value).map_err(JsonError::from)
}

/// Pretty-prints JSON and returns the already-parsed value and updated byte-accurate stats
/// so callers don't have to parse the formatted output a second time.
pub fn format_pretty_with_value(input: &str) -> Result<(String, Value, DocumentStats), JsonError> {
    let (value, mut stats) = parse_json_with_stats(input)?;
    let formatted = serde_json::to_string_pretty(&value).map_err(JsonError::from)?;
    stats.byte_len = formatted.len();
    Ok((formatted, value, stats))
}

/// Minifies JSON and returns the already-parsed value and updated byte-accurate stats.
pub fn format_minified_with_value(
    input: &str,
) -> Result<(String, Value, DocumentStats), JsonError> {
    let (value, mut stats) = parse_json_with_stats(input)?;
    let minified = serde_json::to_string(&value).map_err(JsonError::from)?;
    stats = compute_stats(&value, minified.len(), stats.parse_duration);
    Ok((minified, value, stats))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_print_preserves_order_and_indents() {
        let raw = r#"{"second":2,"first":{"b":true,"a":null}}"#;
        let formatted = format_pretty(raw).expect("format_pretty should succeed");
        let expected =
            "{\n  \"second\": 2,\n  \"first\": {\n    \"b\": true,\n    \"a\": null\n  }\n}";
        assert_eq!(formatted, expected);
    }

    #[test]
    fn minify_removes_whitespace_and_preserves_order() {
        let raw = "{\n  \"z\": [1, 2, 3],\n  \"a\": \"hello\"\n}";
        let minified = format_minified(raw).expect("format_minified should succeed");
        assert_eq!(minified, r#"{"z":[1,2,3],"a":"hello"}"#);
    }

    #[test]
    fn formats_and_minifies_json_with_utf8_bom() {
        let raw = "\u{FEFF}{\"z\":1,\"a\":2}";
        assert_eq!(format_pretty(raw).unwrap(), "{\n  \"z\": 1,\n  \"a\": 2\n}");
        assert_eq!(format_minified(raw).unwrap(), r#"{"z":1,"a":2}"#);
    }

    #[test]
    fn format_with_value_returns_updated_byte_length() {
        let raw = r#"{"a":1,"b":2}"#;
        let (pretty, pval, pstats) = format_pretty_with_value(raw).unwrap();
        assert_eq!(pval["a"], Value::from(1));
        assert_eq!(pstats.byte_len, pretty.len());
        assert_eq!(pstats.key_count, 2);

        let (min, mval, mstats) = format_minified_with_value(&pretty).unwrap();
        assert_eq!(mval["b"], Value::from(2));
        assert_eq!(mstats.byte_len, min.len());
        assert_eq!(min, raw);
    }

    #[test]
    fn invalid_input_returns_error() {
        assert!(format_pretty("{not valid}").is_err());
        assert!(format_minified("{not valid}").is_err());
    }
}
