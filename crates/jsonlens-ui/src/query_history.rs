use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;

pub const SCHEMA_ID: &str = "me.yashgaurkar.JsonLens";
pub const KEY_ENABLED: &str = "enable-query-history";
pub const KEY_HISTORY: &str = "query-history";
pub const MAX_QUERY_HISTORY: usize = 20;

/// Adds a successful query to the front of `existing`, trimming whitespace,
/// removing duplicates, and capping the list at `MAX_QUERY_HISTORY`.
pub fn push_query_history(existing: &[String], query: &str) -> Vec<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return existing.to_vec();
    }

    let mut next = Vec::with_capacity((existing.len() + 1).min(MAX_QUERY_HISTORY));
    next.push(trimmed.to_owned());
    for item in existing {
        if item != trimmed {
            next.push(item.clone());
            if next.len() >= MAX_QUERY_HISTORY {
                break;
            }
        }
    }
    next
}

/// Schema-guarded GSettings wrapper for JSONPath query history.
///
/// Only successful query strings are stored — never document contents or results.
/// Falls back cleanly to an in-memory store when the schema is not installed.
#[derive(Clone)]
pub struct QueryHistoryStore {
    settings: Option<gio::Settings>,
    mem_enabled: Rc<Cell<bool>>,
    mem_entries: Rc<RefCell<Vec<String>>>,
}

impl QueryHistoryStore {
    pub fn new() -> Self {
        let settings = gio::SettingsSchemaSource::default()
            .and_then(|source| source.lookup(SCHEMA_ID, true))
            .map(|_| gio::Settings::new(SCHEMA_ID));

        Self {
            settings,
            mem_enabled: Rc::new(Cell::new(true)),
            mem_entries: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub fn is_enabled(&self) -> bool {
        if let Some(ref settings) = self.settings {
            settings.boolean(KEY_ENABLED)
        } else {
            self.mem_enabled.get()
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        if let Some(ref settings) = self.settings {
            let _ = settings.set_boolean(KEY_ENABLED, enabled);
        } else {
            self.mem_enabled.set(enabled);
        }
    }

    pub fn entries(&self) -> Vec<String> {
        if let Some(ref settings) = self.settings {
            settings
                .strv(KEY_HISTORY)
                .into_iter()
                .map(|s| s.to_string())
                .collect()
        } else {
            self.mem_entries.borrow().clone()
        }
    }

    pub fn record_success(&self, query: &str) {
        if !self.is_enabled() {
            return;
        }
        let current = self.entries();
        let next = push_query_history(&current, query);
        if next == current {
            return;
        }
        if let Some(ref settings) = self.settings {
            let refs: Vec<&str> = next.iter().map(String::as_str).collect();
            let _ = settings.set_strv(KEY_HISTORY, refs);
        } else {
            self.mem_entries.replace(next);
        }
    }

    pub fn clear(&self) {
        if let Some(ref settings) = self.settings {
            let _ = settings.set_strv(KEY_HISTORY, [] as [&str; 0]);
        } else {
            self.mem_entries.borrow_mut().clear();
        }
    }
}

impl Default for QueryHistoryStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_empty_and_whitespace_queries() {
        let existing = vec!["$.a".to_string()];
        assert_eq!(push_query_history(&existing, ""), existing);
        assert_eq!(push_query_history(&existing, "   \t\n "), existing);
    }

    #[test]
    fn trims_and_deduplicates_moving_latest_to_front() {
        let existing = vec!["$.a".to_string(), "$.b".to_string(), "$.c".to_string()];
        let next = push_query_history(&existing, "  $.b  ");
        assert_eq!(next, vec!["$.b", "$.a", "$.c"]);
    }

    #[test]
    fn caps_history_at_twenty_entries() {
        let mut history = Vec::new();
        for i in 0..25 {
            history = push_query_history(&history, &format!("$.item_{i}"));
        }
        assert_eq!(history.len(), MAX_QUERY_HISTORY);
        assert_eq!(history.first().map(String::as_str), Some("$.item_24"));
        assert_eq!(history.last().map(String::as_str), Some("$.item_5"));
    }

    #[test]
    fn preserves_unicode_and_filter_expressions() {
        let expr = "$.users[?@.city == \"東京\"].name";
        let next = push_query_history(&[], expr);
        assert_eq!(next, vec![expr]);
    }
}
