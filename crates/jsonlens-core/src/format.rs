use crate::parser::{parse_json, JsonError};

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
    fn invalid_input_returns_error() {
        assert!(format_pretty("{not valid}").is_err());
        assert!(format_minified("{not valid}").is_err());
    }
}
