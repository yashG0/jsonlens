use std::mem;

use serde_json::Value;

use crate::parser::{strip_utf8_bom, JsonError};
use crate::tree::PathSegment;

const NONE: u32 = u32::MAX;

/// Exact UTF-8 byte offsets into the original source string (including any leading BOM).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceSpan {
    pub key_start: Option<u32>,
    pub key_end: Option<u32>,
    pub value_start: u32,
    pub value_end: u32,
}

/// Compact 32-byte node stored in a flat arena with zero per-node heap allocations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpanNode {
    parent: u32,
    first_child: u32,
    last_child: u32,
    next_sibling: u32,
    /// `u32::MAX` for root or object members; 0-based index for array elements.
    array_index: u32,
    /// Byte offset of opening quote for object member key (`u32::MAX` if none).
    key_start: u32,
    /// Byte offset immediately after closing quote for object member key (`u32::MAX` if none).
    key_end: u32,
    value_start: u32,
    value_end: u32,
}

impl SpanNode {
    pub fn to_span(self) -> SourceSpan {
        SourceSpan {
            key_start: (self.key_start != NONE).then_some(self.key_start),
            key_end: (self.key_end != NONE).then_some(self.key_end),
            value_start: self.value_start,
            value_end: self.value_end,
        }
    }

    fn contains_byte(self, byte_offset: u32) -> bool {
        let start = if self.key_start != NONE {
            self.key_start
        } else {
            self.value_start
        };
        byte_offset >= start && byte_offset <= self.value_end
    }
}

/// Flat, zero-per-node-allocation source span index built iteratively over valid JSON.
#[derive(Debug, Clone)]
pub struct SpanIndex {
    pub nodes: Vec<SpanNode>,
    pub has_duplicate_keys: bool,
}

impl SpanIndex {
    /// Builds source byte spans for `input` (supports a single leading UTF-8 BOM).
    /// Byte offsets are relative to the full `input` slice (including the BOM if present).
    pub fn build(input: &str) -> Result<Self, JsonError> {
        let trimmed = strip_utf8_bom(input);
        let bom_len = input.len() - trimmed.len();
        if input.len() > u32::MAX as usize {
            return Err(JsonError {
                line: 1,
                column: 1,
                message: "File exceeds 4 GiB span index limit".to_string(),
            });
        }

        let mut scanner = SpanScanner {
            bytes: input.as_bytes(),
            pos: bom_len,
            nodes: Vec::new(),
            has_duplicate_keys: false,
        };
        scanner.scan_document()?;
        Ok(Self {
            nodes: scanner.nodes,
            has_duplicate_keys: scanner.has_duplicate_keys,
        })
    }

    /// Approximate heap memory consumed by the span arena in bytes.
    pub fn memory_bytes(&self) -> usize {
        self.nodes.capacity() * mem::size_of::<SpanNode>()
    }

    /// Resolves a Tree View `path` to its exact source span in `input`.
    /// For duplicate object keys, matches `serde_json`'s last-write-wins semantics.
    pub fn span_for_path(&self, input: &str, path: &[PathSegment]) -> Option<SourceSpan> {
        let mut current = if self.nodes.is_empty() {
            return None;
        } else {
            0usize
        };

        for segment in path {
            let mut matched = None;
            let mut child = self.nodes[current].first_child;
            while child != NONE {
                let node = self.nodes[child as usize];
                let hit = match segment {
                    PathSegment::Index(idx) => node.array_index as usize == *idx,
                    PathSegment::Key(target_key) => {
                        if node.key_start != NONE && node.key_end != NONE {
                            let raw_key = &input[node.key_start as usize..node.key_end as usize];
                            decode_json_string(raw_key).as_deref() == Some(target_key.as_str())
                        } else {
                            false
                        }
                    }
                };
                if hit {
                    // Keep iterating on object keys so duplicate keys resolve to the LAST value,
                    // matching serde_json's preserve_order behavior.
                    matched = Some(child as usize);
                    if matches!(segment, PathSegment::Index(_)) {
                        break;
                    }
                }
                child = node.next_sibling;
            }
            current = matched?;
        }

        Some(self.nodes[current].to_span())
    }

