//! ADR 0060: grammar gaps found by the library trial (Idris 2).

use mimoid_idris2::lower::{FRONTEND, parse};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_cst_snapshot, assert_e2e_wasm_and_native};
use std::path::Path;

fn assert_prints(src: &str, expected: &str) {
    parse(src).expect("parse");
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0060_i1_idris2_where_of_a_let_function_in_do() {
    let src = "module Main

main : IO ()
main = do
  let g x = h x where h y = y + 1
  printLn (g 1)
";
    assert_prints(src, "2\n");
}

#[test]
fn adr0060_i1_idris2_where_of_a_let_function_on_its_own_lines_in_do() {
    let src = "module Main

main : IO ()
main = do
  let g x = h x
        where
          h y = y + 1
  printLn (g 1)
";
    assert_prints(src, "2\n");
}

#[test]
fn adr0060_i1_idris2_where_of_a_let_function_outside_do() {
    let src = "module Main

main : IO ()
main = printLn (let g x = h x where h y = y + 1 in g 1)
";
    assert_prints(src, "2\n");
}

#[test]
fn adr0060_i3_idris2_existing_e2e_sources_keep_their_cst() {
    assert_cst_snapshot(
        parse,
        include_str!("e2e.rs"),
        include_str!("adr0060_cst.txt"),
    );
}
