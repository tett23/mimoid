//! ADR 0063: Koka trailing arguments are the last arguments of the call.

use mimoid_koka::lower::{FRONTEND, parse};
use mimoid_lang_common::cli::{ModuleFrontend, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::peghs::CstNode;
use std::path::Path;

fn compile(src: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("main.kk"), src)])
}

#[test]
fn adr0063_i1_koka_trailing_lambda_is_the_last_argument() {
    let src = "fun twice(f : () -> int) : int
  f() + f()
fun main()
  println(twice fn() 21)
  println(twice { 21 })
";
    let mods = compile(src).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n42\n");
}

#[test]
fn adr0063_i1_koka_trailing_lambda_follows_the_parenthesized_arguments() {
    let src = "fun f(x : int, g : int -> int) : int
  g(x)
fun main()
  println(f(1) fn(y) y + 41)
";
    let mods = compile(src).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n");
}

/// Add a node of a kind the lowering does not know after the `Applier` of every call.
fn add_unknown_argument(n: &mut CstNode) {
    if n.kind == "AppExpr"
        && let Some(span) = n
            .children
            .iter()
            .find(|c| c.kind == "Applier")
            .map(|c| c.span)
    {
        n.children.push(CstNode {
            is_token: false,
            kind: "Mystery".to_owned(),
            label: None,
            text: String::new(),
            span,
            children: Vec::new(),
        });
    }
    n.children.iter_mut().for_each(add_unknown_argument);
}

const WITH_UNKNOWN_ARGUMENT: ModuleFrontend = ModuleFrontend {
    parse: |src| {
        let mut cst = parse(&src.text)?;
        add_unknown_argument(&mut cst);
        Ok(cst)
    },
    ..FRONTEND
};

#[test]
fn adr0063_i4_koka_unknown_node_in_call_arguments_is_unsupported_expression() {
    let src = "fun main()
  println(1)
";
    let err = compile_program(&WITH_UNKNOWN_ARGUMENT, &[(Path::new("main.kk"), src)])
        .expect_err("an unknown node must not be skipped");
    assert_eq!(err, "main.kk:2:10: unsupported expression `Mystery`");
}
