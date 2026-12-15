//! ADR 0060: grammar gaps found by the library trial (F#).

use mimoid_fsharp::lower::{FRONTEND, parse};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_cst_snapshot, assert_e2e_wasm_and_native, fnv1a64};
use std::path::Path;

fn compile(src: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), src)])
}

const IF_AFTER_ELSE: &str = r#"module Main
let h () = printfn "h"
let k () = printfn "k"
let run (y: bool) =
  if false then printfn "x"
  else
    if y then h ()
    k ()

[<EntryPoint>]
let main _ =
  run true
  run false
  0
"#;

#[test]
fn adr0060_i1_fsharp_if_after_else_followed_by_a_statement() {
    parse(IF_AFTER_ELSE).expect("parse");
    let mods = compile(IF_AFTER_ELSE).expect("compile");
    assert_e2e_wasm_and_native(&mods, "h\nk\nk\n");
}

#[test]
fn adr0060_i2_fsharp_if_after_else_lowers_like_a_parenthesized_if() {
    let paren = IF_AFTER_ELSE.replace("    if y then h ()", "    (if y then h ())");
    assert_eq!(compile(IF_AFTER_ELSE), compile(&paren));
}

const ACTIVE_PATTERN: &str = "module Main
let (|Even|Odd|) n =
  if n % 2 = 0 then Even else Odd

[<EntryPoint>]
let main _ =
  match 3 with
  | Even -> printfn \"even\"
  | Odd -> printfn \"odd\"
  0
";

#[test]
fn adr0060_i1_fsharp_active_pattern_name_with_spaces() {
    let spaced = ACTIVE_PATTERN.replace("(|Even|Odd|)", "( |Even|Odd| )");
    parse(&spaced).expect("parse");
    // ADR 0063 (A3): both names print the case that the definition returns.
    for src in [ACTIVE_PATTERN, spaced.as_str()] {
        let mods = compile(src).expect("compile");
        assert_e2e_wasm_and_native(&mods, "odd\n");
    }
}

#[test]
fn adr0060_i1_fsharp_signature_active_pattern_name_with_spaces() {
    parse("module M\nval ( |Even|Odd| ) : int -> Choice<unit, unit>\n").expect("parse");
    parse("namespace N\nmodule M =\n    val ( |A|_| ) : e:int -> int option\n").expect("parse");
}

const ELSE_IF_ALONE: &str = "module Main
let f (a: bool) (b: bool) =
  if a then 0
  else
    if b then 1 else 2
";

#[test]
fn adr0060_i3_fsharp_if_after_else_alone_stays_an_elif_branch() {
    let cst = parse(ELSE_IF_ALONE).expect("parse");
    assert!(cst.find_first("ElifBranch").is_some());
    let tree = cst.debug_tree(usize::MAX);
    assert_eq!(fnv1a64(&tree), 0xcafc_fb18_a6f1_1879, "tree:\n{tree}");
}

#[test]
fn adr0060_i3_fsharp_existing_e2e_sources_keep_their_cst() {
    assert_cst_snapshot(
        parse,
        include_str!("e2e.rs"),
        include_str!("adr0060_cst.txt"),
    );
}
