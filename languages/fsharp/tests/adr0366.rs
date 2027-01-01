use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

#[test]
fn adr0366_i1_i3_a1_inherits_readable_members() {
    let source = r#"module Main
type IBase =
    abstract Value : int
type IDerived =
    inherit IBase
    abstract Other : int
type C() =
    interface IDerived with
        member _.Value = 3
        member _.Other = 4
let x = C() :> IDerived
let b = x :> IBase
printfn "%d %d" (x.Value + x.Other) b.Value
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "7 3\n");
}

#[test]
fn adr0366_i1_i2_a2_resolves_source_interfaces() {
    let library = r#"module Interfaces
type IBase<'a> =
    abstract Value : 'a
type ILeft =
    inherit IBase<int>
type IRight =
    inherit IBase<int>
type IJoin =
    inherit ILeft
    inherit IRight
"#;
    let main = r#"module Main
open Interfaces
let x = { new IJoin with member _.Value = 5 }
printfn "%d" x.Value
"#;
    let modules = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.fs"), main),
            (Path::new("Interfaces.fs"), library),
        ],
    )
    .expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "5\n");
}

#[test]
fn adr0366_i1_a2_matches_same_name_by_arity() {
    let source = r#"module Main
type I =
    abstract A : int
type I<'T> =
    inherit I
    abstract B : 'T
let x = { new I<int> with
            member _.A = 2
            member _.B = 3 }
printfn "%d %d" x.A x.B
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "2 3\n");
}
