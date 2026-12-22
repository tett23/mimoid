use mimoid_hs::types::{Scheme, Ty, fun, tcon};
use mimoid_hs::{
    HASKELL_GRAMMAR, HaskellCompileOptions, HaskellExternalSymbol, HaskellSubsetPolicy,
    compile_program_with_parser_and_options,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::peghs::{CstNode, decode_cbor_cst, read_cst_cbor};

fn hs_src(name: &str, code: &str) -> SourceText {
    SourceText::utf8(name, code)
}

// ---------------------------------------------------------------------------
// Minimal RFC 8949 CBOR encoder for test fixtures
// ---------------------------------------------------------------------------

fn push_cbor_head(out: &mut Vec<u8>, major: u8, n: u64) {
    let m = major << 5;
    if n < 24 {
        out.push(m | (n as u8));
    } else if n <= 0xff {
        out.push(m | 24);
        out.push(n as u8);
    } else if n <= 0xffff {
        out.push(m | 25);
        out.extend_from_slice(&(n as u16).to_be_bytes());
    } else if n <= 0xffff_ffff {
        out.push(m | 26);
        out.extend_from_slice(&(n as u32).to_be_bytes());
    } else {
        out.push(m | 27);
        out.extend_from_slice(&n.to_be_bytes());
    }
}

fn push_cbor_uint(out: &mut Vec<u8>, n: u64) {
    push_cbor_head(out, 0, n);
}

fn push_cbor_str(out: &mut Vec<u8>, s: &str) {
    push_cbor_head(out, 3, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn push_cbor_opt_str(out: &mut Vec<u8>, s: Option<&str>) {
    match s {
        Some(v) => push_cbor_str(out, v),
        None => out.push(0xf6),
    }
}

fn push_cbor_range(out: &mut Vec<u8>, start_off: usize, end_off: usize) {
    push_cbor_head(out, 5, 2);
    push_cbor_str(out, "start");
    push_cbor_head(out, 5, 3);
    push_cbor_str(out, "offset");
    push_cbor_uint(out, start_off as u64);
    push_cbor_str(out, "line");
    push_cbor_uint(out, 1);
    push_cbor_str(out, "column");
    push_cbor_uint(out, start_off as u64 + 1);
    push_cbor_str(out, "end");
    push_cbor_head(out, 5, 3);
    push_cbor_str(out, "offset");
    push_cbor_uint(out, end_off as u64);
    push_cbor_str(out, "line");
    push_cbor_uint(out, 1);
    push_cbor_str(out, "column");
    push_cbor_uint(out, end_off as u64 + 1);
}

enum FixtureNode<'a> {
    Rule {
        kind: &'a str,
        label: Option<&'a str>,
        start: usize,
        end: usize,
        children: Vec<FixtureNode<'a>>,
    },
    Tok {
        kind: &'a str,
        label: Option<&'a str>,
        start: usize,
        end: usize,
        text: &'a str,
    },
}

fn rule<'a>(kind: &'a str, children: Vec<FixtureNode<'a>>) -> FixtureNode<'a> {
    FixtureNode::Rule {
        kind,
        label: None,
        start: 0,
        end: 1,
        children,
    }
}

fn rule_span<'a>(
    kind: &'a str,
    start: usize,
    end: usize,
    children: Vec<FixtureNode<'a>>,
) -> FixtureNode<'a> {
    FixtureNode::Rule {
        kind,
        label: None,
        start,
        end,
        children,
    }
}

fn tok<'a>(kind: &'a str, text: &'a str) -> FixtureNode<'a> {
    FixtureNode::Tok {
        kind,
        label: None,
        start: 0,
        end: text.len(),
        text,
    }
}

