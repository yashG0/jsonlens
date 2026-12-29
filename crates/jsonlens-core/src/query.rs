use serde_json::Value;
use thiserror::Error;

/// Error returned when a JSONPath query string cannot be parsed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("Invalid JSONPath: {message}")]
pub struct QueryError {
    pub message: String,
}

impl QueryError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// Result of evaluating a JSONPath query against a JSON document.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryResult {
    pub match_count: usize,
    pub value: Value,
}

#[derive(Debug, Clone)]
enum Selector {
    Key(String),
    Index(isize),
    Slice {
        start: Option<isize>,
        end: Option<isize>,
        step: isize,
    },
    Wildcard,
    RecursiveDescent(Box<Selector>),
    Filter(FilterExpr),
}

#[derive(Debug, Clone)]
enum FilterExpr {
    Exists(Vec<RelStep>),
    Compare {
        path: Vec<RelStep>,
        op: CompareOp,
        literal: Value,
    },
    And(Box<FilterExpr>, Box<FilterExpr>),
    Or(Box<FilterExpr>, Box<FilterExpr>),
}

#[derive(Debug, Clone)]
enum RelStep {
    Key(String),
    Index(isize),
}

#[derive(Debug, Clone, Copy)]
enum CompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// Evaluates a JSONPath query against `root` and returns the matching values.
///
/// Supported syntax:
/// - Root `$`
/// - Dot & bracket member access: `$.data.id`, `$["a-b"]`, `$['a b']`
/// - Array indexing & negative indices: `$[0]`, `$.items[-1]`
/// - Slices: `$.items[0:3]`, `$.items[::2]`, `$.items[1:]`
/// - Wildcards: `$.*`, `$.items[*].name`
/// - Recursive descent: `$..id`, `$..items[0]`, `$..*`
/// - Filter expressions: `$.items[?@.price > 10 && @.active == true]`, `$.items[?(@.email)]`
pub fn evaluate_query(root: &Value, expr: &str) -> Result<QueryResult, QueryError> {
    let selectors = parse_query(expr)?;
    let mut current: Vec<&Value> = vec![root];

    for selector in &selectors {
        let mut next = Vec::new();
        for node in current {
            apply_selector(node, selector, &mut next);
        }
        current = next;
    }

    let match_count = current.len();
    let value = match current.as_slice() {
        [] => Value::Array(Vec::new()),
        [single] if !produces_multiple_by_default(&selectors) => (*single).clone(),
        _ => Value::Array(current.into_iter().cloned().collect()),
    };

    Ok(QueryResult { match_count, value })
}

fn produces_multiple_by_default(selectors: &[Selector]) -> bool {
    selectors.iter().any(|s| {
        matches!(
            s,
            Selector::Wildcard
                | Selector::Slice { .. }
                | Selector::RecursiveDescent(_)
                | Selector::Filter(_)
        )
    })
}

fn apply_selector<'a>(node: &'a Value, selector: &Selector, out: &mut Vec<&'a Value>) {
    match selector {
        Selector::Key(key) => {
            if let Value::Object(map) = node {
                if let Some(child) = map.get(key.as_str()) {
                    out.push(child);
                }
            }
        }
        Selector::Index(idx) => {
            if let Value::Array(items) = node {
                if let Some(resolved) = resolve_index(items.len(), *idx) {
                    out.push(&items[resolved]);
                }
            }
        }
        Selector::Slice { start, end, step } => {
            if let Value::Array(items) = node {
                apply_slice(items, *start, *end, *step, out);
            }
        }
        Selector::Wildcard => match node {
            Value::Object(map) => out.extend(map.values()),
            Value::Array(items) => out.extend(items.iter()),
            _ => {}
        },
        Selector::RecursiveDescent(inner) => {
            let mut stack = vec![node];
            while let Some(cur) = stack.pop() {
                apply_selector(cur, inner, out);
                match cur {
                    Value::Object(map) => {
                        for child in map.values().rev() {
                            stack.push(child);
                        }
                    }
                    Value::Array(items) => {
                        for child in items.iter().rev() {
                            stack.push(child);
                        }
                    }
                    _ => {}
                }
            }
        }
        Selector::Filter(expr) => match node {
            Value::Array(items) => {
                for item in items {
                    if eval_filter(item, expr) {
                        out.push(item);
                    }
                }
            }
            Value::Object(map) => {
                for item in map.values() {
                    if eval_filter(item, expr) {
                        out.push(item);
                    }
                }
            }
            _ => {}
        },
    }
}

