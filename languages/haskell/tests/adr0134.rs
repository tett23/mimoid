use std::cell::RefCell;
use std::rc::Rc;

use mimoid_hs::derive::derived_instances_with;
use mimoid_hs::{
    HASKELL_GRAMMAR, HaskellCompileOptions, HaskellSubsetPolicy,
    compile_program_with_parser_and_options,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::peghs::decode_cbor_cst;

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

fn hs_con_id<'a>(name: &'a str) -> FixtureNode<'a> {
    rule("ConId", vec![tok("IdentTok", name)])
}

fn hs_qcon_id<'a>(name: &'a str) -> FixtureNode<'a> {
    rule("QConId", vec![hs_con_id(name)])
}

fn hs_mod_id<'a>(name: &'a str) -> FixtureNode<'a> {
    rule("ModId", vec![hs_qcon_id(name)])
}

fn hs_export_con<'a>(name: &'a str) -> FixtureNode<'a> {
    rule("ExportItem", vec![rule("QName", vec![hs_qcon_id(name)])])
}

fn hs_export_var<'a>(name: &'a str) -> FixtureNode<'a> {
    rule(
        "ExportItem",
        vec![rule("QName", vec![rule("QVarId", vec![hs_var_id(name)])])],
    )
}

fn hs_class_decl<'a>(name: &'a str) -> FixtureNode<'a> {
    let param = rule("TyParam", vec![hs_var_id("a")]);
    let body = rule("ClassBody", vec![hs_con_id(name), param]);
    rule("TopDecl", vec![rule("ClassDecl", vec![body])])
}

/// The tree of `instance (MimoidDerive.Eq a) => MimoidDerive.Eq (Down a) where`, which has no
/// methods: only the types of the module matter here.
fn hs_eq_down_cbor() -> Vec<u8> {
    let atom = |child| rule("TypeAtom", vec![child]);
    let paren = |kind, app| {
        let open = rule("LParen", vec![tok("Sym", "(")]);
        let close = rule("RParen", vec![tok("Sym", ")")]);
        let ty = rule("TypeExpr", vec![rule("TypeApp", app)]);
        rule(kind, vec![open, ty, close])
    };
    let eq = || hs_qcon_id("MimoidDerive.Eq");
    let context = paren("Context", vec![atom(eq()), atom(hs_var_id("a"))]);
    let down = paren(
        "TypeAtom",
        vec![atom(hs_qcon_id("Down")), atom(hs_var_id("a"))],
    );
    let body = rule("InstBody", vec![context, eq(), down]);
    let decl = rule("TopDecl", vec![rule("InstanceDecl", vec![body])]);
    let cst = rule("Module", vec![rule("Block", vec![decl])]);
    encode_cst_doc(Some(cst), &[])
}

fn hs_prelude_cbor() -> Vec<u8> {
    let int_decl = rule("TopDecl", vec![rule("DataDecl", vec![hs_con_id("Int")])]);
    let char_decl = rule("TopDecl", vec![rule("DataDecl", vec![hs_con_id("Char")])]);
    let mut decls = vec![int_decl, char_decl];
    decls.extend(["Eq", "Ord", "Show", "Enum", "Bounded"].map(hs_class_decl));
    let cst = rule("Module", vec![hs_mod_id("Prelude"), rule("Block", decls)]);
    encode_cst_doc(Some(cst), &[])
}

fn hs_empty_block_module_cbor() -> Vec<u8> {
    let cst = rule("Module", vec![rule("Block", vec![])]);
    encode_cst_doc(Some(cst), &[])
}

