use std::time::Instant;

use jsonlens_core::tree::{resolve_value, PathSegment};
use jsonlens_core::{evaluate_query, format_minified, format_pretty, parse_json_with_stats};

fn build_large_fixture(item_count: usize) -> String {
    let mut out = String::with_capacity(item_count * 120 + 64);
    out.push_str(r#"{"meta":{"source":"bench","version":1},"items":["#);
    for i in 0..item_count {
        if i > 0 {
            out.push(',');
        }
        let active = if i % 3 == 0 { "true" } else { "false" };
        out.push_str(&format!(
            r#"{{"id":{i},"name":"item_{i}","price":{}.5,"active":{active},"tags":["a","b"]}}"#,
            i % 100
        ));
    }
    out.push_str("]}");
    out
}

fn build_deep_fixture(depth: usize) -> String {
    let mut out = String::new();
    for _ in 0..depth {
        out.push_str(r#"{"nested":"#);
    }
    out.push_str(r#"{"leaf":"bottom"}"#);
    for _ in 0..depth {
        out.push('}');
    }
    out
}

#[test]
fn handles_multi_megabyte_json_fixture() {
    let raw = build_large_fixture(25_000);
    assert!(raw.len() > 1_500_000, "fixture should exceed 1.5 MB");

    let (doc, stats) = parse_json_with_stats(&raw).expect("large fixture should parse");
    assert_eq!(stats.byte_len, raw.len());
    assert!(stats.node_count > 150_000);
    assert!(stats.key_count > 125_000);

    let q_start = Instant::now();
    let active = evaluate_query(&doc, "$.items[?@.active == true].id").expect("query ok");
    let q_elapsed = q_start.elapsed();
    let expected_active = 25_000_usize.div_ceil(3);
    assert_eq!(active.match_count, expected_active);
    println!(
        "large fixture: {} bytes, {} nodes, {} keys, parse={:?}, filter_query={:?}",
        stats.byte_len, stats.node_count, stats.key_count, stats.parse_duration, q_elapsed
    );

    let pretty = format_pretty(&raw).expect("pretty format ok");
    assert!(pretty.len() > raw.len());
    let minified = format_minified(&pretty).expect("minify ok");
    assert_eq!(minified.len(), raw.len());
}

#[test]
fn handles_deeply_nested_json_fixture() {
    // Kept safely below serde_json's default recursion limit of 128.
    let depth = 100;
    let raw = build_deep_fixture(depth);

    let (doc, stats) = parse_json_with_stats(&raw).expect("deep fixture should parse");
    assert_eq!(stats.node_count, depth + 2);
    assert_eq!(stats.key_count, depth + 1);

    let segments: Vec<PathSegment> = std::iter::repeat_n(PathSegment::Key("nested".into()), depth)
        .chain(std::iter::once(PathSegment::Key("leaf".into())))
        .collect();
    let leaf = resolve_value(&doc, &segments).expect("deep path should resolve");
    assert_eq!(leaf.as_str(), Some("bottom"));

    let scanned = evaluate_query(&doc, "$..leaf").expect("deep scan ok");
    assert_eq!(scanned.match_count, 1);
    assert_eq!(scanned.value, serde_json::json!(["bottom"]));
}
