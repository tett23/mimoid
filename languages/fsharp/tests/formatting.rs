//! `string`, `%O` and `%A` write a value by its type.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)])
}

/// The texts follow the source of FSharp.Core.
#[test]
fn values_are_written_by_their_types() {
    let mods = compile(include_str!("formatting.fs")).expect("compile");
    assert_e2e_wasm_and_native(&mods, include_str!("formatting.txt"));
}

#[test]
fn a_value_whose_text_is_not_known_is_an_error() {
    for (line, expected) in [
        (
            "let f (x: 'a) = string x",
            "Main.fs:2:17: cannot determine the type for `string`",
        ),
        (
            "let f (x: obj) = printfn \"%A\" x",
            "Main.fs:2:18: unsupported `%A` of the type `obj`",
        ),
        (
            "let f (x: obj list) = string x",
            "Main.fs:2:23: unsupported `string` of the type `obj`",
        ),
        (
            "let f (x: Set<int option>) = printfn \"%A\" x",
            "Main.fs:2:30: unsupported `%A` of the type `Set (option int)`",
        ),
        (
            "let f (xs: int list) = printfn \"%20A\" xs",
            "Main.fs:2:24: unsupported width, precision or `0` of `%A` for the type `list int`",
        ),
        (
            "let f () = ignore (sprintf \"%A\")",
            "Main.fs:2:20: cannot determine the type for `%A`",
        ),
        (
            "type E = A = 1\nlet f (e: E) = string e",
            "Main.fs:3:16: unsupported `string` of the type `Main.E`",
        ),
        (
            "type private T = { X: int }\nlet private f (t: T) = printfn \"%A\" t",
            "Main.fs:3:24: unsupported `%A` of the type `Main.T`",
        ),
        (
            "type T =\n  { X: int }\n  override t.ToString() = \"t\"\nlet f (t: T) = printfn \"%O\" t",
            "Main.fs:5:16: unsupported `%O` of the type `Main.T`",
        ),
    ] {
        let source = format!("module Main\n{line}\n");
        assert_eq!(compile(&source).expect_err(line), expected);
    }
}
