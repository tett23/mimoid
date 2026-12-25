//! ADR 0329: the arguments outside of a collection and the signs at the start of a line. The
//! expected outputs are those of .NET SDK 8.0.428, where `Errors.fs` is
//! `let message (e: exn) = e.Message`.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

const ERRORS: &str = "module Errors\nlet message (e: exn) = e.Message\n";

fn assert_prints(main: &str, expected: &str) {
    let files = [
        (Path::new("Main.fs"), main),
        (Path::new("Errors.fs"), ERRORS),
    ];
    let modules = compile_program(&FRONTEND, &files).expect("the program compiles");
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn adr0329_i1_i2_arguments_outside_of_a_collection_are_exceptions() {
    assert_prints(
        include_str!("adr0329_arguments.fs"),
        include_str!("adr0329_arguments.txt"),
    );
}

/// .NET adds the arguments, which overflows, and throws an exception about the size of an array.
#[test]
fn adr0329_i1_a_large_count_is_outside_of_the_array() {
    assert_prints(
        r#"module Main
open Errors

[<EntryPoint>]
let main _ =
  try
    printfn "%A" (Array.sub [| 1; 2; 3 |] 1 2147483647)
  with e -> printfn "%s" (message e)
  0
"#,
        "The index is outside the legal range.\n\
         count = 2147483647, array.Length = 3 (Parameter 'count')\n",
    );
}

#[test]
fn adr0329_i3_blit_copies_all_or_nothing() {
    assert_prints(
        include_str!("adr0329_writes.fs"),
        include_str!("adr0329_writes.txt"),
    );
}

#[test]
fn adr0329_i4_a_sign_at_the_column_of_the_items_starts_an_item() {
    assert_prints(
        include_str!("adr0329_signs.fs"),
        include_str!("adr0329_signs.txt"),
    );
}