#[test]
fn adr0134_i1_compile_user_deriving_with_parser_without_peghs() {
    let seen = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen_parser = Rc::clone(&seen);
    let mock_parser = move |grammar: &str, src: &str| -> Result<Vec<u8>, String> {
        assert_eq!(grammar, HASKELL_GRAMMAR);
        seen_parser.borrow_mut().push(src.to_owned());
        if src.contains("module Prelude where") {
            return Ok(hs_prelude_cbor());
        }
        if src.contains("module UserDerive") {
            let data_decl = rule(
                "TopDecl",
                vec![rule(
                    "DataDecl",
                    vec![
                        hs_con_id("P"),
                        rule(
                            "ConDef",
                            vec![
                                hs_con_id("P"),
                                rule("ArgType", vec![rule("TypeAtom", vec![hs_qcon_id("Int")])]),
                            ],
                        ),
                        rule("Deriving", vec![hs_qcon_id("Eq"), hs_qcon_id("Show")]),
                    ],
                )],
            );
            let cst = rule(
                "Module",
                vec![
                    hs_mod_id("UserDerive"),
                    rule("ExportList", vec![hs_export_con("P")]),
                    rule("Block", vec![data_decl]),
                ],
            );
            return Ok(encode_cst_doc(Some(cst), &[]));
        }
        if src.contains("instance MimoidDerive.Eq P where")
            && src.contains("instance MimoidDerive.Show P where")
        {
            return Ok(hs_empty_block_module_cbor());
        }
        Err(format!("unexpected source in mock parser: {src}"))
    };

    let opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        external_symbols: Vec::new(),
        ..HaskellCompileOptions::default()
    };
    let user_src = hs_src(
        "UserDerive.hs",
        "module UserDerive (P) where\ndata P = P Int deriving (Eq, Show)\n",
    );
    let out = compile_program_with_parser_and_options(&[user_src], &opts, &mock_parser)
        .expect("compile_program_with_parser_and_options should compile user deriving");
    assert_eq!(out.interface.module_name, "UserDerive");
    assert!(
        out.interface.data_types.iter().any(|d| d.name == "P"),
        "compiled interface must contain P"
    );

    let calls = seen.borrow();
    assert!(
        calls
            .iter()
            .any(|s| s.contains("instance MimoidDerive.Eq P where")
                && s.contains("instance MimoidDerive.Show P where")),
        "external parser must be called for generated deriving instances: {calls:?}"
    );
}

