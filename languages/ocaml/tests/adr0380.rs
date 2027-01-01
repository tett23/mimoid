//! Dynamic function projection from first-class modules (ADR 0380).

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

fn assert_output(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn adr0380_i1_i2_a1_projects_selected_functions_once() {
    assert_output(
        include_str!("fixtures/adr0380.ml"),
        "package\nexample default\npackage\nEXAMPLE 80\n",
    );
}

#[test]
fn adr0380_i3_a1_respects_local_module_shadowing() {
    assert_output(
        r#"
module type S = sig val value : add:int -> int -> int end
module A : S = struct let value ~add x = x + add end
module B = struct let value ~add x = x * add end
let () =
  let module M = (val (module A : S) : S) in
  let x =
    let module M = B in
    M.value ~add:10 4
  in
  let f = M.value in
  print_int (f ~add:2 x);
  print_newline ()
"#,
        "42\n",
    );
}

#[test]
fn adr0380_i1_rejects_type_components_in_static_packages() {
    let source = r#"
module type S = sig type t val get : unit -> int end
module A = struct type t = int let get () = 42 end
let package = (module A : S)
"#;
    let err = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap_err();
    assert!(err.contains("unsupported declaration"), "{err}");
}
