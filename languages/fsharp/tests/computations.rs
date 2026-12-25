//! Computation expressions, and the lists and arrays with items like `for` and `a .. b`.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)])
}

/// The values follow the F# specification (6.3.10 to 6.3.13).
#[test]
fn the_items_of_a_computation_expression_are_calls_of_the_builder() {
    let mods = compile(include_str!("computations.fs")).expect("compile");
    assert_e2e_wasm_and_native(&mods, include_str!("computations.txt"));
}

#[test]
fn a_builder_without_a_member_that_an_item_needs_is_an_error() {
    let source = "module Main
type B() =
  member _.Return(x) = x
let b = B()
let f () = b { let! x = 1 in return x }
";
    let error = compile(source).expect_err("a builder without `Bind`");
    let expected = "Main.fs:5:12: the builder has no member `Bind` for this use";
    assert_eq!(error, expected);
}

#[test]
fn items_without_a_lowering_are_errors() {
    for (line, expected) in [
        // Without `for` and the like, each expression is an element (as in .NET, FS0001).
        (
            "let f () = [ printfn \"a\"; 7 ]",
            "Main.fs:2:27: the type of the element is not the type of the elements before it",
        ),
        (
            "let f () = [| 7; () |]",
            "Main.fs:2:18: the type of the element is not the type of the elements before it",
        ),
        (
            "let f () = [ while true do yield 1 ]",
            "Main.fs:2:14: unsupported expression `while true do yield 1`",
        ),
        (
            "let f g = async { use! x = g in return x }",
            "Main.fs:2:19: unsupported expression `use! x = g`",
        ),
        (
            "let f () = [ 1.0 .. 2.0 ]",
            "Main.fs:2:14: unsupported operator `..` for the type `float`",
        ),
    ] {
        let source = format!("module Main\n{line}\n");
        assert_eq!(compile(&source).expect_err(line), expected);
    }
}