fn push_fixture_node(out: &mut Vec<u8>, node: &FixtureNode<'_>) {
    match node {
        FixtureNode::Rule {
            kind,
            label,
            start,
            end,
            children,
        } => {
            push_cbor_head(out, 5, 5);
            push_cbor_str(out, "type");
            push_cbor_str(out, "rule");
            push_cbor_str(out, "kind");
            push_cbor_str(out, kind);
            push_cbor_str(out, "label");
            push_cbor_opt_str(out, *label);
            push_cbor_str(out, "range");
            push_cbor_range(out, *start, *end);
            push_cbor_str(out, "children");
            push_cbor_head(out, 4, children.len() as u64);
            for ch in children {
                push_fixture_node(out, ch);
            }
        }
        FixtureNode::Tok {
            kind,
            label,
            start,
            end,
            text,
        } => {
            push_cbor_head(out, 5, 5);
            push_cbor_str(out, "type");
            push_cbor_str(out, "token");
            push_cbor_str(out, "kind");
            push_cbor_str(out, kind);
            push_cbor_str(out, "label");
            push_cbor_opt_str(out, *label);
            push_cbor_str(out, "range");
            push_cbor_range(out, *start, *end);
            push_cbor_str(out, "text");
            push_cbor_str(out, text);
        }
    }
}

fn assign_spans(node: &mut FixtureNode<'_>, cursor: &mut usize) {
    match node {
        FixtureNode::Tok {
            start, end, text, ..
        } => {
            *start = *cursor;
            *cursor += text.len().max(1);
            *end = *cursor;
        }
        FixtureNode::Rule {
            start,
            end,
            children,
            ..
        } => {
            *start = *cursor;
            for ch in children {
                assign_spans(ch, cursor);
            }
            if *cursor == *start {
                *cursor += 1;
            }
            *end = *cursor;
        }
    }
}

fn encode_cst_doc(mut cst: Option<FixtureNode<'_>>, errors: &[&str]) -> Vec<u8> {
    if let Some(ref mut root) = cst {
        let mut cursor = 0;
        assign_spans(root, &mut cursor);
    }
    let mut out = Vec::new();
    push_cbor_head(&mut out, 5, 3);
    push_cbor_str(&mut out, "cst");
    match cst.as_ref() {
        Some(n) => push_fixture_node(&mut out, n),
        None => out.push(0xf6),
    }
    push_cbor_str(&mut out, "ast");
    out.push(0xf6);
    push_cbor_str(&mut out, "errors");
    push_cbor_head(&mut out, 4, errors.len() as u64);
    for msg in errors {
        push_cbor_head(&mut out, 5, 2);
        push_cbor_str(&mut out, "rendered");
        push_cbor_str(&mut out, msg);
        push_cbor_str(&mut out, "label");
        out.push(0xf6);
    }
    out
}

fn hs_var_id<'a>(name: &'a str) -> FixtureNode<'a> {
    rule("VarId", vec![tok("IdentTok", name)])
}

fn hs_qvar_id<'a>(name: &'a str) -> FixtureNode<'a> {
    rule("QVarId", vec![hs_var_id(name)])
}

fn hs_con_id<'a>(name: &'a str) -> FixtureNode<'a> {
    rule("ConId", vec![tok("IdentTok", name)])
}

fn hs_qcon_id<'a>(name: &'a str) -> FixtureNode<'a> {
    rule("QConId", vec![hs_con_id(name)])
}

fn hs_mod_id<'a>(name: &'a str) -> FixtureNode<'a> {
    rule("ModId", vec![hs_qcon_id(name)])
}

fn hs_simple_var<'a>(name: &'a str) -> FixtureNode<'a> {
    rule("SimpleExpr", vec![rule("QName", vec![hs_qvar_id(name)])])
}

fn hs_app_var<'a>(name: &'a str) -> FixtureNode<'a> {
    rule("AppExpr", vec![hs_simple_var(name)])
}

fn hs_expr_var<'a>(name: &'a str) -> FixtureNode<'a> {
    rule(
        "Expr",
        vec![rule(
            "OpExpr",
            vec![rule("NegTerm", vec![hs_app_var(name)])],
        )],
    )
}

