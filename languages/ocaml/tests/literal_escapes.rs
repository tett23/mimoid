//! The escapes in the character and string literals mean what they mean in OCaml (checked with `ocamlopt` 5.7).

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::FRONTEND;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("main.ml"), source)])
}

fn assert_prints(source: &str, expected: &str) {
    assert_e2e_wasm_and_native(&compile(source).expect("compile"), expected);
}

const DUMP: &str = "let d s = String.iter (fun c -> print_int (Char.code c); print_char ' ') s;\n\
    \x20 print_newline ()\n";

#[test]
fn string_escapes_are_bytes() {
    assert_prints(
        &format!(
            "{DUMP}{}",
            r#"let () = d "\001\0001\128\255"; d "\b\t\n\r\ \\\"\'"; d "\xff\o377\u{e9}é"
let () = d "a\
    b"; d {|\128|}
let f = function "\200" -> 1 | "\195\169" -> 2 | "\b" -> 3 | _ -> 0
let () = print_int (f "\xc8"); print_int (f "é"); print_int (f "\008"); print_int (f "b")
"#
        ),
        "1 0 49 128 255 \n8 9 10 13 32 92 34 39 \n255 255 195 169 195 169 \n97 98 \n\
         92 49 50 56 \n1230",
    );
}

#[test]
fn character_escapes() {
    assert_prints(
        r#"let () = List.iter (fun c -> print_int (Char.code c); print_char ' ')
  ['\b'; '\001'; '\010'; '\255'; '\xff'; '\o101'; '\''; '\\'; '\ '; '\n'; '\t'; '\r'; 'b']
let () = print_int (match '\b' with 'b' -> 0 | '\008' -> 1 | _ -> 2)
"#,
        "8 1 10 255 255 65 39 92 32 10 9 13 98 1",
    );
}

#[test]
fn numbers_above_a_byte_are_errors() {
    for (source, at) in [
        ("let c = '\\256'\n", "1:9: invalid escape `\\256`"),
        ("let s =\n  \"\\300\"\n", "2:3: invalid escape `\\300`"),
        ("let s = \"\\u{d800}\"\n", "1:9: invalid escape"),
    ] {
        let err = compile(source).expect_err(source);
        assert!(err.contains(at), "{err}");
    }
}
