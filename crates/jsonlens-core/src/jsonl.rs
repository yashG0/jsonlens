use std::time::{Duration, Instant};

use serde_json::Value;

use crate::parser::{compute_stats, strip_utf8_bom, DocumentStats, JsonError};

/// Returns `true` if `path` ends with `.jsonl` or `.ndjson` (case-insensitive).
pub fn is_jsonl_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".jsonl") || lower.ends_with(".ndjson")
}

/// A single non-blank physical line parsed from a JSON Lines document.
#[derive(Debug, Clone)]
pub struct JsonlRecord {
    /// 1-based physical line number in the source file.
    pub line_number: usize,
    /// Parsed JSON value or per-line error (with `line` set to `line_number`).
    pub result: Result<Value, JsonError>,
}

/// Parsed JSON Lines (`.jsonl` / `.ndjson`) document preserving line numbers and isolating errors.
#[derive(Debug, Clone)]
pub struct JsonlDocument {
    pub records: Vec<JsonlRecord>,
    pub valid_count: usize,
    pub error_count: usize,
    pub first_error: Option<JsonError>,
    pub byte_len: usize,
    pub parse_duration: Duration,
}

impl JsonlDocument {
    /// Builds an in-memory `Value::Array` containing only the valid records (cloned).
    /// Used solely for read-only Tree Search and JSONPath evaluation; never persisted to disk.
    pub fn valid_values_array(&self) -> Value {
        let items: Vec<Value> = self
            .records
            .iter()
            .filter_map(|record| record.result.as_ref().ok().cloned())
            .collect();
        Value::Array(items)
    }

    /// Computes aggregate `DocumentStats` across all valid records without overflowing on deep JSON.
    pub fn stats(&self) -> DocumentStats {
        let mut node_count = 0usize;
        let mut key_count = 0usize;
        for record in &self.records {
            if let Ok(value) = &record.result {
                let s = compute_stats(value, 0, Duration::ZERO);
                node_count += s.node_count;
                key_count += s.key_count;
            }
        }
        DocumentStats {
            byte_len: self.byte_len,
            node_count,
            key_count,
            parse_duration: self.parse_duration,
        }
    }
}

/// Parses a JSON Lines (`.jsonl` / `.ndjson`) document one physical line at a time.
///
/// - Strips a single leading UTF-8 BOM on line 1.
/// - Handles both LF (`\n`) and CRLF (`\r\n`) line endings.
/// - Skips blank/whitespace-only lines while keeping exact 1-based physical line numbers.
/// - Isolates syntax errors to the offending line so valid records remain accessible.
pub fn parse_jsonl(input: &str) -> JsonlDocument {
    let start = Instant::now();
    let byte_len = input.len();
    let cleaned = strip_utf8_bom(input);

    let mut records = Vec::new();
    let mut valid_count = 0usize;
    let mut error_count = 0usize;
    let mut first_error: Option<JsonError> = None;

    for (idx, raw_line) in cleaned.lines().enumerate() {
        let line_number = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Preserve leading column offset for accurate error reporting on the physical line.
        let leading_ws_chars = raw_line.len() - raw_line.trim_start().len();
        match serde_json::from_str::<Value>(trimmed) {
            Ok(value) => {
                valid_count += 1;
                records.push(JsonlRecord {
                    line_number,
                    result: Ok(value),
                });
            }
            Err(err) => {
                let mut json_err = JsonError::from(err);
                json_err.line = line_number;
                json_err.column = json_err.column.saturating_add(leading_ws_chars);
                if first_error.is_none() {
                    first_error = Some(json_err.clone());
                }
                error_count += 1;
                records.push(JsonlRecord {
                    line_number,
                    result: Err(json_err),
                });
            }
        }
    }

    JsonlDocument {
        records,
        valid_count,
        error_count,
        first_error,
        byte_len,
        parse_duration: start.elapsed(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_jsonl_and_ndjson_extensions_case_insensitively() {
        assert!(is_jsonl_path("events.jsonl"));
        assert!(is_jsonl_path("/tmp/logs.NDJSON"));
        assert!(is_jsonl_path("stream.JsonL"));
        assert!(!is_jsonl_path("data.json"));
        assert!(!is_jsonl_path("notes.txt"));
        assert!(!is_jsonl_path("jsonl"));
    }

    #[test]
    fn handles_empty_and_whitespace_only_input() {
        let empty = parse_jsonl("");
        assert!(empty.records.is_empty());
        assert_eq!(empty.valid_count, 0);
        assert_eq!(empty.error_count, 0);
        assert!(empty.first_error.is_none());

        let blanks = parse_jsonl("   \n\n\t\r\n  ");
        assert!(blanks.records.is_empty());
        assert_eq!(blanks.valid_count, 0);
        assert_eq!(blanks.error_count, 0);
    }

    #[test]
    fn isolates_bad_lines_and_keeps_exact_physical_line_numbers() {
        let input = "\n{\"id\": 1}\n  {broken json\n\n{\"id\": 2, \"name\": \"ok\"}\n[1, 2,]\n";
        let doc = parse_jsonl(input);

        assert_eq!(doc.records.len(), 4);
        assert_eq!(doc.valid_count, 2);
        assert_eq!(doc.error_count, 2);

        assert_eq!(doc.records[0].line_number, 2);
        assert!(doc.records[0].result.is_ok());

        assert_eq!(doc.records[1].line_number, 3);
        let err1 = doc.records[1].result.as_ref().unwrap_err();
        assert_eq!(err1.line, 3);
        assert!(err1.column >= 3);

        assert_eq!(doc.records[2].line_number, 5);
        assert_eq!(doc.records[2].result.as_ref().unwrap()["id"], 2);

        assert_eq!(doc.records[3].line_number, 6);
        let err2 = doc.records[3].result.as_ref().unwrap_err();
        assert_eq!(err2.line, 6);

        assert_eq!(doc.first_error.as_ref().unwrap().line, 3);

        let arr = doc.valid_values_array();
        assert_eq!(arr.as_array().unwrap().len(), 2);

        let stats = doc.stats();
        assert_eq!(stats.key_count, 3);
        assert_eq!(stats.node_count, 5);
    }

    #[test]
    fn handles_utf8_bom_crlf_and_unicode_records() {
        let input = "\u{FEFF}{\"city\":\"東京\"}\r\n{\"emoji\":\"🚀\",\"n\":42}\r\n";
        let doc = parse_jsonl(input);

        assert_eq!(doc.valid_count, 2);
        assert_eq!(doc.error_count, 0);
        assert_eq!(doc.records[0].line_number, 1);
        assert_eq!(doc.records[0].result.as_ref().unwrap()["city"], "東京");
        assert_eq!(doc.records[1].line_number, 2);
        assert_eq!(doc.records[1].result.as_ref().unwrap()["emoji"], "🚀");
    }

    #[test]
    fn handles_duplicate_keys_and_deep_nesting_inside_a_record() {
        let mut deep = String::new();
        for _ in 0..80 {
            deep.push('[');
        }
        deep.push('7');
        for _ in 0..80 {
            deep.push(']');
        }
        let input = format!("{{\"k\":1,\"k\":2}}\n{deep}\n");
        let doc = parse_jsonl(&input);

        assert_eq!(doc.valid_count, 2);
        assert_eq!(doc.error_count, 0);
        assert_eq!(doc.records[0].result.as_ref().unwrap()["k"], 2);
        assert!(doc.stats().node_count >= 81);
    }
}
