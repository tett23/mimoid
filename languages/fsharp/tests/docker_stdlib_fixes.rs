//! E2E tests for F# stdlib/BCL fixes discovered by live `docker-cgroup2-none` suite testing.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn unchecked_defaultof_produces_dotnet_defaults() {
    assert_prints(
        r#"module Main

let inline zero<'T> () =
    let mutable v = Unchecked.defaultof< ^T>
    v

[<EntryPoint>]
let main _ =
    let i = Unchecked.defaultof<int>
    let i2 = Operators.Unchecked.defaultof<int>
    let i3 = Microsoft.FSharp.Core.Operators.Unchecked.defaultof<int>
    let f = Unchecked.defaultof<float>
    let f32 = Unchecked.defaultof<float32>
    let f_inferred: float = Unchecked.defaultof<_>
    let b = Unchecked.defaultof<bool>
    let s = Unchecked.defaultof<string>
    let opt = Unchecked.defaultof<int option>
    let vopt = Unchecked.defaultof<int voption>
    let o = Unchecked.defaultof<obj>
    let mutable m = Unchecked.defaultof<int>
    m <- 7
    printfn "%d %d %d" i i2 i3
    printfn "%g %g %g" f f32 f_inferred
    printfn "%b" b
    printfn "%b %b %b" (s = null) (String.IsNullOrEmpty s) (isNull s)
    printfn "%b %b %b" (opt = None) (vopt = ValueNone) (isNull o)
    printfn "%d %d" m (zero<int> ())
    0
"#,
        "0 0 0\n0 0 0\nfalse\ntrue true true\ntrue true true\n7 0\n",
    );
}

#[test]
fn is_null_checks_strings_objects_options_and_classes() {
    assert_prints(
        r#"module Main

[<AllowNullLiteral>]
type Box() =
    member _.Tag = 1

[<EntryPoint>]
let main _ =
    let sNull: string = null
    let oNull: obj = null
    let oZero: obj = box 0
    let oStr: obj = box "hi"
    let optNone: int option = None
    let optSome: int option = Some 1
    let bNull: Box = null
    let bLive = Box()
    let filtered = [ "a"; null; "b" ] |> List.filter (not << isNull)
    printfn "%b %b %b" (isNull sNull) (isNull "") (isNull "hi")
    printfn "%b %b %b" (isNull oNull) (isNull oZero) (isNull oStr)
    printfn "%b %b" (isNull optNone) (isNull optSome)
    printfn "%b %b" (isNull bNull) (isNull bLive)
    printfn "%s" (String.concat "," filtered)
    0
"#,
        "true false false\ntrue false false\ntrue false\ntrue false\na,b\n",
    );
}

#[test]
fn sqrt_handles_float_float32_nan_and_first_class_use() {
    assert_prints(
        r#"module Main

[<EntryPoint>]
let main _ =
    let neg = sqrt -1.0
    let roots = [ 4.0; 9.0; 16.0 ] |> List.map sqrt |> List.map string
    printfn "%g %g %g" (sqrt 9.0) (sqrt 0.0) (sqrt 0.25)
    printfn "%g %b" (sqrt 9.0f) (neg <> neg)
    printfn "%s" (String.concat "," roots)
    0
"#,
        "3 0 0.5\n3 true\n2,3,4\n",
    );
}

#[test]
fn string_join_supports_common_overloads_and_null_handling() {
    assert_prints(
        r#"module Main

[<EntryPoint>]
let main _ =
    let pair = ("|", [ "a"; "b" ])
    let arr = [| "a"; "b"; "c"; "d" |]
    let withNull: string array = [| "a"; null; "b" |]
    let empty: string array = [||]
    printfn "%s" (String.Join(", ", [ "a"; "b"; "c" ]))
    printfn "%s" (String.Join(", ", [| "x"; "y" |]))
    printfn "%s" (String.Join(", ", seq { "p"; "q" }))
    printfn "%s" (String.Join(',', [ "a"; "b" ]))
    printfn "%s" (String.Join(", ", [ 1; 2; 3 ]))
    printfn "%s" (String.Join(", ", arr, 1, 2))
    printfn "%s" (String.Join(null, [| "a"; "b" |]))
    printfn "%s" (String.Join(", ", withNull))
    printfn "%s" (System.String.Join("-", [ "a"; "b" ]))
    printfn "%s" (String.Join (", ", [ "a"; "b" ]))
    printfn "%s" (String.Join pair)
    printfn "[%s]" (String.Join(", ", empty))
    0
"#,
        "a, b, c\nx, y\np, q\na,b\n1, 2, 3\nb, c\nab\na, , b\na-b\na, b\na|b\n[]\n",
    );
}

#[test]
fn string_comparison_enum_values_and_patterns_work() {
    assert_prints(
        r#"module Main

let label (c: StringComparison) =
    match c with
    | StringComparison.Ordinal -> "ord"
    | StringComparison.OrdinalIgnoreCase -> "ord-ci"
    | StringComparison.InvariantCultureIgnoreCase -> "inv-ci"
    | _ -> "other"

[<EntryPoint>]
let main _ =
    printfn "%d %d %d %d %d %d"
        (int StringComparison.CurrentCulture)
        (int StringComparison.CurrentCultureIgnoreCase)
        (int StringComparison.InvariantCulture)
        (int StringComparison.InvariantCultureIgnoreCase)
        (int StringComparison.Ordinal)
        (int StringComparison.OrdinalIgnoreCase)
    printfn "%d %b"
        (int System.StringComparison.OrdinalIgnoreCase)
        (StringComparison.Ordinal = System.StringComparison.Ordinal)
    printfn "%s %s %s %s"
        (label StringComparison.Ordinal)
        (label StringComparison.OrdinalIgnoreCase)
        (label StringComparison.InvariantCultureIgnoreCase)
        (label StringComparison.CurrentCulture)
    0
"#,
        "0 1 2 3 4 5\n5 true\nord ord-ci inv-ci other\n",
    );
}