#[test]
fn adr0134_i1_compile_data_char_general_category_with_parser_without_peghs() {
    let seen = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen_parser = Rc::clone(&seen);
    let mock_parser = move |grammar: &str, src: &str| -> Result<Vec<u8>, String> {
        assert_eq!(grammar, HASKELL_GRAMMAR);
        seen_parser.borrow_mut().push(src.to_owned());
        if src.contains("module Prelude where") {
            return Ok(hs_prelude_cbor());
        }
        if src.contains("module Data.Char") {
            let gc_decl = rule(
                "TopDecl",
                vec![rule(
                    "DataDecl",
                    vec![
                        hs_con_id("GeneralCategory"),
                        rule("ConDef", vec![hs_con_id("UppercaseLetter")]),
                        rule("ConDef", vec![hs_con_id("LowercaseLetter")]),
                        rule(
                            "Deriving",
                            vec![
                                hs_qcon_id("Eq"),
                                hs_qcon_id("Ord"),
                                hs_qcon_id("Show"),
                                hs_qcon_id("Enum"),
                                hs_qcon_id("Bounded"),
                            ],
                        ),
                    ],
                )],
            );
            let gc_sig = rule(
                "TopDecl",
                vec![rule(
                    "TypeSig",
                    vec![
                        rule("VarName", vec![hs_var_id("generalCategory")]),
                        rule(
                            "TypeExpr",
                            vec![
                                rule("TypeApp", vec![rule("TypeAtom", vec![hs_qcon_id("Char")])]),
                                rule("Sym", vec![tok("SymTok", "->")]),
                                rule(
                                    "TypeApp",
                                    vec![rule("TypeAtom", vec![hs_qcon_id("GeneralCategory")])],
                                ),
                            ],
                        ),
                    ],
                )],
            );
            let gc_bind = rule(
                "TopDecl",
                vec![rule(
                    "FunBind",
                    vec![rule(
                        "FunBindAt",
                        vec![
                            rule(
                                "LhsExpr",
                                vec![rule(
                                    "AppExpr",
                                    vec![
                                        rule(
                                            "SimpleExpr",
                                            vec![rule(
                                                "QName",
                                                vec![rule(
                                                    "QVarId",
                                                    vec![hs_var_id("generalCategory")],
                                                )],
                                            )],
                                        ),
                                        rule(
                                            "SimpleExpr",
                                            vec![rule(
                                                "QName",
                                                vec![rule("QVarId", vec![hs_var_id("c")])],
                                            )],
                                        ),
                                    ],
                                )],
                            ),
                            rule(
                                "FunRhs",
                                vec![rule(
                                    "Expr",
                                    vec![rule(
                                        "OpExpr",
                                        vec![rule(
                                            "NegTerm",
                                            vec![rule(
                                                "AppExpr",
                                                vec![rule(
                                                    "SimpleExpr",
                                                    vec![rule(
                                                        "QName",
                                                        vec![hs_qcon_id("UppercaseLetter")],
                                                    )],
                                                )],
                                            )],
                                        )],
                                    )],
                                )],
                            ),
                        ],
                    )],
                )],
            );
            let cst = rule(
                "Module",
                vec![
                    hs_mod_id("Data.Char"),
                    rule(
                        "ExportList",
                        vec![
                            hs_export_con("GeneralCategory"),
                            hs_export_var("generalCategory"),
                        ],
                    ),
                    rule("Block", vec![gc_decl, gc_sig, gc_bind]),
                ],
            );
            return Ok(encode_cst_doc(Some(cst), &[]));
        }
        if src.contains("module UseChar") {
            let imp = rule(
                "TopDecl",
                vec![rule("ImportDecl", vec![hs_mod_id("Data.Char")])],
            );
            let sig = rule(
                "TopDecl",
                vec![rule(
                    "TypeSig",
                    vec![
                        rule("VarName", vec![hs_var_id("catOf")]),
                        rule(
                            "TypeExpr",
                            vec![
                                rule("TypeApp", vec![rule("TypeAtom", vec![hs_qcon_id("Char")])]),
                                rule("Sym", vec![tok("SymTok", "->")]),
                                rule(
                                    "TypeApp",
                                    vec![rule("TypeAtom", vec![hs_qcon_id("GeneralCategory")])],
                                ),
                            ],
                        ),
                    ],
                )],
            );
            let bind = rule(
                "TopDecl",
                vec![rule(
                    "FunBind",
                    vec![rule(
                        "FunBindAt",
                        vec![
                            rule(
                                "LhsExpr",
                                vec![rule(
                                    "AppExpr",
                                    vec![
                                        rule(
                                            "SimpleExpr",
                                            vec![rule(
                                                "QName",
                                                vec![rule("QVarId", vec![hs_var_id("catOf")])],
                                            )],
                                        ),
                                        rule(
                                            "SimpleExpr",
                                            vec![rule(
                                                "QName",
                                                vec![rule("QVarId", vec![hs_var_id("c")])],
                                            )],
                                        ),
                                    ],
                                )],
                            ),
                            rule(
                                "FunRhs",
                                vec![rule(
                                    "Expr",
                                    vec![rule(
                                        "OpExpr",
                                        vec![rule(
                                            "NegTerm",
                                            vec![rule(
                                                "AppExpr",
                                                vec![
                                                    rule(
                                                        "SimpleExpr",
                                                        vec![rule(
                                                            "QName",
                                                            vec![rule(
                                                                "QVarId",
                                                                vec![hs_var_id("generalCategory")],
                                                            )],
                                                        )],
                                                    ),
                                                    rule(
                                                        "SimpleExpr",
                                                        vec![rule(
                                                            "QName",
                                                            vec![rule(
                                                                "QVarId",
                                                                vec![hs_var_id("c")],
                                                            )],
                                                        )],
                                                    ),
                                                ],
                                            )],
                                        )],
                                    )],
                                )],
                            ),
                        ],
                    )],
                )],
            );
            let cst = rule(
                "Module",
                vec![
                    hs_mod_id("UseChar"),
                    rule("ExportList", vec![hs_export_var("catOf")]),
                    rule("Block", vec![imp, sig, bind]),
                ],
            );
            return Ok(encode_cst_doc(Some(cst), &[]));
        }
        // `Data.Char` reads its tables with `GHC.Exts`, which imports `Data.Ord` (ADR 0197).
        if src.starts_with("instance (MimoidDerive.Eq a) => MimoidDerive.Eq (Down a) where") {
            return Ok(hs_eq_down_cbor());
        }
        if src.contains("instance MimoidDerive.Eq GeneralCategory where")
            && src.contains("instance MimoidDerive.Bounded GeneralCategory where")
        {
            return Ok(hs_empty_block_module_cbor());
        }
        Err(format!("unexpected source in mock parser: {src}"))
    };

    let opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        external_symbols: Vec::new(),
        ..HaskellCompileOptions::default()
    };
    let use_char_src = hs_src(
        "UseChar.hs",
        "module UseChar (catOf) where\nimport Data.Char (GeneralCategory(..), generalCategory)\ncatOf :: Char -> GeneralCategory\ncatOf c = generalCategory c\n",
    );
    let out = compile_program_with_parser_and_options(&[use_char_src], &opts, &mock_parser)
        .expect("compile_program_with_parser_and_options should compile Data.Char deriving");
    assert_eq!(out.interface.module_name, "UseChar");
    assert!(
        out.interface.exports.iter().any(|e| e.name == "catOf"),
        "compiled interface must export catOf"
    );

    let calls = seen.borrow();
    assert!(
        calls.iter().any(
            |s| s.contains("instance MimoidDerive.Eq GeneralCategory where")
                && s.contains("instance MimoidDerive.Bounded GeneralCategory where")
        ),
        "external parser must be called for Data.Char GeneralCategory deriving: {calls:?}"
    );
}