fn hs_expr_call<'a>(func: &'a str, arg: &'a str) -> FixtureNode<'a> {
    rule(
        "Expr",
        vec![rule(
            "OpExpr",
            vec![rule(
                "NegTerm",
                vec![rule(
                    "AppExpr",
                    vec![hs_simple_var(func), hs_simple_var(arg)],
                )],
            )],
        )],
    )
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn adr0119_i2_decode_cbor_cst_strips_trivia_and_rejects_errors() {
    let tree = rule(
        "Module",
        vec![
            tok("Ws", "  "),
            tok("Comment", "-- header\n"),
            FixtureNode::Rule {
                kind: "ModId",
                label: Some("mod"),
                start: 2,
                end: 6,
                children: vec![FixtureNode::Tok {
                    kind: "IdentTok",
                    label: Some("id"),
                    start: 2,
                    end: 6,
                    text: "Main",
                }],
            },
        ],
    );
    let cbor = encode_cst_doc(Some(tree), &[]);
    let cst = decode_cbor_cst(&cbor, mimoid_hs::lower::HASKELL_TRIVIA)
        .expect("valid CBOR CST should decode");
    assert_eq!(cst.kind, "Module");
    assert_eq!(cst.children.len(), 1);
    assert_eq!(cst.children[0].kind, "ModId");
    assert_eq!(cst.children[0].label.as_deref(), Some("mod"));
    assert_eq!(cst.children[0].span.start.offset, 12);
    assert_eq!(cst.children[0].span.end.offset, 16);
    assert_eq!(cst.collect_text(), "Main");

    // Non-empty syntax errors are rejected by decode_cbor_cst but retained by read_cst_cbor.
    let err_doc = encode_cst_doc(None, &["1:1: expected module"]);
    let raw = read_cst_cbor(&err_doc, &[]).expect("read_cst_cbor keeps errors");
    assert!(raw.cst.is_none());
    assert_eq!(raw.errors.len(), 1);
    let err = decode_cbor_cst(&err_doc, &[]).expect_err("non-empty errors must fail");
    assert!(err.contains("syntax error"), "unexpected error: {err}");

    // Null cst with empty errors is rejected.
    let null_cst = encode_cst_doc(None, &[]);
    let err_null = decode_cbor_cst(&null_cst, &[]).expect_err("null cst must fail");
    assert!(
        err_null.contains("missing 'cst'"),
        "unexpected error: {err_null}"
    );

    // Trailing bytes, non-map root, and truncated CBOR are rejected.
    let mut trailing = cbor.clone();
    trailing.push(0x00);
    assert!(decode_cbor_cst(&trailing, &[]).is_err());
    assert!(decode_cbor_cst(&[0x82, 0x01, 0x02], &[]).is_err());
    assert!(decode_cbor_cst(&cbor[..cbor.len() - 1], &[]).is_err());
    assert!(decode_cbor_cst(&[], &[]).is_err());
}

#[test]
fn adr0119_i3_decode_cbor_cst_handles_deep_nesting_without_stack_overflow() {
    let depth = 1_500usize;
    let mut cbor = Vec::new();
    push_cbor_head(&mut cbor, 5, 3);
    push_cbor_str(&mut cbor, "cst");
    for _ in 0..depth {
        push_cbor_head(&mut cbor, 5, 5);
        push_cbor_str(&mut cbor, "type");
        push_cbor_str(&mut cbor, "rule");
        push_cbor_str(&mut cbor, "kind");
        push_cbor_str(&mut cbor, "E");
        push_cbor_str(&mut cbor, "label");
        cbor.push(0xf6);
        push_cbor_str(&mut cbor, "range");
        push_cbor_range(&mut cbor, 0, 1);
        push_cbor_str(&mut cbor, "children");
        push_cbor_head(&mut cbor, 4, 2);
        // Trivia child
        push_cbor_head(&mut cbor, 5, 5);
        push_cbor_str(&mut cbor, "type");
        push_cbor_str(&mut cbor, "token");
        push_cbor_str(&mut cbor, "kind");
        push_cbor_str(&mut cbor, "Ws");
        push_cbor_str(&mut cbor, "label");
        cbor.push(0xf6);
        push_cbor_str(&mut cbor, "range");
        push_cbor_range(&mut cbor, 0, 1);
        push_cbor_str(&mut cbor, "text");
        push_cbor_str(&mut cbor, " ");
    }
    // Deepest leaf token
    push_cbor_head(&mut cbor, 5, 5);
    push_cbor_str(&mut cbor, "type");
    push_cbor_str(&mut cbor, "token");
    push_cbor_str(&mut cbor, "kind");
    push_cbor_str(&mut cbor, "Num");
    push_cbor_str(&mut cbor, "label");
    push_cbor_str(&mut cbor, "n");
    push_cbor_str(&mut cbor, "range");
    push_cbor_range(&mut cbor, 0, 1);
    push_cbor_str(&mut cbor, "text");
    push_cbor_str(&mut cbor, "7");
    push_cbor_str(&mut cbor, "ast");
    cbor.push(0xf6);
    push_cbor_str(&mut cbor, "errors");
    push_cbor_head(&mut cbor, 4, 0);

    let handle = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            let cst = decode_cbor_cst(&cbor, &["Ws"]).expect("decode deep CBOR CST");
            let mut count = 0usize;
            let mut cur: &CstNode = &cst;
            while let Some(next) = cur.children.first() {
                count += 1;
                cur = next;
            }
            let txt = cst.collect_text();
            drop(cst);
            (count, txt)
        })
        .expect("spawn small-stack thread");

    let (count, txt) = handle.join().expect("no stack overflow");
    assert_eq!(count, depth);
    assert_eq!(txt, "7");
}

