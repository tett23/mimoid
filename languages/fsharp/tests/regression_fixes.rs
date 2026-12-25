//! Regression tests for ADR 0051, ADR 0056, and ADR 0063 edge cases in the F# frontend.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile_all(
    inputs: &[(&str, &str)],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let paths: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &paths)
}

#[test]
fn adr0051_i2_attributed_signature_members_are_no_code() {
    let sig = r#"namespace Lib

[<Class>]
type Widget =
    inherit obj
    [<Obsolete("use other")>]
    new: name:string -> Widget
    [<Experimental("preview")>]
    member Flag: bool with get, set
"#;
    let main = r#"module Main

[<EntryPoint>]
let main _ =
    printfn "%d" 42
    0
"#;
    let mods = compile_all(&[("Main.fs", main), ("Widget.fsi", sig)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n");
}

#[test]
fn adr0056_i2_adr0063_i3_nested_active_pattern_does_not_leak() {
    let src = r#"module Main

module Inner =
    let (|Tag|Other|) n = if n = 0 then Tag else Other

type Kind =
    | Tag of int
    | Other

[<EntryPoint>]
let main _ =
    let k = Tag 42
    let r =
        match k with
        | Tag v -> v
        | Other -> 0
    printfn "%d" r
    0
"#;
    let mods = compile_all(&[("Main.fs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n");
}

#[test]
fn adr0063_let_pattern_destructuring_and_let_in_expr() {
    let src = r#"module Main

let swapSum pair =
    let (a, b) = pair
    a * 10 + b

let structPairSum (s: struct (int * int)) =
    let struct (x, y) = s
    x + y

[<EntryPoint>]
let main _ =
    let p = (3, 7)
    let sp = struct (10, 32)
    let r1 = swapSum p
    let r2 = structPairSum sp
    let r3 = (let x = 20 in x + 22)
    let r4 = 0 + let x = 20 in x + 22
    printfn "%d" r1
    printfn "%d" r2
    printfn "%d" r3
    printfn "%d" r4
    0
"#;
    let mods = compile_all(&[("Main.fs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "37\n42\n42\n42\n");
}

#[test]
fn mutually_recursive_local_functions_pass_their_captures() {
    let src = "\
module Main
let f c =
    let rec a n = if n = 0 then c else b (n - 1)
    and b n = if n = 0 then c + 1 else a (n - 1)
    a 3

[<EntryPoint>]
let main argv =
    printfn \"%d\" (f 5)
    0
";
    let mods = compile_all(&[("Main.fs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "6\n");
}

#[test]
fn a_local_function_may_apply_itself_to_some_of_its_arguments() {
    let src = "\
module Main
let f d =
    let rec aux i u = if i >= d then u else (let g = aux (i + 1) in g (u + i))
    aux 0

[<EntryPoint>]
let main argv =
    printfn \"%d\" (f 4 10)
    0
";
    let mods = compile_all(&[("Main.fs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "16\n");
}

/// `precedence.txt` is what .NET SDK 8.0.428 prints for the program.
#[test]
fn operators_have_the_precedence_of_the_specification() {
    let mods = compile_all(&[("Main.fs", include_str!("precedence.fs"))]).expect("compile");
    assert_e2e_wasm_and_native(&mods, include_str!("precedence.txt"));
}

#[test]
fn records_of_other_files_are_made_and_read() {
    let shapes = "module Shapes

type Named = { Name: string; Size: int }
type Secret = private { Key: int }
let origin = { Name = \"o\"; Size = 7 }

module Inner =
  type Point = { X: int; Y: int }
  type Vector = { Y: int; X: int }
";
    let main = "module Main
open Shapes

type Local = { Size: int }

[<EntryPoint>]
let main _ =
  let s = { Size = 15; Name = \"a\" }
  printfn \"%s %d\" s.Name s.Size
  printfn \"%s %d\" origin.Name origin.Size
  let l = { Size = 3 }
  printfn \"%d\" l.Size
  let p = { Inner.X = 1; Inner.Y = 2 }
  printfn \"%d %d\" p.X p.Y
  let q = { Inner.Point.X = 3; Inner.Point.Y = 4 }
  printfn \"%d %d\" q.X q.Y
  let t = { Shapes.Named.Name = \"b\"; Size = 5 }
  printfn \"%s %d\" t.Name t.Size
  0
";
    let expected = "a 15\no 7\n3\n1 2\n3 4\nb 5\n";
    let mods = compile_all(&[("Main.fs", main), ("Shapes.fs", shapes)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn a_private_record_of_another_file_is_not_made() {
    let shapes = "module Shapes

type Secret = private { Key: int }
";
    let main = "module Main
open Shapes

[<EntryPoint>]
let main _ =
  let s = { Key = 1 }
  0
";
    let error = compile_all(&[("Main.fs", main), ("Shapes.fs", shapes)]).expect_err("private");
    assert_eq!(error, "Main.fs:6:11: unresolved name `Key`");
}
