//! ADR 0303: the text of the floating point numbers of F#.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn check(source: &str, expected: &str) {
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile F#");
    assert_e2e_wasm_and_native(&mods, expected);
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
  try printfn "%s" (sprintf "%*d" -5 42) with e -> printfn "%s" e
  printfn "%s|%s|%s" (string 1e-5) (string (0.1 + 0.2)) (string 7)
  printfn "%A|%.0f|%5.1f%%" (0.1 + 0.2) 2.5 12.5
  0
"#,
        "totalWidth ('-5') must be a non-negative value. (Parameter 'totalWidth')\n\
         Actual value was -5.\n\
         1E-05|0.30000000000000004|7\n0.3|2| 12.5%\n",
    );
}
