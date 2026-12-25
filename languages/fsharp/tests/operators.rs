//! The operators of F#: the operations that the types of the operands choose, the operators that
//! a program defines, and the errors for the others.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(files: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let files: Vec<(&Path, &str)> = files.iter().map(|&(p, s)| (Path::new(p), s)).collect();
    compile_program(&FRONTEND, &files)
}

#[track_caller]
fn assert_error(line: &str, expected: &str) {
    let source = format!("module Main\n{line}\n");
    let error = compile(&[("Main.fs", &source)]).expect_err(line);
    assert_eq!(error, expected);
}

/// The values follow the F# specification (4.4.2, 6.5.1 and 18.2) and IEEE 754.
#[test]
fn operators_have_the_meaning_of_the_specification() {
    let mods = compile(&[("Main.fs", include_str!("operators.fs"))]).expect("compile");
    assert_e2e_wasm_and_native(&mods, include_str!("operators.txt"));
}

#[test]
fn operators_of_other_files_are_called() {
    let ops = "module Ops\nlet (+.) a b = a - b\nlet (+) a b = a * b\n";
    let main = "module Main
open Ops

[<EntryPoint>]
let main _ =
  printfn \"%d\" (9 +. 2)
  printfn \"%d\" (9 + 2)
  printfn \"%d\" (9 - 2)
  0
";
    let mods = compile(&[("Main.fs", main), ("Ops.fs", ops)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "7\n18\n7\n");
}

#[test]
fn operators_without_an_operation_for_the_type_are_errors() {
    assert_error(
        "let f (x: float) = x &&& 1.0",
        "Main.fs:2:22: unsupported operator `&&&` for the type `float`",
    );
    assert_error(
        "let f () = 2 ** 3",
        "Main.fs:2:14: unsupported operator `**` for the type `int`",
    );
    assert_error(
        "let f (x: bool) = ~~~x",
        "Main.fs:2:19: unsupported operator `~~~` for the type `bool`",
    );
    assert_error(
        "let f (x: int list) = x + x",
        "Main.fs:2:25: unsupported operator `+` for the type `list int`",
    );
}

#[test]
fn operators_on_values_of_an_undetermined_type_are_errors() {
    assert_error(
        "let inline f x y = x &&& y",
        "Main.fs:2:22: cannot determine the type for `&&&`",
    );
}

#[test]
fn undefined_operators_are_errors() {
    assert_error(
        "let f x = x |||> x",
        "Main.fs:2:13: unresolved name `(|||>)`",
    );
    assert_error("let f x = !x", "Main.fs:2:11: unresolved name `(!)`");
    assert_error(
        "let f x = x +. 1\nlet (+.) a b = a - b",
        "Main.fs:2:13: unresolved name `(+.)`",
    );
}

#[test]
fn overloaded_operators_of_a_type_are_errors() {
    assert_error(
        "type V =
  { X: int }
  static member (*) (a: V, k: int) = { X = a.X * k }
  static member (*) (a: V, b: V) = { X = a.X * b.X }",
        "Main.fs:5:17: unsupported overloaded operator `(*)`",
    );
}