fn resolve_index(len: usize, idx: isize) -> Option<usize> {
    let resolved = if idx < 0 { len as isize + idx } else { idx };
    if resolved >= 0 && (resolved as usize) < len {
        Some(resolved as usize)
    } else {
        None
    }
}

fn apply_slice<'a>(
    items: &'a [Value],
    start: Option<isize>,
    end: Option<isize>,
    step: isize,
    out: &mut Vec<&'a Value>,
) {
    if step == 0 {
        return;
    }
    let len = items.len() as isize;
    if step > 0 {
        let s = match start {
            Some(v) if v < 0 => (len + v).max(0),
            Some(v) => v.min(len),
            None => 0,
        };
        let e = match end {
            Some(v) if v < 0 => (len + v).max(0),
            Some(v) => v.min(len),
            None => len,
        };
        let mut i = s;
        while i < e {
            out.push(&items[i as usize]);
            i += step;
        }
    } else {
        let s = match start {
            Some(v) if v < 0 => (len + v).clamp(-1, len - 1),
            Some(v) => v.clamp(-1, len - 1),
            None => len - 1,
        };
        let e = match end {
            Some(v) if v < 0 => (len + v).clamp(-1, len - 1),
            Some(v) => v.clamp(-1, len - 1),
            None => -1,
        };
        let mut i = s;
        while i > e {
            out.push(&items[i as usize]);
            i += step;
        }
    }
}

fn eval_filter(item: &Value, expr: &FilterExpr) -> bool {
    match expr {
        FilterExpr::Exists(path) => resolve_rel_path(item, path).is_some(),
        FilterExpr::Compare { path, op, literal } => {
            let Some(val) = resolve_rel_path(item, path) else {
                return false;
            };
            compare_values(val, *op, literal)
        }
        FilterExpr::And(lhs, rhs) => eval_filter(item, lhs) && eval_filter(item, rhs),
        FilterExpr::Or(lhs, rhs) => eval_filter(item, lhs) || eval_filter(item, rhs),
    }
}

fn resolve_rel_path<'a>(mut current: &'a Value, path: &[RelStep]) -> Option<&'a Value> {
    for step in path {
        current = match step {
            RelStep::Key(k) => current.get(k.as_str())?,
            RelStep::Index(i) => {
                let items = current.as_array()?;
                let resolved = resolve_index(items.len(), *i)?;
                &items[resolved]
            }
        };
    }
    Some(current)
}

fn compare_values(lhs: &Value, op: CompareOp, rhs: &Value) -> bool {
    match op {
        CompareOp::Eq => json_equal(lhs, rhs),
        CompareOp::Ne => !json_equal(lhs, rhs),
        CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge => {
            let ord = match (lhs, rhs) {
                (Value::Number(a), Value::Number(b)) => {
                    let af = a.as_f64();
                    let bf = b.as_f64();
                    match (af, bf) {
                        (Some(x), Some(y)) => x.partial_cmp(&y),
                        _ => None,
                    }
                }
                (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
                _ => None,
            };
            let Some(ord) = ord else {
                return false;
            };
            match op {
                CompareOp::Lt => ord.is_lt(),
                CompareOp::Le => ord.is_le(),
                CompareOp::Gt => ord.is_gt(),
                CompareOp::Ge => ord.is_ge(),
                _ => unreachable!(),
            }
        }
    }
}

fn json_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if x == y {
                true
            } else {
                matches!((x.as_f64(), y.as_f64()), (Some(xf), Some(yf)) if xf == yf)
            }
        }
        _ => a == b,
    }
}

