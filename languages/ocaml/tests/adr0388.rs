//! Callback labels inherited from an explicit forwarding destination.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

const INPUT: &str = "let apply value off len ~f = f value ~off ~len\n";
const SIGNATURE: &str =
    "val apply : int -> int -> int -> f:(int -> off:int -> len:int -> int) -> int\n";

#[test]
fn adr0388_i1_a1_uses_signature_of_forwarding_destination() {
    let main = r#"
let forward value ~f =
  if value > 0 then Input.apply value 1 2 ~f
  else Input.apply value 2 1 ~f
let () = print_endline (string_of_int (forward 39 ~f:(fun value ~off ~len -> value + off + len)))
"#;
    let src = [
        SourceText::utf8("input.ml", INPUT),
        SourceText::utf8("input.mli", SIGNATURE),
        SourceText::utf8("main.ml", main),
    ];
    let modules = compile_program(&FRONTEND, &src).unwrap();
    assert_e2e_wasm_and_native(&modules, "42\n");
}

#[test]
fn adr0388_i2_a1_keeps_unknown_callback_order_unresolved() {
    let input = format!("{INPUT}let reversed value off len ~f = f value ~len ~off\n");
    let signature = format!(
        "{SIGNATURE}val reversed : int -> int -> int -> f:(int -> len:int -> off:int -> int) -> int\n"
    );
    for (declared, forward) in [
        ("", "Input.apply value 1 2 ~f"),
        (
            &*signature,
            "if value > 0 then Input.apply value 1 2 ~f else Input.reversed value 1 2 ~f",
        ),
    ] {
        let main = format!(
            "let forward value ~f = {forward}\nlet () = print_endline (string_of_int (forward 39 ~f:(fun v ~off ~len -> v + off + len)))\n"
        );
        let src = [
            SourceText::utf8("input.ml", &input),
            SourceText::utf8("input.mli", declared),
            SourceText::utf8("main.ml", &main),
        ];
        let err = compile_program(&FRONTEND, &src).unwrap_err();
        assert!(err.contains("labels of this function are lost"), "{err}");
    }
}

#[test]
fn adr0388_i3_i4_a1_preserves_lexical_binding_and_evaluation() {
    let main = r#"
let forward value ~f =
  let touch = fun f -> f 1 in
  let () = touch (fun n -> print_endline (string_of_int n)) in
  Input.apply value 1 2 ~f
let () =
  print_endline (string_of_int (forward 39 ~f:(
    let () = print_endline "made" in
    fun value ~off ~len ->
      let () = print_endline "called" in value + off + len)))
"#;
    let src = [
        SourceText::utf8("input.ml", INPUT),
        SourceText::utf8("input.mli", SIGNATURE),
        SourceText::utf8("main.ml", main),
    ];
    let modules = compile_program(&FRONTEND, &src).unwrap();
    assert_e2e_wasm_and_native(&modules, "made\n1\ncalled\n42\n");
}

#[test]
fn adr0388_i1_a1_accepts_an_explicit_destination_annotation() {
    let main = r#"
let forward value ~f =
  (Input.apply : int -> int -> int -> f:(int -> off:int -> len:int -> int) -> int) value 1 2 ~f
let () = print_endline (string_of_int (forward 39 ~f:(fun v ~off ~len -> v + off + len)))
"#;
    let src = [
        SourceText::utf8("input.ml", INPUT),
        SourceText::utf8("main.ml", main),
    ];
    let modules = compile_program(&FRONTEND, &src).unwrap();
    assert_e2e_wasm_and_native(&modules, "42\n");
}
