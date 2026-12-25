//! ADR 0303: the types that the inference finds choose the operations of F#, and the text of its
//! floating point numbers.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(files: &[(&str, &str)]) -> Vec<FrontendCoreModule> {
    let files: Vec<(&Path, &str)> = files.iter().map(|&(p, s)| (Path::new(p), s)).collect();
    compile_program(&FRONTEND, &files).expect("compile F#")
}

/// The expected output is that of .NET SDK 8.0.428 (`dotnet run`).
#[test]
fn adr0303_i1_values_keep_their_type_through_generic_positions() {
    assert_e2e_wasm_and_native(
        &compile(&[("Main.fs", include_str!("adr0303_types.fs"))]),
        include_str!("adr0303_types.txt"),
    );
}

/// The types of a file reach the files that use it, in any order of the inputs.
#[test]
fn adr0303_i1_types_cross_files() {
    let main = "module Main
open Shapes

[<EntryPoint>]
let main _ =
  printfn \"%b\" (sizeOf named + size (Box 2.0) = 3.5)
  printfn \"%b\" (Box 2.0 = Box 2.0)
  printfn \"%b\" (Units.scale 1.5 = 3.0)
  0
";
    let shapes = "module Shapes

type Shape = Box of float | Dot
type Named = { Name: string; Size: float }

let named = { Name = \"a\"; Size = 1.5 }
let sizeOf n = n.Size
let size s = match s with Box x -> Units.scale x / 2.0 | Dot -> 0.0
";
    let units = "module Units

let scale x = x * 2.0
";
    let expected = "true\ntrue\ntrue\n";
    let (m, s, u) = (
        ("Main.fs", main),
        ("Shapes.fs", shapes),
        ("Units.fs", units),
    );
    assert_e2e_wasm_and_native(&compile(&[m, s, u]), expected);
    assert_e2e_wasm_and_native(&compile(&[m, u, s]), expected);
}

/// The types here do not unify or are not known, and the program still compiles and runs.
#[test]
fn adr0303_i4_a_failed_unification_does_not_reject_the_program() {
    let source = "module Main

let mixed (x: int) = if x > 0 then \"a\" else 1
let wrong (s: string) = s * 2
let selfApplied f = f f
let choose b = if b then mixed 1 else mixed 0

[<EntryPoint>]
let main _ =
  let n = List.length [ 1; 2 ] + 1
  printfn \"%d\" n
  0
";
    assert_e2e_wasm_and_native(&compile(&[("Main.fs", source)]), "3\n");
}

fn check(source: &str, expected: &str) {
    assert_e2e_wasm_and_native(&compile(&[("Main.fs", source)]), expected);
}

/// `adr0303_floats.txt` is what `dotnet fsi` of .NET SDK 8.0.428 prints for the program with
/// `CultureInfo.InvariantCulture`.
#[test]
fn adr0303_i2_floats_print_as_in_dotnet() {
    check(
        include_str!("adr0303_floats.fs"),
        include_str!("adr0303_floats.txt"),
    );
}

#[test]
fn adr0303_i2_a_negative_width_is_an_exception() {
    check(
        r#"module Main

[<EntryPoint>]
let main _ =
  try printfn "%s" (sprintf "%*d" -5 42) with e -> printfn "%s" e.Message
  printfn "%s|%s|%s" (string 1e-5) (string (0.1 + 0.2)) (string 7)
  printfn "%A|%.0f|%5.1f%%" (0.1 + 0.2) 2.5 12.5
  0
"#,
        "totalWidth ('-5') must be a non-negative value. (Parameter 'totalWidth')\n\
         Actual value was -5.\n\
         1E-05|0.30000000000000004|7\n0.3|2| 12.5%\n",
    );
}
