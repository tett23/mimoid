//! ADR 0229: a guarded or-pattern inside a function that calls itself in a non-tail position.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

#[test]
fn adr0229_a2_guarded_or_pattern_in_recursion() {
    let source = SourceText::utf8(
        "main.ml",
        r#"type t = B of t | C of t | N

let rec g k t =
  match t with
  | B N | C N when k > 9 -> N
  | B l -> B (g k l)
  | C l -> C (g k l)
  | N -> B N

let rec size t = match t with B l -> 1 + size l | C l -> 1 + size l | N -> 0

let () =
  Printf.printf "%d\n" (size (g 1 (B (C N))));
  Printf.printf "%d\n" (size (g 10 (B (C N))))
"#,
    );
    let mods = compile_program(&FRONTEND, &[source]).expect("the source should compile");
    assert_e2e_wasm_and_native(&mods, "3\n1\n");
}
