//! ADR 0326: type parameters that the head of an F# binding or member writes. The `.txt` files are
//! what .NET SDK 8.0.428 prints for the programs of the same name.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

fn compile(main: &str, others: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let main = (Path::new("Main.fs"), main);
    let others = others.iter().map(|&(name, text)| (Path::new(name), text));
    let files: Vec<_> = std::iter::once(main).chain(others).collect();
    compile_program(&FRONTEND, &files)
}

fn assert_prints(main: &str, others: &[(&str, &str)], expected: &str) {
    let modules = compile(main, others).expect("compile F#");
    assert_e2e_without_and_with_optimization(&modules, expected);
}

#[test]
fn adr0326_i1_functions_and_members_with_type_parameters() {
    assert_prints(
        include_str!("adr0326_functions.fs"),
        &[],
        include_str!("adr0326_functions.txt"),
    );
}

#[test]
fn adr0326_i2_written_types_apply_in_order() {
    assert_prints(
        include_str!("adr0326_types.fs"),
        &[],
        include_str!("adr0326_types.txt"),
    );
    let lib = "module Lib\nlet swap<'a, 'b> (x: 'a) (y: 'b) = (y, x)\n";
    let main = "module Main\nprintfn \"%A\" (Lib.swap<int, string> 1 \"a\")\n";
    assert_prints(main, &[("Lib.fs", lib)], "(\"a\", 1)\n");
}

#[test]
fn adr0326_i3_values_with_type_parameters_run_each_time() {
    assert_prints(
        include_str!("adr0326_values.fs"),
        &[],
        include_str!("adr0326_values.txt"),
    );
}

#[test]
fn adr0326_i4_misplaced_type_parameters_are_errors() {
    let misplaced =
        "explicit type parameters are only allowed on the bindings of a module and on members";
    for (source, place) in [
        ("let g () =\n    let f<'T> (x: 'T) = x\n    f 1\n", "3:9"),
        (
            "let g () =\n    let rec f<'T> (x: 'T) = x\n    f 1\n",
            "3:13",
        ),
        ("let g () =\n    let e<'T> : 'T list = []\n    e\n", "3:9"),
        (
            "let g x = async {\n    let f<'T> (x: 'T) = x\n    return f x }\n",
            "3:9",
        ),
    ] {
        let error = compile(&format!("module Main\n{source}"), &[]).expect_err(source);
        assert_eq!(error, format!("Main.fs:{place}: {misplaced}"));
    }
    let swap = "module Main\nlet swap<'a, 'b> (x: 'a) (y: 'b) = (y, x)\n\
                type T() =\n    member _.Id<'a>(x: 'a) = x\n    static member Two<'a>(x: 'a) = [x]\n\
                let use1 (t: T) =\n    ";
    for (call, expected) in [
        (
            "swap<int> 1 2",
            "7:5: `swap` takes 2 type arguments, but 1 is written",
        ),
        (
            "swap<int, int, int> 1 2",
            "7:5: `swap` takes 2 type arguments, but 3 are written",
        ),
        (
            "t.Id<int, int>(1)",
            "7:6: `Id` takes 1 type argument, but 2 are written",
        ),
        (
            "T.Two<int, int>(1)",
            "7:5: `Two` takes 1 type argument, but 2 are written",
        ),
    ] {
        let error = compile(&format!("{swap}{call}\n"), &[]).expect_err(call);
        assert_eq!(error, format!("Main.fs:{expected}"));
    }
}
