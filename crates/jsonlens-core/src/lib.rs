pub mod format;
pub mod jsonl;
pub mod parser;
pub mod query;
pub mod search;
pub mod spans;
pub mod tree;

pub use format::{
    format_minified, format_minified_with_value, format_pretty, format_pretty_with_value,
};
pub use jsonl::{is_jsonl_path, parse_jsonl, JsonlDocument, JsonlRecord};
pub use parser::{
    compute_stats, format_bytes, format_duration, parse_json, parse_json_with_stats,
    strip_utf8_bom, validate_json, DocumentStats, JsonError,
};
pub use query::{evaluate_query, QueryError, QueryResult};
pub use search::{
    search_tree, SearchError, TreeMatch, TreeSearchOptions, TreeSearchResult,
    DEFAULT_MAX_TREE_MATCHES,
};
pub use serde_json::Value as JsonValue;
pub use spans::{byte_offset_to_line_col, line_col_to_byte_offset, SourceSpan, SpanIndex};
