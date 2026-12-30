use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

const CALL: &str = r#"
let () =
  let result = store ~read:(print_endline "make"; fun ~off ~len ->
    print_endline "call"; off * 10 + len) in
  print_endline (string_of_int (result.read ~len:2 ~off:4))
"#;

#[test]
fn adr0395_i1_i3_a1_uses_record_field_order() {
    let prelude = "type reader = { read : off:int -> len:int -> int; closed : bool }";
    for definition in [
        "let store ~read = { read; closed = false }",
        "let store ~read = { read = read; closed = false }",
        "let store ~read = if true then { read; closed = false } else { read; closed = true }",
        "let store ~read = let _ = (fun read -> { read; closed = true }) in { read; closed = false }",
    ] {
        let source = SourceText::utf8("main.ml", &format!("{prelude}\n{definition}\n{CALL}"));
        let modules = compile_program(&FRONTEND, &[source]).unwrap();
        assert_e2e_wasm_and_native(&modules, "make\ncall\n42\n");
    }
}

#[test]
fn adr0395_i2_i3_a1_rejects_uncertain_record_slots() {
    let prelude = "type reader = { read : off:int -> len:int -> int; closed : bool }";
    let cases = [
        "type other = { read : off:int -> len:int -> int; closed : bool }
         let store ~read = { read; closed = false }",
        "type other = { reversed : len:int -> off:int -> int }
         let store ~read = let _ = { reversed = read } in { read; closed = false }",
        "let store ~read = let _ = read in { read; closed = false }",
        "let store ~read =
           let closed = { read = (fun ~off ~len -> off + len); closed = true } in
           let _ = { closed with read } in { read; closed = false }",
        "let store ~read = let read ~off ~len = off + len in { read; closed = false }",
    ];
    for definition in cases {
        let source = SourceText::utf8("main.ml", &format!("{prelude}\n{definition}\n{CALL}"));
        let error = compile_program(&FRONTEND, &[source]).unwrap_err();
        assert!(error.contains("are lost here"), "{error}");
    }
}
