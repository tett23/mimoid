//! The single OCaml binding operator form used by Uri.

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

#[test]
fn adr0378_i1_i3_a1_preserves_operator_and_callback() {
    let source = include_str!("fixtures/adr0378.ml");
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(
        &modules,
        "host localhost\nok localhost\nerror missing\ninput\n20\n21\n43\n",
    );
}

#[test]
fn adr0378_i2_a1_uses_lexical_scope() {
    let source = r#"
let ( let+ ) value finish = finish (value + 1)
let () =
  let value = 40 in
  let ( let+ ) value finish = finish (value + 2) in
  let+ value = value in
  print_int value;
  print_newline ()
"#;
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "42\n");
}

#[test]
fn adr0378_i1_leaves_multiple_bindings_unsupported() {
    let source = "let f () = let* a = 1 and+ b = 2 in a + b";
    let result = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]);
    assert!(result.unwrap_err().contains("unsupported binding operator"));
}