    /// Finds the deepest JSON path whose key or value span encloses `byte_offset`.
    pub fn path_at_byte(&self, input: &str, byte_offset: usize) -> Option<Vec<PathSegment>> {
        if self.nodes.is_empty() || byte_offset > u32::MAX as usize {
            return None;
        }
        let target = byte_offset as u32;
        if !self.nodes[0].contains_byte(target) {
            return None;
        }

        let mut current = 0usize;
        let mut path = Vec::new();
        loop {
            let mut deeper = None;
            let mut child = self.nodes[current].first_child;
            while child != NONE {
                let node = self.nodes[child as usize];
                if node.contains_byte(target) {
                    deeper = Some((child as usize, node));
                    break;
                }
                child = node.next_sibling;
            }
            let Some((child_idx, node)) = deeper else {
                break;
            };
            if node.array_index != NONE {
                path.push(PathSegment::Index(node.array_index as usize));
            } else if node.key_start != NONE && node.key_end != NONE {
                let raw_key = &input[node.key_start as usize..node.key_end as usize];
                let decoded = decode_json_string(raw_key)?;
                path.push(PathSegment::Key(decoded));
            }
            current = child_idx;
        }
        Some(path)
    }
}

/// Converts a UTF-8 byte offset in `text` into 0-based `(line, line_byte_index)`.
/// Suitable for GTK's `TextBuffer::iter_at_line_index(line, line_byte_index)`.
pub fn byte_offset_to_line_col(text: &str, byte_offset: usize) -> (i32, i32) {
    let clamped = byte_offset.min(text.len());
    let prefix = &text[..clamped];
    let mut line = 0i32;
    let mut line_start = 0usize;
    for (idx, b) in prefix.bytes().enumerate() {
        if b == b'\n' {
            line += 1;
            line_start = idx + 1;
        }
    }
    (line, (clamped - line_start) as i32)
}

/// Converts a 0-based `(line, line_byte_index)` from GTK's `TextIter` into a UTF-8 byte offset.
pub fn line_col_to_byte_offset(text: &str, line: i32, line_byte_index: i32) -> usize {
    if line <= 0 {
        return (line_byte_index.max(0) as usize).min(text.len());
    }
    let target_line = line as usize;
    let mut current_line = 0usize;
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            current_line += 1;
            if current_line == target_line {
                let line_start = idx + 1;
                return (line_start + line_byte_index.max(0) as usize).min(text.len());
            }
        }
    }
    text.len()
}

fn decode_json_string(raw_quoted: &str) -> Option<String> {
    if !raw_quoted.contains('\\') && raw_quoted.len() >= 2 {
        return Some(raw_quoted[1..raw_quoted.len() - 1].to_string());
    }
    match serde_json::from_str::<Value>(raw_quoted).ok()? {
        Value::String(s) => Some(s),
        _ => None,
    }
}

enum FrameKind {
    Object { need_comma: bool },
    Array { next_index: u32, need_comma: bool },
}

struct Frame {
    node_idx: usize,
    kind: FrameKind,
}

struct SpanScanner<'a> {
    bytes: &'a [u8],
    pos: usize,
    nodes: Vec<SpanNode>,
    has_duplicate_keys: bool,
}

