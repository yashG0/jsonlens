use serde_json::Value;

const MAX_STRING_PREVIEW_CHARS: usize = 160;

/// Classification of a JSON value for styling and icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ValueKind {
    Object,
    Array,
    String,
    Number,
    Bool,
    #[default]
    Null,
}

impl ValueKind {
    pub fn css_class(self) -> &'static str {
        match self {
            Self::Object => "json-object",
            Self::Array => "json-array",
            Self::String => "json-string",
            Self::Number => "json-number",
            Self::Bool => "json-bool",
            Self::Null => "json-null",
        }
    }
}

/// Segment identifying a node within a shared parsed `serde_json::Value`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathSegment {
    Key(String),
    Index(usize),
}

/// Walks a root JSON value using `segments` without cloning subtrees.
pub fn resolve_value<'a>(root: &'a Value, segments: &[PathSegment]) -> Option<&'a Value> {
    let mut current = root;
    for segment in segments {
        current = match segment {
            PathSegment::Key(key) => current.get(key.as_str())?,
            PathSegment::Index(idx) => current.get(*idx)?,
        };
    }
    Some(current)
}

/// Returns the 0-based position of `segment` within `parent` (key-order preserving).
pub fn child_index(parent: &Value, segment: &PathSegment) -> Option<usize> {
    match (parent, segment) {
        (Value::Object(map), PathSegment::Key(key)) => map.keys().position(|k| k == key),
        (Value::Array(items), PathSegment::Index(idx)) if *idx < items.len() => Some(*idx),
        _ => None,
    }
}

/// Returns the semantic type classification of a JSON value.
pub fn value_kind(value: &Value) -> ValueKind {
    match value {
        Value::Object(_) => ValueKind::Object,
        Value::Array(_) => ValueKind::Array,
        Value::String(_) => ValueKind::String,
        Value::Number(_) => ValueKind::Number,
        Value::Bool(_) => ValueKind::Bool,
        Value::Null => ValueKind::Null,
    }
}

/// Returns the number of immediate children for container values (0 for scalars).
pub fn child_count(value: &Value) -> usize {
    match value {
        Value::Object(map) => map.len(),
        Value::Array(items) => items.len(),
        _ => 0,
    }
}

/// Returns true if a node has at least one child and can be expanded.
pub fn is_expandable(value: &Value) -> bool {
    child_count(value) > 0
}

/// Formats a compact, single-line display preview for a JSON value.
pub fn value_preview(value: &Value) -> String {
    match value {
        Value::Object(map) => match map.len() {
            0 => "{ }".to_string(),
            1 => "{ 1 key }".to_string(),
            n => format!("{{ {n} keys }}"),
        },
        Value::Array(items) => match items.len() {
            0 => "[ ]".to_string(),
            1 => "[ 1 item ]".to_string(),
            n => format!("[ {n} items ]"),
        },
        Value::String(s) => {
            let single_line = s
                .replace('\n', "\\n")
                .replace('\r', "\\r")
                .replace('\t', "\\t");
            let char_count = single_line.chars().count();
            if char_count > MAX_STRING_PREVIEW_CHARS {
                let truncated: String =
                    single_line.chars().take(MAX_STRING_PREVIEW_CHARS).collect();
                format!("\"{truncated}…\"")
            } else {
                format!("\"{single_line}\"")
            }
        }
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => {
            if *b {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Value::Null => "null".to_string(),
    }
}

/// Formats a JSON value as copyable JSON text (pretty-printed for containers, compact for scalars).
pub fn raw_value_json(value: &Value) -> String {
    match value {
        Value::Object(_) | Value::Array(_) => {
            serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
        }
        _ => serde_json::to_string(value).unwrap_or_else(|_| value.to_string()),
    }
}

/// Appends an object member key to a JSONPath expression.
pub fn format_child_path_key(parent_path: &str, key: &str) -> String {
    if is_simple_identifier(key) {
        format!("{parent_path}.{key}")
    } else {
        let escaped = serde_json::to_string(key).unwrap_or_else(|_| format!("\"{key}\""));
        format!("{parent_path}[{escaped}]")
    }
}

/// Appends an array index to a JSONPath expression.
pub fn format_child_path_index(parent_path: &str, index: usize) -> String {
    format!("{parent_path}[{index}]")
}

fn is_simple_identifier(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_json;

    #[test]
    fn builds_json_paths_for_simple_and_special_keys() {
        assert_eq!(format_child_path_key("$", "data"), "$.data");
        assert_eq!(format_child_path_key("$.data", "user_id"), "$.data.user_id");
        assert_eq!(
            format_child_path_index("$.data.items", 0),
            "$.data.items[0]"
        );
        assert_eq!(format_child_path_key("$", "has-dash"), "$[\"has-dash\"]");
        assert_eq!(
            format_child_path_key("$", "with space"),
            "$[\"with space\"]"
        );
        assert_eq!(
            format_child_path_key("$", "123numeric"),
            "$[\"123numeric\"]"
        );
        assert_eq!(format_child_path_key("$", ""), "$[\"\"]");
    }

    #[test]
    fn resolves_nested_values_without_cloning() {
        let doc = parse_json(r#"{"data":{"items":[{"id":42}]}}"#).unwrap();
        let segs = vec![
            PathSegment::Key("data".into()),
            PathSegment::Key("items".into()),
            PathSegment::Index(0),
            PathSegment::Key("id".into()),
        ];
        assert_eq!(resolve_value(&doc, &segs), Some(&Value::from(42)));
        assert_eq!(
            resolve_value(&doc, &[PathSegment::Key("missing".into())]),
            None
        );
    }

    #[test]
    fn formats_previews_and_counts() {
        let doc = parse_json(r#"{"obj":{"a":1,"b":2},"empty":{},"arr":[1],"s":"hi\nworld","n":3.5,"b":false,"z":null}"#).unwrap();
        assert_eq!(value_preview(&doc), "{ 7 keys }");
        assert_eq!(value_preview(&doc["obj"]), "{ 2 keys }");
        assert_eq!(value_preview(&doc["empty"]), "{ }");
        assert_eq!(value_preview(&doc["arr"]), "[ 1 item ]");
        assert_eq!(value_preview(&doc["s"]), "\"hi\\nworld\"");
        assert_eq!(value_preview(&doc["n"]), "3.5");
        assert_eq!(value_preview(&doc["b"]), "false");
        assert_eq!(value_preview(&doc["z"]), "null");
        assert!(is_expandable(&doc["obj"]));
        assert!(!is_expandable(&doc["empty"]));
        assert!(!is_expandable(&doc["z"]));
    }

    #[test]
    fn truncates_long_string_previews() {
        let long = "a".repeat(250);
        let preview = value_preview(&Value::String(long));
        assert!(preview.starts_with('"'));
        assert!(preview.ends_with("…\""));
        assert!(preview.chars().count() < 170);
    }

    #[test]
    fn raw_value_json_formats_containers_and_scalars() {
        let doc = parse_json(r#"{"a":[1,2],"s":"ok"}"#).unwrap();
        assert_eq!(raw_value_json(&doc["s"]), "\"ok\"");
        assert_eq!(raw_value_json(&doc["a"]), "[\n  1,\n  2\n]");
    }
}
