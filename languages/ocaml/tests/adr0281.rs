//! Root ADR 0281: names that were the same symbol before are different functions and
//! constructors.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;
use std::path::Path;

#[test]
fn adr0281_i6_names_with_equal_old_symbols() {
    let src = r#"type t = A' of int | A_u39_ of int
let x' = fun n -> n + 1
let x_u39_ = fun n -> n + 2
let value = function A' _ -> 1 | A_u39_ _ -> 100
let () =
  Printf.printf "%d %d %d %d\n" (x' 1) (x_u39_ 1) (value (A' 0)) (value (A_u39_ 0))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("o1.ml"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "2 3 1 100\n");
}

/// The core names its own functions `f__1cps`, so a user function `cps` must stay an ordinary one.
#[test]
fn adr0281_i6_a_function_named_cps() {
    let src = r#"let rec cps k xs = match xs with [] -> k [] | x :: r -> cps (fun a -> k (x :: a)) r
let hand k xs = k (List.map (fun x -> x + 1) xs)
let rec loop n fs acc =
  if n = 0 then acc
  else loop (n - 1) fs (acc + (List.nth fs (n mod 2)) (fun a -> List.length a) [n; 2; 3])
let () = Printf.printf "%d\n" (loop 1000 [cps; hand] 0)
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("main.ml"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "3000\n");
}
