//! E2E tests for round-2 F# stdlib/inference fixes discovered by Docker `.NET 10.0.405` testing.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_stops_after, assert_e2e_wasm_and_native};
use std::path::Path;

fn assert_prints(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn string_equals_static_and_instance_overloads() {
    assert_prints(
        r#"module Main

open System

let strEquals s1 s2 =
    String.Equals(s1, s2, StringComparison.InvariantCultureIgnoreCase)

let isTrueKeyword value =
    match value with
    | x when String.Equals("true", x, StringComparison.OrdinalIgnoreCase) -> true
    | _ -> false

[<EntryPoint>]
let main _ =
    let sNull: string = null
    let a = "Hello"
    let b = "hello"
    let c = "world"
    printfn "%b %b %b" (String.Equals(a, a)) (String.Equals(a, b)) (String.Equals(a, c))
    printfn "%b %b %b" (String.Equals(sNull, sNull)) (String.Equals(sNull, "")) (String.Equals("", sNull))
    printfn "%b %b" (System.String.Equals(a, b, System.StringComparison.OrdinalIgnoreCase)) (System.String.Equals(a, b, System.StringComparison.Ordinal))
    printfn "%b %b %b" (strEquals "Falco" "falco") (strEquals "Falco" "other") (isTrueKeyword "TrUe")
    printfn "%b %b" (String.Equals(a, b, StringComparison.CurrentCulture)) (String.Equals(a, b, StringComparison.CurrentCultureIgnoreCase))
    printfn "%b %b" (String.Equals(a, b, StringComparison.InvariantCulture)) (String.Equals(a, b, StringComparison.InvariantCultureIgnoreCase))
    printfn "%b %b %b" (a.Equals("Hello")) (a.Equals("hello")) (a.Equals("hello", StringComparison.OrdinalIgnoreCase))
    printfn "%b %b" (a.Equals("hello", StringComparison.Ordinal)) ("ABC".Equals("abc", StringComparison.InvariantCultureIgnoreCase))
    0
"#,
        "true false false\ntrue false false\ntrue false\ntrue false true\nfalse true\nfalse true\ntrue false true\nfalse true\n",
    );
}

#[test]
fn string_to_lower_and_upper_invariant() {
    assert_prints(
        r#"module Main

let parseBackend (s: string) =
    if isNull s then "null"
    else
        match s.ToLowerInvariant() with
        | "rzsql" -> "rz"
        | "sqlite" -> "sq"
        | "postgres" -> "pg"
        | _ -> "other"

[<EntryPoint>]
let main _ =
    let mixed = "Hello, World! 123"
    let empty = ""
    let lower = mixed.ToLowerInvariant()
    let upper = mixed.ToUpperInvariant()
    printfn "%s" lower
    printfn "%s" upper
    printfn "%s %s %s" ("AbC".ToLowerInvariant()) ("AbC".ToUpperInvariant()) (empty.ToLowerInvariant())
    printfn "%s %s %s %s" (parseBackend "SQLite") (parseBackend "POSTGRES") (parseBackend "unknown") (parseBackend null)
    0
"#,
        "hello, world! 123\nHELLO, WORLD! 123\nabc ABC \nsq pg other null\n",
    );
}

#[test]
fn seq_map_float_handles_concrete_and_polymorphic_sequences() {
    let source = r#"module Main

let inline sampleStatistics s =
    Seq.map float s
    |> Seq.toList

[<EntryPoint>]
let main _ =
    let ints = [ 1; 2; 3 ]
    let fromList = Seq.map float ints |> Seq.toList
    let fromPipe = seq { 4; 5; 6 } |> Seq.map float |> Seq.toList
    let fromFloats = Seq.map float [ 1.5; 2.5 ] |> Seq.toList
    printfn "%A" fromList
    printfn "%A" fromPipe
    printfn "%A" fromFloats
    0
"#;
    assert_prints(source, "[1.0; 2.0; 3.0]\n[4.0; 5.0; 6.0]\n[1.5; 2.5]\n");

    let inline_source = r#"module Main

let inline sampleStatistics s =
    Seq.map float s
    |> Seq.toList

[<EntryPoint>]
let main _ =
    printfn "%A" (sampleStatistics (seq { 1; 2; 3 }))
    0
"#;
    assert_prints(inline_source, "[1.0; 2.0; 3.0]\n");

    let stop_source = r#"module Main

let inline sampleStatistics s =
    Seq.map float s
    |> Seq.toList

let callPoly (s: seq<'a>) =
    sampleStatistics s

[<EntryPoint>]
let main _ =
    printfn "before"
    ignore (callPoly (seq { 1; 2; 3 }))
    printfn "after"
    0
"#;
    let modules =
        compile_program(&FRONTEND, &[(Path::new("Main.fs"), stop_source)]).expect("compile");
    assert_e2e_stops_after(
        &modules,
        "before\nMain.fs:4:13: cannot determine the type for `float`\n",
    );
}
