//! ADR 0080: the constructor of a base class that an abbreviation names.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn adr0080_i2_the_base_is_named_by_an_abbreviation() {
    let source = r#"module Main
open System
type private A = Attribute
type private S = System.Attribute
type private T = A
type MarkerAttribute(name: string) =
    inherit A()
    member _.Name = name
type OtherAttribute() =
    inherit S()
    member _.N = 2
type ThirdAttribute() =
    inherit T()
    member _.N = 3
type Base(x: int) =
    member _.X = x
type B = Base
type Derived(y: int) =
    inherit B(y + 1)
    member _.Y = y
printfn "%s %d %d" (MarkerAttribute("m").Name) (OtherAttribute().N) (ThirdAttribute().N)
let d = Derived(4)
printfn "%d %d" d.X d.Y
let b = d :> Base
printfn "%d" b.X
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, "m 2 3\n5 4\n5\n");
}

#[test]
fn adr0080_i2_an_abbreviation_of_an_unknown_type_is_not_a_base() {
    let source = "module Main\nopen System\ntype A = Random\ntype T() =\n    inherit A()\n";
    let error = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)])
        .expect_err("the base is unknown");
    let expected = "Main.fs:5:5: unsupported member of a type: a base class";
    assert!(error.contains(expected), "{error}");
}