impl<'a> SpanScanner<'a> {
    fn error_here(&self, msg: impl Into<String>) -> JsonError {
        let mut line = 1usize;
        let mut line_start = 0usize;
        let limit = self.pos.min(self.bytes.len());
        for (i, &b) in self.bytes[..limit].iter().enumerate() {
            if b == b'\n' {
                line += 1;
                line_start = i + 1;
            }
        }
        JsonError {
            line,
            column: limit - line_start + 1,
            message: msg.into(),
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\r' | b'\n' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn alloc_node(
        &mut self,
        parent: u32,
        array_index: u32,
        key_start: u32,
        key_end: u32,
        value_start: u32,
        value_end: u32,
    ) -> usize {
        let idx = self.nodes.len();
        self.nodes.push(SpanNode {
            parent,
            first_child: NONE,
            last_child: NONE,
            next_sibling: NONE,
            array_index,
            key_start,
            key_end,
            value_start,
            value_end,
        });
        if parent != NONE {
            let last = self.nodes[parent as usize].last_child;
            if last == NONE {
                self.nodes[parent as usize].first_child = idx as u32;
            } else {
                self.nodes[last as usize].next_sibling = idx as u32;
            }
            self.nodes[parent as usize].last_child = idx as u32;
        }
        idx
    }

    fn scan_string(&mut self) -> Result<(u32, u32), JsonError> {
        if self.bytes.get(self.pos) != Some(&b'"') {
            return Err(self.error_here("expected string"));
        }
        let start = self.pos as u32;
        self.pos += 1;
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b'"' => {
                    self.pos += 1;
                    return Ok((start, self.pos as u32));
                }
                b'\\' => {
                    self.pos += 1;
                    if self.pos >= self.bytes.len() {
                        return Err(self.error_here("unterminated escape sequence"));
                    }
                    if self.bytes[self.pos] == b'u' {
                        if self.pos + 4 >= self.bytes.len() {
                            return Err(self.error_here("incomplete unicode escape"));
                        }
                        self.pos += 5;
                    } else {
                        self.pos += 1;
                    }
                }
                _ => self.pos += 1,
            }
        }
        Err(self.error_here("unterminated string"))
    }

    fn scan_scalar(&mut self) -> Result<(u32, u32), JsonError> {
        let start = self.pos as u32;
        match self.bytes.get(self.pos) {
            Some(b'"') => self.scan_string(),
            Some(b't') if self.bytes[self.pos..].starts_with(b"true") => {
                self.pos += 4;
                Ok((start, self.pos as u32))
            }
            Some(b'f') if self.bytes[self.pos..].starts_with(b"false") => {
                self.pos += 5;
                Ok((start, self.pos as u32))
            }
            Some(b'n') if self.bytes[self.pos..].starts_with(b"null") => {
                self.pos += 4;
                Ok((start, self.pos as u32))
            }
            Some(b'-' | b'0'..=b'9') => {
                while self.pos < self.bytes.len() {
                    match self.bytes[self.pos] {
                        b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9' => self.pos += 1,
                        _ => break,
                    }
                }
                Ok((start, self.pos as u32))
            }
            _ => Err(self.error_here("expected value")),
        }
    }

    fn check_duplicate_key(&mut self, parent_idx: usize, new_key_start: u32, new_key_end: u32) {
        if self.has_duplicate_keys {
            return;
        }
        let new_raw = &self.bytes[new_key_start as usize..new_key_end as usize];
        let mut child = self.nodes[parent_idx].first_child;
        while child != NONE {
            let n = self.nodes[child as usize];
            if n.key_start != NONE && n.key_end != NONE {
                let existing = &self.bytes[n.key_start as usize..n.key_end as usize];
                if existing == new_raw {
                    self.has_duplicate_keys = true;
                    return;
                }
            }
            child = n.next_sibling;
        }
    }

    fn scan_document(&mut self) -> Result<(), JsonError> {
        let mut stack: Vec<Frame> = Vec::new();
        self.skip_ws();
        let Some(&first) = self.bytes.get(self.pos) else {
            return Err(self.error_here("EOF while parsing a value"));
        };

        match first {
            b'{' => {
                let start = self.pos as u32;
                self.pos += 1;
                let root = self.alloc_node(NONE, NONE, NONE, NONE, start, start);
                stack.push(Frame {
                    node_idx: root,
                    kind: FrameKind::Object { need_comma: false },
                });
            }
            b'[' => {
                let start = self.pos as u32;
                self.pos += 1;
                let root = self.alloc_node(NONE, NONE, NONE, NONE, start, start);
                stack.push(Frame {
                    node_idx: root,
                    kind: FrameKind::Array {
                        next_index: 0,
                        need_comma: false,
                    },
                });
            }
            _ => {
                let (s, e) = self.scan_scalar()?;
                self.alloc_node(NONE, NONE, NONE, NONE, s, e);
            }
        }

        while let Some(top) = stack.last_mut() {
            let parent_idx = top.node_idx;
            match &mut top.kind {
                FrameKind::Object { need_comma } => {
                    self.skip_ws();
                    match self.bytes.get(self.pos) {
                        Some(b'}') => {
                            self.pos += 1;
                            self.nodes[parent_idx].value_end = self.pos as u32;
                            stack.pop();
                            continue;
                        }
                        Some(b',') if *need_comma => {
                            self.pos += 1;
                            *need_comma = false;
                            self.skip_ws();
                        }
                        Some(_) if !*need_comma => {}
                        _ => return Err(self.error_here("expected ',' or '}'")),
                    }

                    let (ks, ke) = self.scan_string()?;
                    self.skip_ws();
                    if self.bytes.get(self.pos) != Some(&b':') {
                        return Err(self.error_here("expected ':'"));
                    }
                    self.pos += 1;
                    self.skip_ws();
                    *need_comma = true;

                    self.check_duplicate_key(parent_idx, ks, ke);

                    match self.bytes.get(self.pos) {
                        Some(b'{') => {
                            let vs = self.pos as u32;
                            self.pos += 1;
                            let idx = self.alloc_node(parent_idx as u32, NONE, ks, ke, vs, vs);
                            stack.push(Frame {
                                node_idx: idx,
                                kind: FrameKind::Object { need_comma: false },
                            });
                        }
                        Some(b'[') => {
                            let vs = self.pos as u32;
                            self.pos += 1;
                            let idx = self.alloc_node(parent_idx as u32, NONE, ks, ke, vs, vs);
                            stack.push(Frame {
                                node_idx: idx,
                                kind: FrameKind::Array {
                                    next_index: 0,
                                    need_comma: false,
                                },
                            });
                        }
                        _ => {
                            let (vs, ve) = self.scan_scalar()?;
                            self.alloc_node(parent_idx as u32, NONE, ks, ke, vs, ve);
                        }
                    }
                }
                FrameKind::Array {
                    next_index,
                    need_comma,
                } => {
                    self.skip_ws();
                    match self.bytes.get(self.pos) {
                        Some(b']') => {
                            self.pos += 1;
                            self.nodes[parent_idx].value_end = self.pos as u32;
                            stack.pop();
                            continue;
                        }
                        Some(b',') if *need_comma => {
                            self.pos += 1;
                            *need_comma = false;
                            self.skip_ws();
                        }
                        Some(_) if !*need_comma => {}
                        _ => return Err(self.error_here("expected ',' or ']'")),
                    }

                    let elem_idx = *next_index;
                    *next_index += 1;
                    *need_comma = true;

                    match self.bytes.get(self.pos) {
                        Some(b'{') => {
                            let vs = self.pos as u32;
                            self.pos += 1;
                            let idx =
                                self.alloc_node(parent_idx as u32, elem_idx, NONE, NONE, vs, vs);
                            stack.push(Frame {
                                node_idx: idx,
                                kind: FrameKind::Object { need_comma: false },
                            });
                        }
                        Some(b'[') => {
                            let vs = self.pos as u32;
                            self.pos += 1;
                            let idx =
                                self.alloc_node(parent_idx as u32, elem_idx, NONE, NONE, vs, vs);
                            stack.push(Frame {
                                node_idx: idx,
                                kind: FrameKind::Array {
                                    next_index: 0,
                                    need_comma: false,
                                },
                            });
                        }
                        _ => {
                            let (vs, ve) = self.scan_scalar()?;
                            self.alloc_node(parent_idx as u32, elem_idx, NONE, NONE, vs, ve);
                        }
                    }
                }
            }
        }

        self.skip_ws();
        if self.pos != self.bytes.len() {
            return Err(self.error_here("trailing characters"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_nested_spans_and_round_trips_path_at_byte() {
        let raw = "{\n  \"user\": {\n    \"id\": 42,\n    \"tags\": [\"a\", \"b\"]\n  }\n}";
        let index = SpanIndex::build(raw).expect("valid json");
        assert!(!index.has_duplicate_keys);

        let path = vec![
            PathSegment::Key("user".into()),
            PathSegment::Key("tags".into()),
            PathSegment::Index(1),
        ];
        let span = index.span_for_path(raw, &path).expect("span found");
        assert_eq!(
            &raw[span.value_start as usize..span.value_end as usize],
            "\"b\""
        );
        assert_eq!(
            index.path_at_byte(raw, span.value_start as usize + 1),
            Some(path)
        );
    }

    #[test]
    fn handles_utf8_bom_escapes_and_unicode_keys() {
        let raw = "\u{FEFF}{\"café\":\"naïve \\\"🚀\\\"\",\"emoji\\uD83D\\uDE00\":1}";
        let index = SpanIndex::build(raw).expect("valid json");

        let cafe_path = vec![PathSegment::Key("café".into())];
        let cafe_span = index.span_for_path(raw, &cafe_path).expect("cafe span");
        assert_eq!(
            &raw[cafe_span.value_start as usize..cafe_span.value_end as usize],
            "\"naïve \\\"🚀\\\"\""
        );
        let (line, col) = byte_offset_to_line_col(raw, cafe_span.value_start as usize);
        assert_eq!(line, 0);
        assert_eq!(
            line_col_to_byte_offset(raw, line, col),
            cafe_span.value_start as usize
        );

        let emoji_path = vec![PathSegment::Key("emoji😀".into())];
        let emoji_span = index
            .span_for_path(raw, &emoji_path)
            .expect("surrogate key span");
        assert_eq!(
            &raw[emoji_span.value_start as usize..emoji_span.value_end as usize],
            "1"
        );
    }

    #[test]
    fn resolves_duplicate_keys_to_last_active_value() {
        let raw = r#"{"a": 1, "b": 2, "a": 99}"#;
        let index = SpanIndex::build(raw).expect("valid json");
        assert!(index.has_duplicate_keys);

        let span = index
            .span_for_path(raw, &[PathSegment::Key("a".into())])
            .expect("active span");
        assert_eq!(
            &raw[span.value_start as usize..span.value_end as usize],
            "99"
        );
    }

    #[test]
    fn handles_deeply_nested_and_rejects_invalid_or_empty() {
        assert!(SpanIndex::build("").is_err());
        assert!(SpanIndex::build("{bad}").is_err());

        let mut deep = String::new();
        for _ in 0..150 {
            deep.push_str(r#"{"x":"#);
        }
        deep.push('7');
        for _ in 0..150 {
            deep.push('}');
        }
        let index = SpanIndex::build(&deep).expect("deep json scans iteratively");
        let path: Vec<PathSegment> =
            std::iter::repeat_n(PathSegment::Key("x".into()), 150).collect();
        let span = index.span_for_path(&deep, &path).expect("leaf span");
        assert_eq!(
            &deep[span.value_start as usize..span.value_end as usize],
            "7"
        );
        assert!(index.memory_bytes() > 0);
    }

    #[test]
    fn converts_multiline_utf8_byte_offsets_and_line_col() {
        let raw = "{\n  \"greeting\": \"héllo\"\n}";
        let pos = raw.find("héllo").unwrap();
        let (line, col) = byte_offset_to_line_col(raw, pos);
        assert_eq!(line, 1);
        assert_eq!(col, 15);
        assert_eq!(line_col_to_byte_offset(raw, line, col), pos);
    }
}