#[test]
fn adr0119_i1_i4_compile_program_with_parser_and_options_without_peghs() {
    let mock_parser = |grammar: &str, src: &str| -> Result<Vec<u8>, String> {
        assert_eq!(grammar, HASKELL_GRAMMAR);
        if src.contains("module Prelude where") {
            let int_decl = rule("TopDecl", vec![rule("DataDecl", vec![hs_con_id("Int")])]);
            let cst = rule(
                "Module",
                vec![hs_mod_id("Prelude"), rule("Block", vec![int_decl])],
            );
            return Ok(encode_cst_doc(Some(cst), &[]));
        }
        if src.contains("module PolyMod") {
            let export_list = rule(
                "ExportList",
                vec![rule(
                    "ExportItem",
                    vec![rule("QName", vec![hs_qvar_id("idPoly")])],
                )],
            );
            let sig = rule_span(
                "TopDecl",
                10,
                25,
                vec![rule(
                    "TypeSig",
                    vec![
                        rule("VarName", vec![hs_var_id("idPoly")]),
                        rule(
                            "TypeExpr",
                            vec![
                                rule("TypeApp", vec![rule("TypeAtom", vec![hs_var_id("a")])]),
                                rule("Sym", vec![tok("SymTok", "->")]),
                                rule("TypeApp", vec![rule("TypeAtom", vec![hs_var_id("a")])]),
                            ],
                        ),
                    ],
                )],
            );
            let bind = rule_span(
                "TopDecl",
                26,
                40,
                vec![rule(
                    "FunBind",
                    vec![rule(
                        "FunBindAt",
                        vec![
                            rule(
                                "LhsExpr",
                                vec![rule(
                                    "AppExpr",
                                    vec![hs_simple_var("idPoly"), hs_simple_var("x")],
                                )],
                            ),
                            rule("FunRhs", vec![hs_expr_var("x")]),
                        ],
                    )],
                )],
            );
            let cst = rule(
                "Module",
                vec![
                    hs_mod_id("PolyMod"),
                    export_list,
                    rule("Block", vec![sig, bind]),
                ],
            );
            return Ok(encode_cst_doc(Some(cst), &[]));
        }
        if src.contains("module HsCaller") {
            let export_list = rule(
                "ExportList",
                vec![rule(
                    "ExportItem",
                    vec![rule("QName", vec![hs_qvar_id("hsWrap")])],
                )],
            );
            let imp = rule_span(
                "TopDecl",
                1,
                25,
                vec![rule(
                    "ImportDecl",
                    vec![
                        hs_mod_id("EmetHost"),
                        rule(
                            "ImportSpec",
                            vec![rule(
                                "ImportItem",
                                vec![rule("Name", vec![hs_qvar_id("emetInc")])],
                            )],
                        ),
                    ],
                )],
            );
            let sig = rule_span(
                "TopDecl",
                26,
                50,
                vec![rule(
                    "TypeSig",
                    vec![
                        rule("VarName", vec![hs_var_id("hsWrap")]),
                        rule(
                            "TypeExpr",
                            vec![
                                rule("TypeApp", vec![rule("TypeAtom", vec![hs_qcon_id("Int")])]),
                                rule("Sym", vec![tok("SymTok", "->")]),
                                rule("TypeApp", vec![rule("TypeAtom", vec![hs_qcon_id("Int")])]),
                            ],
                        ),
                    ],
                )],
            );
            let bind = rule_span(
                "TopDecl",
                51,
                80,
                vec![rule(
                    "FunBind",
                    vec![rule(
                        "FunBindAt",
                        vec![
                            rule(
                                "LhsExpr",
                                vec![rule(
                                    "AppExpr",
                                    vec![hs_simple_var("hsWrap"), hs_simple_var("x")],
                                )],
                            ),
                            rule("FunRhs", vec![hs_expr_call("emetInc", "x")]),
                        ],
                    )],
                )],
            );
            let cst = rule(
                "Module",
                vec![
                    hs_mod_id("HsCaller"),
                    export_list,
                    rule("Block", vec![imp, sig, bind]),
                ],
            );
            return Ok(encode_cst_doc(Some(cst), &[]));
        }
        Err(format!("unexpected source in mock parser: {src}"))
    };

    let opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        external_symbols: Vec::new(),
        ..HaskellCompileOptions::default()
    };
    let poly_src = hs_src(
        "PolyMod.hs",
        "module PolyMod (idPoly) where\nidPoly :: a -> a\nidPoly x = x\n",
    );
    let out = compile_program_with_parser_and_options(&[poly_src], &opts, &mock_parser)
        .expect("external CBOR parser hook should compile PolyMod without libpeghs");
    assert_eq!(out.interface.module_name, "PolyMod");
    let id_sig = out
        .interface
        .exports
        .iter()
        .find(|e| e.name == "idPoly")
        .expect("idPoly should be exported");
    assert_eq!(id_sig.arity, 1);
    assert_eq!(id_sig.scheme.ngen, 1);
    assert_eq!(id_sig.scheme.ty, fun(Ty::Gen(0), Ty::Gen(0)));
    assert!(!out.core.funcs.is_empty());

    // StrictHaskell2010 rejects LANGUAGE pragmas even with an external parser hook.
    let bad_src = hs_src(
        "RankN.hs",
        "{-# LANGUAGE RankNTypes #-}\nmodule RankN where\nf x = x\n",
    );
    let err = compile_program_with_parser_and_options(&[bad_src], &opts, &mock_parser)
        .expect_err("StrictHaskell2010 must reject pragmas");
    assert!(err.contains("StrictHaskell2010"), "unexpected err: {err}");

    // External symbol injection works identically through the parser hook.
    let caller_src = hs_src(
        "HsCaller.hs",
        "module HsCaller (hsWrap) where\nimport EmetHost (emetInc)\nhsWrap :: Int -> Int\nhsWrap x = emetInc x\n",
    );
    let caller_opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        external_symbols: vec![HaskellExternalSymbol {
            module_name: "EmetHost".to_owned(),
            name: "emetInc".to_owned(),
            core_symbol: "emet_inc".to_owned(),
            scheme: Scheme::mono(fun(tcon("Int"), tcon("Int"))),
        }],
        ..HaskellCompileOptions::default()
    };
    let caller_out =
        compile_program_with_parser_and_options(&[caller_src], &caller_opts, &mock_parser)
            .expect("external symbol injection should work via parser hook");
    assert!(
        caller_out
            .core
            .funcs
            .iter()
            .any(|f| format!("{:?}", f.body).contains("emet_inc")),
        "lowered core should reference emet_inc"
    );

    #[cfg(not(feature = "peghs"))]
    {
        let err = mimoid_hs::compile_program_with_options(
            &[hs_src("Main.hs", "main = ()")],
            &HaskellCompileOptions::default(),
        )
        .expect_err(
            "compile_program_with_options must fail cleanly when peghs feature is disabled",
        );
        assert!(err.contains("peghs"), "unexpected err: {err}");
    }
}

