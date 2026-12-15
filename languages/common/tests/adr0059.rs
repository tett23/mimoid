//! ADR 0059: deep syntax trees and non-UTF-8 sources in language frontends.

use mimoid::json::parse_json;
use mimoid_lang_common::cli::{SourceEncoding, SourceText, latin1_warning};
use mimoid_lang_common::peghs::{CstNode, read_cst_json};
use std::path::Path;

/// A libpeghs-shaped CST JSON whose rule nodes nest `depth` levels, with a trivia token
/// and a `Num` token at the bottom.
fn nested_cst_json(depth: usize) -> String {
    let range = r#""range":{"start":{"offset":0,"line":1,"column":1},"end":{"offset":1,"line":1,"column":2}}"#;
    let mut out = String::from(r#"{"cst":"#);
    for _ in 0..depth {
        out.push_str(&format!(
            r#"{{"type":"rule","kind":"E","label":null,{range},"children":["#
        ));
    }
    out.push_str(&format!(
        r#"{{"type":"token","kind":"Ws","label":null,{range},"text":" "}},{{"type":"token","kind":"Num","label":"n",{range},"text":"7"}}"#
    ));
    for _ in 0..depth {
        out.push_str("]}");
    }
    out.push_str(r#","ast":null,"errors":[]}"#);
    out
}

fn depth_of(node: &CstNode) -> usize {
    let mut depth = 0;
    let mut cur = node;
    while let Some(next) = cur.children.iter().find(|c| !c.is_token) {
        depth += 1;
        cur = next;
    }
    depth + 1
}

#[test]
fn adr0059_i1_cst_deeper_than_512_levels_is_read() {
    let json = nested_cst_json(600);
    assert!(
        parse_json(&json).is_err(),
        "the ADR 0026 reader keeps its limit"
    );
    let out = read_cst_json(&json, &["Ws"]).expect("read deep CST JSON");
    let cst = out.cst.expect("cst present");
    assert_eq!(depth_of(&cst), 600);
    assert_eq!(cst.collect_text(), "7");
    assert_eq!(cst.kind, "E");
    assert_eq!(cst.span.end.column, 2);
    assert!(out.errors.is_empty());
}

#[test]
fn adr0059_i2_reading_and_dropping_10000_levels_fit_a_small_stack() {
    let json = nested_cst_json(10_000);
    let handle = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            let cst = read_cst_json(&json, &["Ws"])
                .expect("read")
                .cst
                .expect("cst");
            let tokens = {
                let mut n = 0;
                let mut cur = &cst;
                while let Some(next) = cur.children.first() {
                    n += 1;
                    cur = next;
                }
                n
            };
            drop(cst);
            tokens
        })
        .expect("spawn");
    assert_eq!(handle.join().expect("no stack overflow"), 10_000);
}

#[test]
fn adr0059_i1_json_of_another_shape_is_an_error() {
    for bad in [
        r#"[1,2]"#,
        r#"{"cst":{"kind":"E"},"errors":[]}"#,
        r#"{"cst":{"type":"rule","kind":"E","children":[1]},"errors":[]}"#,
        r#"{"cst":null,"errors":[],"extra":1}"#,
        r#"{"cst":{"type":"rule","unknown":true},"errors":[]}"#,
        r#"{"cst":{"type":"rule","kind":"E","children":[]},"errors":[]"#,
    ] {
        assert!(read_cst_json(bad, &[]).is_err(), "must reject {bad}");
    }
}

#[test]
fn adr0059_i1_errors_are_kept() {
    let json = r#"{"cst":null,"ast":null,"errors":[{"rendered":"1:1: expected x","label":null}]}"#;
    let out = read_cst_json(json, &[]).expect("read");
    assert!(out.cst.is_none());
    assert_eq!(out.errors.len(), 1);
}

#[test]
fn adr0059_i4_valid_utf8_source_is_read_as_utf8() {
    let src = SourceText::from_bytes("a.ml", "let s = \"é\"\n".as_bytes().to_vec());
    assert_eq!(src.encoding, SourceEncoding::Utf8);
    assert_eq!(src.text, "let s = \"é\"\n");
    assert_eq!(src.path, Path::new("a.ml"));
}

#[test]
fn adr0059_i5_invalid_utf8_source_is_read_as_latin1() {
    let src = SourceText::from_bytes("b.ml", b"a\xe9\x97\n".to_vec());
    assert_eq!(src.encoding, SourceEncoding::Latin1);
    assert_eq!(src.text, "a\u{e9}\u{97}\n");
    assert_eq!(src.text.chars().count(), 4, "one byte is one character");
    assert_eq!(
        latin1_warning(Path::new("b.ml")),
        "b.ml: warning: decoded as Latin-1"
    );
}

#[test]
fn adr0059_i7_parse_json_still_rejects_513_levels() {
    let json = format!("{}{}", "[".repeat(513), "]".repeat(513));
    assert!(parse_json(&json).is_err());
    let ok = format!("{}{}", "[".repeat(512), "]".repeat(512));
    assert!(parse_json(&ok).is_ok());
}
