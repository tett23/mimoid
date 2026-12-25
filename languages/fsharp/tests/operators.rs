//! The operators, the constants and the patterns of F#: the operations that the types of the
//! operands choose, the operators that a program defines, the values of the literals, the values
//! that a pattern takes, and the errors for the others.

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

/// The values follow the F# specification (3.8) and `lex.fsl` of the F# compiler.
#[test]
fn constants_have_the_value_of_their_type() {
    let mods = compile(&[("Main.fs", include_str!("constants.fs"))]).expect("compile");
    assert_e2e_wasm_and_native(&mods, include_str!("constants.txt"));
}

#[test]
fn constants_outside_their_type_are_errors() {
    assert_error(
        "let x = 2147483648",
        "Main.fs:2:9: `2147483648` is outside the range of `int`",
    );
    assert_error(
        "let f x = match x with 300uy -> 1 | _ -> 2",
        "Main.fs:2:24: `300uy` is outside the range of `byte`",
    );
    assert_error(
        "type E = A = 256uy",
        "Main.fs:2:14: `256uy` is outside the range of `byte`",
    );
    assert_error("let x = 1.5m", "Main.fs:2:9: unsupported constant `1.5m`");
}

#[test]
fn type_tests_without_a_known_result_are_errors() {
    assert_error(
        "let f (x: obj) = x :? string",
        "Main.fs:2:23: unsupported type test `:? string`: \
         the type of the value is not known at compile time",
    );
}

/// The values follow the F# specification (7 and 6.9.21) and the message of
/// `MatchFailureException` in FSharp.Core.
#[test]
fn patterns_take_the_values_of_the_specification() {
    let mods = compile(&[("Main.fs", include_str!("patterns.fs"))]).expect("compile");
    assert_e2e_wasm_and_native(&mods, include_str!("patterns.txt"));
}

#[test]
fn patterns_that_are_not_matched_are_errors() {
    assert_error(
        "type R = { X: int }\nlet f r = match r with { Y = 1 } -> 1 | _ -> 2",
        "Main.fs:3:24: no record type has all these fields",
    );
    assert_error(
        "[<Literal>]\nlet A = 1 + 2\nlet f x = match x with A -> 1 | _ -> 2",
        "Main.fs:4:24: unsupported pattern `A`",
    );
    assert_error(
        "let f x = match x with \"a\"B -> 1 | _ -> 2",
        "Main.fs:2:24: unsupported pattern `\"a\"B`",
    );
}

#[test]
fn type_test_patterns_without_a_known_result_are_errors() {
    assert_error(
        "let f (x: obj) = match x with :? string -> 1 | _ -> 2",
        "Main.fs:2:34: unsupported type test `:? string`: \
         the type of the value is not known at compile time",
    );
    assert_error(
        "let f () = try 1 with :? System.IO.IOException -> 2",
        "Main.fs:2:26: unsupported type test `:? System.IO.IOException`: \
         the type of the value is not known at compile time",
    );
}

#[test]
fn casts_to_a_type_that_is_not_known_are_errors() {
    assert_error(
        "let f (x: obj) = x :?> string",
        "Main.fs:2:24: unsupported cast `:?> string`: \
         the type of the value is not known to be the same at compile time",
    );
    assert_error(
        "let f (x: obj) : string = downcast x",
        "Main.fs:2:27: unsupported cast `downcast`",
    );
}

/// The values are those of IEEE 754 for numbers of 32 bits.
#[test]
fn float32_operations_round_to_32_bits() {
    let mods = compile(&[("Main.fs", include_str!("float32.fs"))]).expect("compile");
    assert_e2e_wasm_and_native(&mods, include_str!("float32.txt"));
}

#[test]
fn unsupported_float32_operations_are_errors() {
    assert_error(
        "let f (x: float32) = x ** 2.0f",
        "Main.fs:2:24: unsupported operator `**` for the type `float32`",
    );
    assert_error(
        "let f (x: int64) = float32 x",
        "Main.fs:2:20: unsupported operator `float32` for the type `int64`",
    );
    assert_error(
        "let f (x: float32) = string x",
        "Main.fs:2:22: unsupported `string` of a `float32`",
    );
    assert_error(
        "let f (x: float32) = printfn \"%A\" x",
        "Main.fs:2:22: unsupported `%A` of a `float32`",
    );
}

#[test]
fn redefined_lazy_operators_are_errors() {
    assert_error(
        "let (&&) a b = a\nlet f x = x && x",
        "Main.fs:3:13: unsupported redefinition of the operator `&&`",
    );
    assert_error(
        "let (||) a b = a\nlet f x = x || x",
        "Main.fs:3:13: unsupported redefinition of the operator `||`",
    );
}

#[test]
fn undefined_operators_are_errors() {
    assert_error(
        "let f x = x |||> x",
        "Main.fs:2:13: unresolved name `(|||>)`",
    );
    assert_error("let f x = !!x", "Main.fs:2:11: unresolved name `(!!)`");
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
