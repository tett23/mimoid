use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

#[test]
fn adr0396_i1_i3_a1_uses_declared_projection_receiver() {
    let source = r#"
type other = { callback : int; unused : int }
type writer = { callback : close:int -> int -> int }
type alias = writer
type stream = { writer : writer }
let apply stream n = stream.writer.callback n ~close:2
let from_alias (receiver : alias) n = receiver.callback n ~close:2
let make () =
  print_endline "make";
  { writer = { callback = (fun ~close n -> print_endline "call"; close + n) } }
let () =
  print_endline (string_of_int (apply (make ()) 40));
  print_endline (string_of_int (from_alias (make ()).writer 40));
  print_endline (string_of_int ((make ()).writer.callback ~close:2 40))
"#;
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "make\ncall\n42\nmake\ncall\n42\nmake\ncall\n42\n");

    let modules = compile_program(
        &FRONTEND,
        &[
            SourceText::utf8(
                "main.ml",
                r#"
type other = { callback : int; unused : int }
let apply (receiver : Input.alias) n = receiver.callback n ~close:2
let () = print_endline (string_of_int (apply (Input.make ()) 40))
"#,
            ),
            SourceText::utf8(
                "input.ml",
                r#"
type writer = { callback : close:int -> int -> int }
type alias = writer
let make () = { callback = (fun ~close n -> close + n) }
"#,
            ),
        ],
    )
    .unwrap();
    assert_e2e_wasm_and_native(&modules, "42\n");
}

#[test]
fn adr0396_i2_a1_keeps_ambiguous_projection_unresolved() {
    let source = r#"
type writer = { callback : close:int -> int -> int }
type other = { callback : int -> close:int -> int }
type stream = { writer : writer }
type unknown = { writer : other }
let apply stream n = stream.writer.callback n ~close:2
"#;
    let error = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap_err();
    assert!(error.contains("are not known"), "{error}");

    let source = r#"
type writer = { callback : close:int -> int -> int }
type other = { callback : close:int -> int -> int }
type stream = { writer : writer }
type unknown = { writer : other; name : string }
let apply stream n = stream.writer.callback n ~close:2
let () =
  let callback ~close n = close + n in
  print_endline (string_of_int (apply { writer = { callback } } 40))
"#;
    let modules = compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "42\n");
}
