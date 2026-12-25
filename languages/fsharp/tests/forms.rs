//! `function`, `new`, `try ... finally` and the records that `with` copies.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)])
}

/// The values follow the F# specification.
#[test]
fn the_forms_have_the_values_of_the_specification() {
    let mods = compile(include_str!("forms.fs")).expect("compile");
    assert_e2e_wasm_and_native(&mods, include_str!("forms.txt"));
}

#[test]
fn a_class_that_the_inputs_do_not_define_is_an_error() {
    let source = "module Main\nlet f () = new StringBuilder(1)\n";
    let error = compile(source).expect_err("a class of .NET");
    assert_eq!(error, "Main.fs:2:12: unresolved name `StringBuilder`");
}

/// `A.B` is the field `B` of the type `A` or that of the field `A`.
#[test]
fn a_copy_that_changes_a_field_of_a_field_or_of_a_type_is_an_error() {
    let source = "module Main
type A = { B: int }
type C = { A: A }
let f c = { c with A.B = 1 }
";
    let error = compile(source).expect_err("a field of a field");
    let expected = "Main.fs:4:11: unsupported expression `{ c with A.B = 1 }`";
    assert_eq!(error, expected);
}

#[test]
fn braces_with_nothing_inside_are_an_error() {
    for body in ["{ }", "{}"] {
        let error = compile(&format!("module Main\nlet f () = {body}\n")).expect_err(body);
        assert!(error.starts_with("Main.fs:2:"), "{error}");
    }
}
