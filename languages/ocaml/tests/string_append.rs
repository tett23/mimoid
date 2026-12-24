//! `^` takes the strings that the standard library builds in a `Bytes`.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_ocaml::lower::FRONTEND;
use std::path::Path;

fn check(src: &str, expected: &str) {
    let mods = compile_program(&FRONTEND, &[(Path::new("main.ml"), src)]).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

#[test]
fn a_string_built_in_bytes_is_the_left_operand() {
    check(
        "let () = print_string (String.sub \"abcd\" 1 2 ^ \"c\")\n",
        "bcc",
    );
    check(
        "let () =\n\
         \x20 let s = String.make 2 'a' in\n\
         \x20 print_string (\"[\" ^ (s ^ \"c\") ^ \"]\"); print_string (s ^ s ^ s); print_string s\n",
        "[aac]aaaaaaaa",
    );
}

#[test]
fn an_empty_string_built_in_bytes_is_an_operand() {
    check(
        "let () =\n\
         \x20 let e = String.sub \"abcd\" 1 0 and s = String.sub \"abcd\" 1 1 in\n\
         \x20 print_string (e ^ \"x\"); print_string (s ^ e); print_string (e ^ e); print_int (String.length (e ^ s ^ e))\n",
        "xb1",
    );
}
