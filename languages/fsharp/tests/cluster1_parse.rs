//! Regression tests for Cluster 1 F# EOF-reported parse errors:
//! implicit-`in` `let` blocks inside `lazy`, `&&`, and `<-` expressions.

use mimoid_fsharp::lower::{FRONTEND, parse};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn lazy_accepts_implicit_let_block() {
    let source = r#"namespace FsCheck
module private Testable =
    let internal testableTC =
        (lazy
            let empty = 1
            empty + 2).Force()
"#;
    parse(source).expect("parse lazy implicit let block");
}

#[test]
fn lazy_rejects_unindented_following_let() {
    let source = r#"module Main
let f () =
    let x = lazy
    let y = 1
    y
"#;
    assert!(
        parse(source).is_err(),
        "lazy must not swallow an unindented sibling let"
    );
}

#[test]
fn infix_and_accepts_same_column_implicit_let_block() {
    let source = r#"namespace DiffSharp
module rec Shape =
    let canExpand (oldShape: int[]) (newShape: int[]) =
        newShape.Length >= oldShape.Length &&
        let trim = newShape.Length - oldShape.Length
        newShape.[0..trim-1] |> Array.forall (fun m -> m >= 1)
            && (oldShape, newShape.[trim..]) ||> Array.forall2 (fun n m -> n = 1 || n = m)
"#;
    parse(source).expect("parse && implicit let block");
}

#[test]
fn assign_accepts_implicit_let_block() {
    let source = r#"module Main
let run (xs: int array) =
    xs.[0] <-
        // translate request into pseudo + regular values
        let a = 1
        let b = 2
        a + b
    xs.[0]
"#;
    parse(source).expect("parse <- implicit let block");
}

#[test]
fn implicit_let_in_and_and_assign_rejects_dedented_following_let() {
    let bad_and = r#"module Main
let f () =
    true &&
    let x = 1
let y = 2
"#;
    assert!(
        parse(bad_and).is_err(),
        "dedented let must not be swallowed by && let"
    );

    let bad_assign = r#"module Main
let f (xs: int array) =
    xs.[0] <-
        let x = 1
let y = 2
"#;
    assert!(
        parse(bad_assign).is_err(),
        "dedented let must not be swallowed by <- let"
    );
}

#[test]
fn implicit_let_in_and_and_assign_runs_e2e() {
    let source = r#"module Main
[<EntryPoint>]
let main _ =
    let ok =
        true &&
        let x = 2
        x = 2
    let mutable acc = 0
    acc <-
        let a = 10
        let b = 32
        a + b
    printfn "%b %d" ok acc
    0
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, "true 42\n");
}

#[test]
fn lazy_implicit_let_block_runs_e2e() {
    let source = r#"module Main
[<EntryPoint>]
let main _ =
    let v =
        (lazy
            let a = 19
            let b = 23
            a + b).Force()
    printfn "%d" v
    0
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, "42\n");
}
