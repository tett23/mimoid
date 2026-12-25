//! ADR 0312: the width of the integers of F#, `bigint`, the division by zero, the index outside of
//! a collection, and the numbers that strings write.
//!
//! The expected outputs are those of .NET SDK 8.0.428 on aarch64, where `Errors.fs` is
//! `let message (e: exn) = e.Message`: an exception of mimoid is its message.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_without_and_with_optimization,
};
use std::path::Path;

const ERRORS: &str = "module Errors\nlet message (e: exn) = e.Message\n";

fn compile(main: &str) -> Result<Vec<FrontendCoreModule>, String> {
    let files = [
        (Path::new("Main.fs"), main),
        (Path::new("Errors.fs"), ERRORS),
    ];
    compile_program(&FRONTEND, &files)
}

#[test]
fn adr0312_i1_i3_integers_wrap_at_their_width_and_fail_as_in_dotnet() {
    let modules = compile(include_str!("adr0312_integers.fs")).expect("compile F#");
    assert_e2e_without_and_with_optimization(&modules, include_str!("adr0312_integers.txt"));
}

/// Writes through the places of ADR 0316 look at the index too.
#[test]
fn adr0312_i3_writes_outside_of_an_array_fail_as_in_dotnet() {
    let modules = compile(include_str!("adr0312_writes.fs")).expect("compile F#");
    assert_e2e_without_and_with_optimization(&modules, include_str!("adr0312_writes.txt"));
}

#[test]
fn adr0312_i2_bigint_is_exact() {
    let modules = compile(include_str!("adr0312_bigint.fs")).expect("compile F#");
    assert_e2e_without_and_with_optimization(&modules, include_str!("adr0312_bigint.txt"));
}

#[test]
fn adr0312_i4_strings_are_read_as_dotnet_reads_them() {
    let modules = compile(include_str!("adr0312_strings.fs")).expect("compile F#");
    assert_e2e_without_and_with_optimization(&modules, include_str!("adr0312_strings.txt"));
}

/// F# has no such operation, so the program is wrong, and no value takes the place of the result.
#[test]
fn adr0312_i1_operations_that_no_type_has_are_errors() {
    for (line, expected) in [
        (
            "let f (x: bool) = int x",
            "Main.fs:2:19: unsupported operator `int` for the type `bool`",
        ),
        (
            "let f (x: bigint) = x &&& 1I",
            "Main.fs:2:23: unsupported operator `&&&` for the type `bigint`",
        ),
        (
            "let f (s: string) = bigint s",
            "Main.fs:2:21: unsupported operator `bigint` for the type `string`",
        ),
        (
            "let f x = match x with 1I -> 2 | _ -> 3",
            "Main.fs:2:24: unsupported pattern `1I`",
        ),
        (
            "let f (m: Map<int, int>) = m.[1]",
            "Main.fs:2:29: unsupported index of a value that is not an array, a string or a list",
        ),
    ] {
        let error = compile(&format!("module Main\n{line}\n")).expect_err(line);
        assert_eq!(error, expected);
    }
}

/// The width is not guessed where the type is not known (ADR 0303, 5).
#[test]
fn adr0312_i1_arithmetic_of_an_unknown_type_stops() {
    let main = "module Main

let unknown f = f f

[<EntryPoint>]
let main _ =
  printfn \"before\"
  let n = unknown id + unknown id
  printfn \"after\"
  0
";
    let modules = compile(main).expect("compile F#");
    let expected = "before\nMain.fs:8:22: cannot determine the type for `+`\n";
    assert_e2e_stops_after(&modules, expected);
}
