//! Closed polymorphic variant type patterns (ADR 0385).

use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;

fn compile(source: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)])
}

#[test]
fn adr0385_i1_i2_a1_matches_closed_type_and_binds_original() {
    let source = r#"
type input = [ `Bigstring of int | `String of string ]
type data = input
let data = function
  | `Bigstring n -> print_endline ("bigstring " ^ string_of_int n)
  | `String s -> print_endline ("string " ^ s)
let input = function
  | #data as original -> data original
  | `Eof -> print_endline "eof"
let () =
  input (`Bigstring 42);
  input (`String "abc");
  input `Eof
"#;
    assert_e2e_wasm_and_native(&compile(source).unwrap(), "bigstring 42\nstring abc\neof\n");
}

#[test]
fn adr0385_a1_reports_an_unresolved_type_pattern_at_its_location() {
    for (decls, name) in [
        ("", "missing"),
        ("type 'a open_row = [> `A of int ] as 'a\n", "open_row"),
        (
            "type payload_intersection = [ `A of int & string ]\n",
            "payload_intersection",
        ),
    ] {
        let source = format!("{decls}let f = function\n | #{name} -> true\n | _ -> false\n");
        let line = decls.lines().count() + 2;
        let err = compile(&source).unwrap_err();
        assert!(
            err.contains(&format!(
                "{line}:4: unsupported polymorphic variant `#{name}`"
            )),
            "{err}"
        );
    }
}
