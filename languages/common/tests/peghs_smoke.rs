#[cfg(feature = "peghs")]
use mimoid_lang_common::peghs::{PeghsGrammar, libpeghs_version};

#[cfg(feature = "peghs")]
#[test]
fn libpeghs_loads_and_parses_simple_grammar() {
    let Err(bad) = PeghsGrammar::load("bad syntax ???", None) else {
        panic!("invalid grammar must return error");
    };
    assert!(!bad.is_empty(), "invalid grammar must return error");

    let ver = libpeghs_version();
    assert!(!ver.is_empty(), "peghs_version must be non-empty");

    let grammar = PeghsGrammar::load(
        "%module Probe\n%syntax\n%token Num\n%token Ws\n%trivia Ws\nExpr <- Ws? Num (Ws? '+' Ws? Num)* Ws? !.\nNum <- [0-9]+\nWs <- [ ]+\n",
        None,
    )
    .expect("load simple grammar");

    let cst = grammar
        .parse_cst("10 + 20", &["Ws"])
        .expect("parse valid input")
        .cst;
    assert_eq!(cst.kind, "Expr");
    assert_eq!(cst.collect_text(), "10+20");

    let err = grammar
        .parse_cst("10 + x", &["Ws"])
        .expect_err("reject invalid input");
    assert!(err.contains("syntax error"), "unexpected err: {err}");

    let (rc, json) = grammar
        .parse_raw_json_bytes(b"10 \xff")
        .expect("raw bytes check");
    assert_eq!(rc, 2, "invalid UTF-8 must return rc=2, got json={json}");
}

#[cfg(feature = "peghs")]
#[test]
fn adr0086_i2_parse_cst_uses_cst_mode_and_rejects_empty_input() {
    let grammar = PeghsGrammar::load(
        "%module Probe\n%syntax\n%token Num\n%token Ws\n%trivia Ws\nExpr <- Ws? Num (Ws? '+' Ws? Num)* Ws? !.\nNum <- [0-9]+\nWs <- [ ]+\n",
        None,
    )
    .expect("load grammar");

    let out = grammar
        .parse_cst("1 + 2", &["Ws"])
        .expect("parse valid input");
    assert_eq!(out.cst.kind, "Expr");
    assert_eq!(out.cst.collect_text(), "1+2");
    assert!(out.errors.is_empty());

    let err = grammar
        .parse_cst("", &["Ws"])
        .expect_err("empty input must fail with syntax error");
    assert!(err.contains("syntax error"), "unexpected error: {err}");
}

#[test]
fn ast_kit_compiles_nested_patterns_and_infix() {
    use mimoid::frontend_ir::PrimOp;
    use mimoid_lang_common::ast_kit::{Pat, PatArm, compile_pat_arms_or, fold_infix};
    use mimoid_lang_common::ir::{Fresh, int, make_con, prim, var};
    use std::collections::{BTreeMap, BTreeSet};

    let mut fresh = Fresh::default();
    let env = BTreeMap::new();
    let mut scope = BTreeSet::new();
    scope.insert("_x".to_string());

    let arms: Vec<PatArm<'_>> = vec![
        (
            Pat::As(
                "whole".to_string(),
                Box::new(Pat::Con {
                    ctor: "Pair".to_string(),
                    tag: 1,
                    args: vec![
                        Pat::Or(Box::new(Pat::Int(1)), Box::new(Pat::Int(2))),
                        Pat::Var("b".to_string()),
                    ],
                }),
            ),
            Some(Box::new(|e, _, _| {
                prim(PrimOp::Gt, vec![var(e.get("b").unwrap()), int(0)])
            })),
            Box::new(|e, _, _| var(e.get("b").unwrap())),
        ),
        (Pat::Wild, None, Box::new(|_, _, _| int(0))),
    ];
    let expr = compile_pat_arms_or("_x", arms, int(0), &env, &scope, &mut fresh);
    let scrut = make_con(1, "Pair", vec![int(2), int(42)]);
    let _wrapped = mimoid_lang_common::ir::let_in("_x", scrut, expr);

    // 1 + 2 * 3 -> Add(1, Mul(2, 3)) -> "(1 + (2 * 3))"
    let mut pos = 0;
    let folded = fold_infix(
        "1".to_string(),
        &[
            ("+".to_string(), "2".to_string()),
            ("*".to_string(), "3".to_string()),
        ],
        1,
        &mut pos,
        &|op| match op {
            "*" => (7, false),
            "+" => (6, false),
            _ => (0, false),
        },
        &mut |l, op, r| format!("({l} {op} {r})"),
    );
    assert_eq!(folded, "(1 + (2 * 3))");
}
