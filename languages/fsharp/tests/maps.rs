//! `Map` and `Set` keep their items in the order of the keys.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)])
}

/// The values follow the source of FSharp.Core.
#[test]
fn maps_and_sets_are_in_the_order_of_their_keys() {
    let mods = compile(include_str!("maps.fs")).expect("compile");
    assert_e2e_wasm_and_native(&mods, include_str!("maps.txt"));
}

#[test]
fn a_map_or_a_set_whose_operation_is_not_known_is_an_error() {
    for (line, expected) in [
        (
            "let f (xs: 'a list) = Set.ofList xs",
            "Main.fs:2:23: cannot determine the type for `Set.ofList`",
        ),
        (
            "let f (s: Set<int list>) = printfn \"%A\" s",
            "Main.fs:2:28: unsupported `%A` of a map or a set with the type `list int` inside",
        ),
        (
            "let f (m: Map<int, int>) = for x in m do printfn \"one\"",
            "Main.fs:2:37: unsupported collection of the type `Map`",
        ),
    ] {
        let source = format!("module Main\n{line}\n");
        assert_eq!(compile(&source).expect_err(line), expected);
    }
}