#[cfg(feature = "peghs")]
#[test]
fn adr0119_i4_cbor_parser_matches_compile_program_with_options() {
    use mimoid_hs::compile_program_with_options;
    use mimoid_hs::types::funs;
    use mimoid_lang_common::peghs::PeghsGrammar;
    use std::sync::OnceLock;

    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    let parser = |grammar_src: &str, source: &str| -> Result<Vec<u8>, String> {
        let g = if let Some(g) = GRAMMAR.get() {
            g
        } else {
            let loaded = PeghsGrammar::load(grammar_src, None)?;
            let _ = GRAMMAR.set(loaded);
            GRAMMAR
                .get()
                .ok_or_else(|| "failed to cache PeghsGrammar".to_owned())?
        };
        let (rc, bytes) = g.parse_raw_cbor_cst_bytes(source.as_bytes())?;
        if rc != 0 {
            return Err(format!("libpeghs parse failed with rc={rc}"));
        }
        Ok(bytes)
    };

    let poly_src = hs_src(
        "PolyMod.hs",
        r#"module PolyMod (idPoly, Box(..), unbox) where

data Box a = Box a

idPoly :: a -> a
idPoly x = x

unbox :: Box a -> a
unbox (Box x) = x
"#,
    );
    let opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        external_symbols: Vec::new(),
        ..HaskellCompileOptions::default()
    };
    let expected = compile_program_with_options(std::slice::from_ref(&poly_src), &opts)
        .expect("compile_program_with_options should succeed");
    let actual = compile_program_with_parser_and_options(&[poly_src], &opts, &parser)
        .expect("compile_program_with_parser_and_options should succeed");
    assert_eq!(actual, expected);

    let caller_src = hs_src(
        "HsCaller.hs",
        r#"module HsCaller (hsDoubleAdd) where
import EmetHost (emetAdd)

hsDoubleAdd :: Int -> Int -> Int
hsDoubleAdd x y = emetAdd x y + emetAdd x y
"#,
    );
    let caller_opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        external_symbols: vec![HaskellExternalSymbol {
            module_name: "EmetHost".to_owned(),
            name: "emetAdd".to_owned(),
            core_symbol: "emet_add".to_owned(),
            scheme: Scheme::mono(funs(vec![tcon("Int"), tcon("Int")], tcon("Int"))),
        }],
        ..HaskellCompileOptions::default()
    };
    let expected_caller =
        compile_program_with_options(std::slice::from_ref(&caller_src), &caller_opts)
            .expect("compile_program_with_options should succeed");
    let actual_caller =
        compile_program_with_parser_and_options(&[caller_src], &caller_opts, &parser)
            .expect("compile_program_with_parser_and_options should succeed");
    assert_eq!(actual_caller, expected_caller);
}
