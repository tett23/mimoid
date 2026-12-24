//! Root ADR 0281: names that were the same symbol before are different functions and
//! constructors.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn adr0281_i6_names_with_equal_old_symbols() {
    let src = r#"fun a-b(n : int) : int
  n + 1

fun a_b(n : int) : int
  n + 2

fun a'(n : int) : int
  n + 3

fun a_u39_(n : int) : int
  n + 4

fun main() : console ()
  println(a-b(1).show ++ " " ++ a_b(1).show ++ " " ++ a'(1).show ++ " " ++ a_u39_(1).show)
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("k1.kk"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "2 3 4 5\n");
}