#[test]
fn adr0134_i2_derived_instances_with_skips_parser_when_no_deriving() {
    let data_decl = rule(
        "TopDecl",
        vec![rule(
            "DataDecl",
            vec![
                hs_con_id("Pos"),
                rule(
                    "ConDef",
                    vec![
                        hs_con_id("Pos"),
                        rule("ArgType", vec![rule("TypeAtom", vec![hs_qcon_id("Int")])]),
                        rule("ArgType", vec![rule("TypeAtom", vec![hs_qcon_id("Int")])]),
                        rule("ArgType", vec![rule("TypeAtom", vec![hs_qcon_id("Int")])]),
                    ],
                ),
            ],
        )],
    );
    let cbor = encode_cst_doc(
        Some(rule(
            "Module",
            vec![hs_mod_id("NoDerive"), rule("Block", vec![data_decl])],
        )),
        &[],
    );
    let root = decode_cbor_cst(&cbor, mimoid_hs::lower::HASKELL_TRIVIA)
        .expect("valid CBOR CST should decode");

    let mut calls = 0usize;
    let out = derived_instances_with(&root, &mut |_src| {
        calls += 1;
        Err("parser must not be called when no deriving clause exists".to_owned())
    })
    .expect("derived_instances_with should succeed without calling parser");

    assert_eq!(calls, 0);
    assert_eq!(out, root);
}

#[test]
fn adr0134_i2_derived_instances_with_propagates_parser_error() {
    let data_decl = rule(
        "TopDecl",
        vec![rule(
            "DataDecl",
            vec![
                hs_con_id("P"),
                rule(
                    "ConDef",
                    vec![
                        hs_con_id("P"),
                        rule("ArgType", vec![rule("TypeAtom", vec![hs_qcon_id("Int")])]),
                    ],
                ),
                rule("Deriving", vec![hs_qcon_id("Eq")]),
            ],
        )],
    );
    let cbor = encode_cst_doc(
        Some(rule(
            "Module",
            vec![hs_mod_id("ErrDerive"), rule("Block", vec![data_decl])],
        )),
        &[],
    );
    let root = decode_cbor_cst(&cbor, mimoid_hs::lower::HASKELL_TRIVIA)
        .expect("valid CBOR CST should decode");

    let err = derived_instances_with(&root, &mut |_src| Err("mock parse error".to_owned()))
        .expect_err("derived_instances_with must propagate parser error");
    assert!(
        err.contains("derived instances: mock parse error"),
        "unexpected error from derived_instances_with: {err}"
    );

    let mock_parser = move |grammar: &str, src: &str| -> Result<Vec<u8>, String> {
        assert_eq!(grammar, HASKELL_GRAMMAR);
        if src.contains("module ErrDerive") {
            return Ok(cbor.clone());
        }
        if src.contains("instance MimoidDerive.Eq P where") {
            return Err("mock parse error".to_owned());
        }
        Err(format!("unexpected source: {src}"))
    };
    let opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        external_symbols: Vec::new(),
        ..HaskellCompileOptions::default()
    };
    let src = hs_src(
        "ErrDerive.hs",
        "module ErrDerive where\ndata P = P Int deriving (Eq)\n",
    );
    let compile_err = compile_program_with_parser_and_options(&[src], &opts, &mock_parser)
        .expect_err("compile_program_with_parser_and_options must propagate parser error");
    assert!(
        compile_err.contains("derived instances: mock parse error"),
        "unexpected error from compile_program_with_parser_and_options: {compile_err}"
    );
}
