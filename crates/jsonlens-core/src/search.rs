use std::sync::atomic::{AtomicBool, Ordering};

use regex::{Regex, RegexBuilder};
use serde_json::Value;
use thiserror::Error;

use crate::tree::PathSegment;

/// Default maximum number of matches returned by `search_tree` to bound memory usage.
pub const DEFAULT_MAX_TREE_MATCHES: usize = 10_000;

/// Options controlling how `search_tree` matches keys and scalar values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeSearchOptions {
    pub query: String,
    pub case_sensitive: bool,
    pub regex: bool,
    pub match_keys: bool,
    pub match_values: bool,
}

impl Default for TreeSearchOptions {
    fn default() -> Self {
        Self {
            query: String::new(),
            case_sensitive: false,
            regex: false,
            match_keys: true,
            match_values: true,
        }
    }
}

/// A single matching node located by its path from the JSON root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeMatch {
    pub path: Vec<PathSegment>,
    pub matched_key: bool,
    pub matched_value: bool,
}

/// Error returned when a Tree View search query is invalid (e.g., malformed regex).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("Invalid search regex: {message}")]
pub struct SearchError {
    pub message: String,
}

/// Outcome of a cancellable tree search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeSearchResult {
    pub matches: Vec<TreeMatch>,
    pub truncated: bool,
    pub cancelled: bool,
}

enum Matcher {
    Regex(Regex),
    Plain(String),
    PlainLower(String),
}

impl Matcher {
    fn build(opts: &TreeSearchOptions) -> Result<Self, SearchError> {
        if opts.regex {
            let regex = RegexBuilder::new(&opts.query)
                .case_insensitive(!opts.case_sensitive)
                .build()
                .map_err(|err| SearchError {
                    message: err.to_string(),
                })?;
            Ok(Self::Regex(regex))
        } else if opts.case_sensitive {
            Ok(Self::Plain(opts.query.clone()))
        } else {
            Ok(Self::PlainLower(opts.query.to_lowercase()))
        }
    }

    fn is_match(&self, text: &str) -> bool {
        match self {
            Self::Regex(re) => re.is_match(text),
            Self::Plain(needle) => text.contains(needle.as_str()),
            Self::PlainLower(needle) => text.to_lowercase().contains(needle.as_str()),
        }
    }
}

