use mimoid_lang_common::peghs::{CstNode, Pos, Span, unsupported_declaration};

#[test]
fn adr0051_unsupported_declaration_message_uses_span_start_and_kind() {
    let node = CstNode {
        is_token: false,
        kind: "ClassDef".to_owned(),
        label: None,
        text: String::new(),
        span: Span {
            start: Pos {
                offset: 6,
                line: 1,
                column: 7,
            },
            end: Pos {
                offset: 40,
                line: 2,
                column: 29,
            },
        },
        children: Vec::new(),
    };
    assert_eq!(
        unsupported_declaration(&node),
        "1:7: unsupported declaration `ClassDef`"
    );
}

#[test]
fn adr0051_cli_prefixes_compile_errors_with_the_source_path() {
    use mimoid_lang_common::cli::with_source_path;
    use std::path::Path;
    assert_eq!(
        with_source_path(
            Path::new("C.scala"),
            "1:7: unsupported declaration `ClassDef`"
        ),
        "C.scala:1:7: unsupported declaration `ClassDef`"
    );
    assert_eq!(
        with_source_path(Path::new("C.scala"), "syntax error (rc=1): x"),
        "C.scala: syntax error (rc=1): x"
    );
}
