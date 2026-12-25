//! ADR 0312: the 63 bits of `int`, the division by zero, the index outside of an array or a
//! string, and the numbers that strings write.
//!
//! The expected outputs are those of `ocamlc` 5.7.0+dev0-2026-10-06.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{assert_e2e_without_and_with_optimization};
use mimoid_ocaml::lower::FRONTEND;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)])
}

#[test]
fn adr0312_i1_i3_integers_have_63_bits_and_fail_as_in_ocaml() {
    let modules = compile(include_str!("adr0312_integers.ml")).expect("compile OCaml");
    assert_e2e_without_and_with_optimization(&modules, include_str!("adr0312_integers.txt"));
}

#[test]
fn adr0312_i4_strings_are_read_as_ocaml_reads_them() {
    let modules = compile(include_str!("adr0312_strings.ml")).expect("compile OCaml");
    assert_e2e_without_and_with_optimization(&modules, include_str!("adr0312_strings.txt"));
}

/// A division whose result nothing uses fails too.
#[test]
fn adr0312_i3_unused_divisions_by_zero_fail() {
    let source = "let z = Sys.opaque_identity 0\n\
                  let () = try let _ = 7 / z in print_string \"no\" with Division_by_zero -> print_string \"a\"\n\
                  let () = try ignore (7 mod z); print_string \"no\" with Division_by_zero -> print_string \"b\"\n\
                  let () = try ignore (7 / 0); print_string \"no\" with Division_by_zero -> print_string \"c\"\n";
    let modules = compile(source).expect("compile OCaml");
    assert_e2e_without_and_with_optimization(&modules, "abc");
}

#[test]
fn adr0312_i1_literals_outside_of_their_type_are_errors() {
    for (source, expected) in [
        (
            "let x = 4611686018427387905\n",
            "1:9: the literal `4611686018427387905` exceeds the range of the type `int`",
        ),
        (
            "let x =\n  - 0x8000000000000000\n",
            "2:5: the literal `0x8000000000000000` exceeds the range of the type `int`",
        ),
        (
            "let f = function 2147483649l -> 1 | _ -> 2\n",
            "1:18: the literal `2147483649l` exceeds the range of the type `int32`",
        ),
        (
            "let f = function -9223372036854775809L -> 1 | _ -> 2\n",
            "1:19: the literal `9223372036854775809L` exceeds the range of the type `int64`",
        ),
    ] {
        let error = compile(source).expect_err(source);
        assert!(error.contains(expected), "{error}");
    }
}
