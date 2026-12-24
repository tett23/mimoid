//! Root ADR 0281: names that were the same symbol before are different functions and
//! constructors.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn adr0281_i6_names_with_equal_old_symbols() {
    let src = r#"module Main

type T =
  | A' of int
  | A_u39_ of int

let x' (n: int) : int = n + 1
let x_u39_ (n: int) : int = n + 2

let value (t: T) : int =
  match t with
  | A' _ -> 1
  | A_u39_ _ -> 100

[<EntryPoint>]
let main _ =
  printfn "%d %d %d %d" (x' 1) (x_u39_ 1) (value (A' 0)) (value (A_u39_ 0))
  0
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.fs"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "2 3 1 100\n");
}