struct Parser<'a> {
    input: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Self { input, pos: 0 }
    }

    fn remaining(&self) -> &'a str {
        &self.input[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.remaining().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn skip_ws(&mut self) {
        while let Some(ch) = self.peek() {
            if ch.is_ascii_whitespace() {
                self.bump();
            } else {
                break;
            }
        }
    }

    fn expect(&mut self, expected: char) -> Result<(), QueryError> {
        match self.bump() {
            Some(ch) if ch == expected => Ok(()),
            Some(ch) => Err(QueryError::new(format!(
                "Expected '{expected}', got '{ch}'"
            ))),
            None => Err(QueryError::new(format!(
                "Expected '{expected}', got end of query"
            ))),
        }
    }

    fn parse_ident(&mut self) -> Result<String, QueryError> {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if ch.is_alphanumeric() || ch == '_' || ch == '-' || ch == '$' {
                self.bump();
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(QueryError::new("Expected property name"));
        }
        Ok(self.input[start..self.pos].to_string())
    }

    fn parse_quoted_string(&mut self) -> Result<String, QueryError> {
        let quote = self
            .bump()
            .filter(|c| *c == '"' || *c == '\'')
            .ok_or_else(|| QueryError::new("Expected quoted string"))?;
        let mut out = String::new();
        while let Some(ch) = self.bump() {
            if ch == quote {
                return Ok(out);
            }
            if ch == '\\' {
                let escaped = self
                    .bump()
                    .ok_or_else(|| QueryError::new("Unterminated escape sequence"))?;
                match escaped {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    '\'' => out.push('\''),
                    other => out.push(other),
                }
            } else {
                out.push(ch);
            }
        }
        Err(QueryError::new("Unterminated string literal"))
    }

    fn parse_isize_opt(&mut self) -> Result<Option<isize>, QueryError> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.bump();
        }
        while let Some(ch) = self.peek() {
            if ch.is_ascii_digit() {
                self.bump();
            } else {
                break;
            }
        }
        if self.pos == start {
            return Ok(None);
        }
        let s = &self.input[start..self.pos];
        s.parse::<isize>()
            .map(Some)
            .map_err(|_| QueryError::new(format!("Invalid integer '{s}'")))
    }

    fn parse_bracket_selector(&mut self) -> Result<Selector, QueryError> {
        self.expect('[')?;
        self.skip_ws();

        let selector = match self.peek() {
            Some('*') => {
                self.bump();
                Selector::Wildcard
            }
            Some('"') | Some('\'') => Selector::Key(self.parse_quoted_string()?),
            Some('?') => {
                self.bump();
                self.skip_ws();
                let expr = self.parse_filter_or()?;
                Selector::Filter(expr)
            }
            Some(_) => {
                let first = self.parse_isize_opt()?;
                self.skip_ws();
                if self.peek() == Some(':') {
                    self.bump();
                    self.skip_ws();
                    let second = self.parse_isize_opt()?;
                    self.skip_ws();
                    let step = if self.peek() == Some(':') {
                        self.bump();
                        self.skip_ws();
                        self.parse_isize_opt()?.unwrap_or(1)
                    } else {
                        1
                    };
                    if step == 0 {
                        return Err(QueryError::new("Slice step cannot be 0"));
                    }
                    Selector::Slice {
                        start: first,
                        end: second,
                        step,
                    }
                } else if let Some(idx) = first {
                    Selector::Index(idx)
                } else {
                    return Err(QueryError::new(
                        "Expected index, slice, wildcard, or quoted key",
                    ));
                }
            }
            None => return Err(QueryError::new("Unclosed '[' in query")),
        };

        self.skip_ws();
        self.expect(']')?;
        Ok(selector)
    }

    fn parse_filter_or(&mut self) -> Result<FilterExpr, QueryError> {
        let mut lhs = self.parse_filter_and()?;
        loop {
            self.skip_ws();
            if self.remaining().starts_with("||") {
                self.pos += 2;
                let rhs = self.parse_filter_and()?;
                lhs = FilterExpr::Or(Box::new(lhs), Box::new(rhs));
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_filter_and(&mut self) -> Result<FilterExpr, QueryError> {
        let mut lhs = self.parse_filter_atom()?;
        loop {
            self.skip_ws();
            if self.remaining().starts_with("&&") {
                self.pos += 2;
                let rhs = self.parse_filter_atom()?;
                lhs = FilterExpr::And(Box::new(lhs), Box::new(rhs));
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_filter_atom(&mut self) -> Result<FilterExpr, QueryError> {
        self.skip_ws();
        if self.peek() == Some('(') {
            self.bump();
            let inner = self.parse_filter_or()?;
            self.skip_ws();
            self.expect(')')?;
            return Ok(inner);
        }

        if self.bump() != Some('@') {
            return Err(QueryError::new("Expected '@' in filter expression"));
        }

        let mut path = Vec::new();
        loop {
            match self.peek() {
                Some('.') => {
                    self.bump();
                    path.push(RelStep::Key(self.parse_ident()?));
                }
                Some('[') => {
                    self.bump();
                    self.skip_ws();
                    match self.peek() {
                        Some('"') | Some('\'') => {
                            path.push(RelStep::Key(self.parse_quoted_string()?));
                        }
                        _ => {
                            let idx = self
                                .parse_isize_opt()?
                                .ok_or_else(|| QueryError::new("Expected array index in filter"))?;
                            path.push(RelStep::Index(idx));
                        }
                    }
                    self.skip_ws();
                    self.expect(']')?;
                }
                _ => break,
            }
        }

        self.skip_ws();
        let op = if self.remaining().starts_with("==") {
            self.pos += 2;
            Some(CompareOp::Eq)
        } else if self.remaining().starts_with("!=") {
            self.pos += 2;
            Some(CompareOp::Ne)
        } else if self.remaining().starts_with("<=") {
            self.pos += 2;
            Some(CompareOp::Le)
        } else if self.remaining().starts_with(">=") {
            self.pos += 2;
            Some(CompareOp::Ge)
        } else if self.peek() == Some('<') {
            self.bump();
            Some(CompareOp::Lt)
        } else if self.peek() == Some('>') {
            self.bump();
            Some(CompareOp::Gt)
        } else {
            None
        };

        let Some(op) = op else {
            return Ok(FilterExpr::Exists(path));
        };

        self.skip_ws();
        let literal = self.parse_literal()?;
        Ok(FilterExpr::Compare { path, op, literal })
    }

    fn parse_literal(&mut self) -> Result<Value, QueryError> {
        match self.peek() {
            Some('"') | Some('\'') => Ok(Value::String(self.parse_quoted_string()?)),
            Some(_) if self.remaining().starts_with("true") => {
                self.pos += 4;
                Ok(Value::Bool(true))
            }
            Some(_) if self.remaining().starts_with("false") => {
                self.pos += 5;
                Ok(Value::Bool(false))
            }
            Some(_) if self.remaining().starts_with("null") => {
                self.pos += 4;
                Ok(Value::Null)
            }
            Some(ch) if ch == '-' || ch.is_ascii_digit() => {
                let start = self.pos;
                if self.peek() == Some('-') {
                    self.bump();
                }
                while let Some(c) = self.peek() {
                    if c.is_ascii_digit()
                        || c == '.'
                        || c == 'e'
                        || c == 'E'
                        || c == '+'
                        || c == '-'
                    {
                        if (c == '+' || c == '-')
                            && !matches!(self.input[..self.pos].chars().last(), Some('e' | 'E'))
                        {
                            break;
                        }
                        self.bump();
                    } else {
                        break;
                    }
                }
                let raw = &self.input[start..self.pos];
                serde_json::from_str::<Value>(raw)
                    .map_err(|_| QueryError::new(format!("Invalid number literal '{raw}'")))
            }
            _ => Err(QueryError::new(
                "Expected literal value in filter expression",
            )),
        }
    }
}

fn parse_query(expr: &str) -> Result<Vec<Selector>, QueryError> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err(QueryError::new("Query cannot be empty"));
    }

    let mut parser = Parser::new(trimmed);
    if parser.bump() != Some('$') {
        return Err(QueryError::new("Query must start with '$'"));
    }

    let mut selectors = Vec::new();
    loop {
        parser.skip_ws();
        match parser.peek() {
            None => break,
            Some('.') => {
                parser.bump();
                if parser.peek() == Some('.') {
                    parser.bump();
                    let inner = match parser.peek() {
                        Some('*') => {
                            parser.bump();
                            Selector::Wildcard
                        }
                        Some('[') => parser.parse_bracket_selector()?,
                        Some(_) => Selector::Key(parser.parse_ident()?),
                        None => return Err(QueryError::new("Expected selector after '..'")),
                    };
                    selectors.push(Selector::RecursiveDescent(Box::new(inner)));
                } else if parser.peek() == Some('*') {
                    parser.bump();
                    selectors.push(Selector::Wildcard);
                } else {
                    selectors.push(Selector::Key(parser.parse_ident()?));
                }
            }
            Some('[') => {
                selectors.push(parser.parse_bracket_selector()?);
            }
            Some(ch) => {
                return Err(QueryError::new(format!(
                    "Unexpected character '{ch}' in query"
                )));
            }
        }
    }

    Ok(selectors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_json;

    fn sample_doc() -> Value {
        parse_json(
            r#"{
              "store": {
                "name": "JsonLens Books",
                "special-key": "found",
                "books": [
                  { "id": 1, "title": "Rust", "price": 29.99, "in_stock": true },
                  { "id": 2, "title": "GTK4", "price": 19.50, "in_stock": false },
                  { "id": 3, "title": "GNOME", "price": 45.00, "in_stock": true }
                ]
              }
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn queries_root_keys_and_bracket_notation() {
        let doc = sample_doc();
        let root = evaluate_query(&doc, "$").unwrap();
        assert_eq!(root.match_count, 1);
        assert_eq!(root.value, doc);

        let name = evaluate_query(&doc, "$.store.name").unwrap();
        assert_eq!(name.match_count, 1);
        assert_eq!(name.value, Value::String("JsonLens Books".into()));

        let special = evaluate_query(&doc, r#"$.store["special-key"]"#).unwrap();
        assert_eq!(special.value, Value::String("found".into()));

        let single_quoted = evaluate_query(&doc, "$.store['special-key']").unwrap();
        assert_eq!(single_quoted.value, Value::String("found".into()));
    }

    #[test]
    fn queries_indices_negative_indices_and_slices() {
        let doc = sample_doc();
        let first = evaluate_query(&doc, "$.store.books[0].title").unwrap();
        assert_eq!(first.value, Value::String("Rust".into()));

        let last = evaluate_query(&doc, "$.store.books[-1].title").unwrap();
        assert_eq!(last.value, Value::String("GNOME".into()));

        let slice = evaluate_query(&doc, "$.store.books[0:2].id").unwrap();
        assert_eq!(slice.match_count, 2);
        assert_eq!(slice.value, parse_json("[1, 2]").unwrap());

        let stepped = evaluate_query(&doc, "$.store.books[::2].id").unwrap();
        assert_eq!(stepped.value, parse_json("[1, 3]").unwrap());
    }

    #[test]
    fn queries_wildcards_and_recursive_descent() {
        let doc = sample_doc();
        let titles = evaluate_query(&doc, "$.store.books[*].title").unwrap();
        assert_eq!(titles.match_count, 3);
        assert_eq!(
            titles.value,
            parse_json(r#"["Rust","GTK4","GNOME"]"#).unwrap()
        );

        let ids = evaluate_query(&doc, "$..id").unwrap();
        assert_eq!(ids.match_count, 3);
        assert_eq!(ids.value, parse_json("[1, 2, 3]").unwrap());
    }

    #[test]
    fn queries_filter_expressions() {
        let doc = sample_doc();
        let cheap = evaluate_query(&doc, "$.store.books[?@.price < 30].id").unwrap();
        assert_eq!(cheap.value, parse_json("[1, 2]").unwrap());

        let available_expensive = evaluate_query(
            &doc,
            "$.store.books[?(@.in_stock == true && @.price > 30)].title",
        )
        .unwrap();
        assert_eq!(
            available_expensive.value,
            parse_json(r#"["GNOME"]"#).unwrap()
        );

        let exists = evaluate_query(&doc, "$.store.books[?@.title]").unwrap();
        assert_eq!(exists.match_count, 3);

        let by_string = evaluate_query(&doc, r#"$.store.books[?@.title == "GTK4"].id"#).unwrap();
        assert_eq!(by_string.value, parse_json("[2]").unwrap());
    }

    #[test]
    fn rejects_invalid_queries() {
        let doc = sample_doc();
        assert!(evaluate_query(&doc, "").is_err());
        assert!(evaluate_query(&doc, "store.name").is_err());
        assert!(evaluate_query(&doc, "$.store[0").is_err());
        assert!(evaluate_query(&doc, "$.store[0:2:0]").is_err());
        assert!(evaluate_query(&doc, "$..").is_err());
    }
}