/// Searches keys and scalar values iteratively without materializing UI rows.
///
/// Checks `cancel` every 1,024 visited nodes and stops once `max_matches` is reached.
pub fn search_tree(
    root: &Value,
    opts: &TreeSearchOptions,
    cancel: &AtomicBool,
    max_matches: usize,
) -> Result<TreeSearchResult, SearchError> {
    if opts.query.is_empty() || (!opts.match_keys && !opts.match_values) || max_matches == 0 {
        return Ok(TreeSearchResult {
            matches: Vec::new(),
            truncated: false,
            cancelled: false,
        });
    }

    let matcher = Matcher::build(opts)?;
    let mut matches = Vec::new();
    let mut truncated = false;
    let mut cancelled = false;
    let mut visited = 0usize;

    // Explicit stack storing (node, segment_path) in pre-order (children pushed reversed).
    let mut stack: Vec<(&Value, Vec<PathSegment>)> = vec![(root, Vec::new())];

    while let Some((node, path)) = stack.pop() {
        visited += 1;
        if visited.is_multiple_of(1024) && cancel.load(Ordering::Relaxed) {
            cancelled = true;
            break;
        }

        let matched_key = if opts.match_keys {
            match path.last() {
                Some(PathSegment::Key(key)) => matcher.is_match(key),
                _ => false,
            }
        } else {
            false
        };

        let matched_value = if opts.match_values {
            match node {
                Value::String(s) => matcher.is_match(s),
                Value::Number(n) => matcher.is_match(&n.to_string()),
                Value::Bool(b) => matcher.is_match(if *b { "true" } else { "false" }),
                Value::Null => matcher.is_match("null"),
                Value::Object(_) | Value::Array(_) => false,
            }
        } else {
            false
        };

        if matched_key || matched_value {
            if matches.len() >= max_matches {
                truncated = true;
                break;
            }
            matches.push(TreeMatch {
                path: path.clone(),
                matched_key,
                matched_value,
            });
        }

        match node {
            Value::Object(map) => {
                for (key, child) in map.iter().rev() {
                    let mut child_path = Vec::with_capacity(path.len() + 1);
                    child_path.extend(path.iter().cloned());
                    child_path.push(PathSegment::Key(key.clone()));
                    stack.push((child, child_path));
                }
            }
            Value::Array(items) => {
                for (idx, child) in items.iter().enumerate().rev() {
                    let mut child_path = Vec::with_capacity(path.len() + 1);
                    child_path.extend(path.iter().cloned());
                    child_path.push(PathSegment::Index(idx));
                    stack.push((child, child_path));
                }
            }
            _ => {}
        }
    }

    Ok(TreeSearchResult {
        matches,
        truncated,
        cancelled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_json;

    fn sample() -> Value {
        parse_json(
            r#"{
              "user": {
                "name": "Alice",
                "active": true,
                "score": 42,
                "bio": null
              },
              "items": [
                { "id": 1, "label": "alpha" },
                { "id": 2, "label": "Beta" }
              ]
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn finds_keys_and_scalar_values_case_insensitively() {
        let doc = sample();
        let cancel = AtomicBool::new(false);
        let opts = TreeSearchOptions {
            query: "a".into(),
            case_sensitive: false,
            regex: false,
            match_keys: true,
            match_values: true,
        };
        let res = search_tree(&doc, &opts, &cancel, 100).unwrap();
        assert!(!res.truncated);
        assert!(!res.cancelled);
        assert!(res.matches.iter().any(|m| {
            m.matched_value
                && m.path
                    == vec![
                        PathSegment::Key("user".into()),
                        PathSegment::Key("name".into()),
                    ]
        }));
        assert!(res.matches.iter().any(|m| {
            m.matched_key
                && m.path
                    == vec![
                        PathSegment::Key("user".into()),
                        PathSegment::Key("active".into()),
                    ]
        }));
    }

    #[test]
    fn respects_case_sensitivity_and_key_value_filters() {
        let doc = sample();
        let cancel = AtomicBool::new(false);

        let exact = search_tree(
            &doc,
            &TreeSearchOptions {
                query: "Beta".into(),
                case_sensitive: true,
                regex: false,
                match_keys: false,
                match_values: true,
            },
            &cancel,
            100,
        )
        .unwrap();
        assert_eq!(exact.matches.len(), 1);
        assert_eq!(
            exact.matches[0].path,
            vec![
                PathSegment::Key("items".into()),
                PathSegment::Index(1),
                PathSegment::Key("label".into()),
            ]
        );

        let keys_only = search_tree(
            &doc,
            &TreeSearchOptions {
                query: "Alice".into(),
                case_sensitive: false,
                regex: false,
                match_keys: true,
                match_values: false,
            },
            &cancel,
            100,
        )
        .unwrap();
        assert!(keys_only.matches.is_empty());
    }

    #[test]
    fn supports_regex_and_reports_invalid_regex() {
        let doc = sample();
        let cancel = AtomicBool::new(false);

        let res = search_tree(
            &doc,
            &TreeSearchOptions {
                query: r"^4\d$".into(),
                case_sensitive: false,
                regex: true,
                match_keys: false,
                match_values: true,
            },
            &cancel,
            100,
        )
        .unwrap();
        assert_eq!(res.matches.len(), 1);
        assert_eq!(
            res.matches[0].path,
            vec![
                PathSegment::Key("user".into()),
                PathSegment::Key("score".into()),
            ]
        );

        let err = search_tree(
            &doc,
            &TreeSearchOptions {
                query: "[unclosed".into(),
                regex: true,
                ..Default::default()
            },
            &cancel,
            100,
        );
        assert!(err.is_err());
    }

    #[test]
    fn respects_max_matches_cap_and_cancellation() {
        let mut items = String::from("[");
        for i in 0..2000 {
            if i > 0 {
                items.push(',');
            }
            items.push_str(&format!(r#"{{"needle":{i}}}"#));
        }
        items.push(']');
        let doc = parse_json(&items).unwrap();

        let cancel = AtomicBool::new(false);
        let capped = search_tree(
            &doc,
            &TreeSearchOptions {
                query: "needle".into(),
                match_keys: true,
                match_values: false,
                ..Default::default()
            },
            &cancel,
            25,
        )
        .unwrap();
        assert_eq!(capped.matches.len(), 25);
        assert!(capped.truncated);
        assert!(!capped.cancelled);

        let pre_cancelled = AtomicBool::new(true);
        let aborted = search_tree(
            &doc,
            &TreeSearchOptions {
                query: "needle".into(),
                match_keys: true,
                match_values: false,
                ..Default::default()
            },
            &pre_cancelled,
            10_000,
        )
        .unwrap();
        assert!(aborted.cancelled);
    }

    #[test]
    fn matches_bool_and_null_scalars() {
        let doc = sample();
        let cancel = AtomicBool::new(false);

        let bools = search_tree(
            &doc,
            &TreeSearchOptions {
                query: "true".into(),
                match_keys: false,
                match_values: true,
                ..Default::default()
            },
            &cancel,
            10,
        )
        .unwrap();
        assert_eq!(bools.matches.len(), 1);

        let nulls = search_tree(
            &doc,
            &TreeSearchOptions {
                query: "null".into(),
                match_keys: false,
                match_values: true,
                ..Default::default()
            },
            &cancel,
            10,
        )
        .unwrap();
        assert_eq!(nulls.matches.len(), 1);
    }

    #[test]
    fn handles_empty_query_disabled_flags_and_empty_containers() {
        let cancel = AtomicBool::new(false);
        let empty_obj = parse_json("{}").unwrap();

        let no_query = search_tree(&empty_obj, &TreeSearchOptions::default(), &cancel, 10).unwrap();
        assert!(no_query.matches.is_empty());

        let both_off = search_tree(
            &sample(),
            &TreeSearchOptions {
                query: "a".into(),
                match_keys: false,
                match_values: false,
                ..Default::default()
            },
            &cancel,
            10,
        )
        .unwrap();
        assert!(both_off.matches.is_empty());
    }

    #[test]
    fn searches_deeply_nested_unicode_and_duplicate_keys() {
        let cancel = AtomicBool::new(false);

        // 100 levels deep (no stack overflow)
        let mut deep_raw = String::new();
        for _ in 0..100 {
            deep_raw.push_str(r#"{"n":"#);
        }
        deep_raw.push_str(r#"{"café":"日本語 🚀"}"#);
        for _ in 0..100 {
            deep_raw.push('}');
        }
        let deep = parse_json(&deep_raw).unwrap();

        let key_hit = search_tree(
            &deep,
            &TreeSearchOptions {
                query: "CAFÉ".into(),
                case_sensitive: false,
                match_keys: true,
                match_values: false,
                ..Default::default()
            },
            &cancel,
            10,
        )
        .unwrap();
        assert_eq!(key_hit.matches.len(), 1);
        assert_eq!(key_hit.matches[0].path.len(), 101);
        assert!(key_hit.matches[0].matched_key);

        let emoji_hit = search_tree(
            &deep,
            &TreeSearchOptions {
                query: "日本語 🚀".into(),
                match_keys: false,
                match_values: true,
                ..Default::default()
            },
            &cancel,
            10,
        )
        .unwrap();
        assert_eq!(emoji_hit.matches.len(), 1);
        assert!(emoji_hit.matches[0].matched_value);

        // Same key across sibling objects
        let siblings = parse_json(r#"{"a":{"id":1},"b":{"id":2}}"#).unwrap();
        let ids = search_tree(
            &siblings,
            &TreeSearchOptions {
                query: "id".into(),
                match_keys: true,
                match_values: false,
                ..Default::default()
            },
            &cancel,
            10,
        )
        .unwrap();
        assert_eq!(ids.matches.len(), 2);
        assert_ne!(ids.matches[0].path, ids.matches[1].path);
    }
}
