//! The functions of the library that add or compare the items of a collection.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)])
}

/// The values follow the F# specification and the source of FSharp.Core.
#[test]
fn the_types_of_the_items_choose_the_operations() {
    let mods = compile(include_str!("library.fs")).expect("compile");
    assert_e2e_wasm_and_native(&mods, include_str!("library.txt"));
}

#[test]
fn an_operation_that_is_not_known_is_an_error() {
    for (line, expected) in [
        (
            "let inline f xs = List.sum xs",
            "Main.fs:2:19: cannot determine the type for `List.sum`",
        ),
        (
            "let f () = List.sum [ 1UL ]",
            "Main.fs:2:12: unsupported operator `List.sum` for the type `uint64`",
        ),
        (
            "let f () = Set.ofList [ \"a\" ]",
            "Main.fs:2:12: unsupported operator `Set.ofList` for the type `string`",
        ),
    ] {
        let source = format!("module Main\n{line}\n");
        assert_eq!(compile(&source).expect_err(line), expected);
    }
}

/// A module of the inputs takes the place of the module of the library with its name.
#[test]
fn a_module_of_the_inputs_is_not_the_library() {
    let list = "module List\nlet sum (xs: string) = xs\n";
    let main = "module Main
[<EntryPoint>]
let main _ =
  printfn \"%s\" (List.sum \"mine\")
  0
";
    let inputs = [(Path::new("List.fs"), list), (Path::new("Main.fs"), main)];
    let mods = compile_program(&FRONTEND, &inputs).expect("compile");
    assert_e2e_wasm_and_native(&mods, "mine\n");
}
