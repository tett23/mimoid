//! E2E tests for round-3 F# stdlib/inference fixes discovered by Docker `.NET 10.0.405` testing.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn string_concat_supports_tuple_and_collection_overloads() {
    assert_prints(
        r#"module Main

open System

let strConcat (lst: string seq) =
    String.Concat(lst)

[<EntryPoint>]
let main _ =
    let sNull: string = null
    let arr: string[] = [| "a"; null; "b"; "c" |]
    let objs: obj[] = [| box "x"; box 42; box true; box '!'; box 1.5; null |]
    let pair = ("p", "q")
    let triple = ("r", "s", "t")
    let quad = ("u", "v", "w", "x")
    printfn "%s" (String.Concat("a", "b"))
    printfn "%s" (String.Concat("a", "b", "c"))
    printfn "%s" (String.Concat("a", "b", "c", "d"))
    printfn "%s" (System.String.Concat("hi", sNull, "!"))
    printfn "%s" (String.Concat pair)
    printfn "%s" (String.Concat triple)
    printfn "%s" (String.Concat quad)
    printfn "%s" (strConcat [ "f"; "a"; "l"; "c"; "o" ])
    printfn "%s" (strConcat (seq { "s"; "e"; "q" }))
    printfn "%s" (strConcat arr)
    printfn "%s" (String.Concat([ "l"; "i"; "s"; "t" ]))
    printfn "%s" (String.Concat(arr))
    printfn "%s" (String.Concat(objs))
    printfn "[%s]" (String.Concat([||] : string[]))
    printfn "%s" (String.Concat(sNull))
    printfn "%s" (String.Concat("solo"))
    0
"#,
        "ab\nabc\nabcd\nhi!\npq\nrst\nuvwx\nfalco\nseq\nabc\nlist\nabc\nx42True!1.5\n[]\n\nsolo\n",
    );
}

#[test]
fn string_builder_basic_operations_and_chaining() {
    assert_prints(
        r#"module Main

open System

let makeName (name: string) =
    let sb = Text.StringBuilder(name.Length)
    sb.Append(name.[0]) |> ignore
    sb.Append(name, 1, name.Length - 1) |> ignore
    sb.ToString()

[<EntryPoint>]
let main _ =
    let sb = new Text.StringBuilder()
    sb.Append("hi") |> ignore
    sb.Append(' ') |> ignore
    sb.Append(42) |> ignore
    sb.Append(null : string) |> ignore
    printfn "%d %s" sb.Length (sb.ToString())
    sb.Clear() |> ignore
    printfn "%d [%s]" sb.Length (sb.ToString())
    let chained =
        (new System.Text.StringBuilder("start"))
            .Append(":")
            .Append(true)
            .AppendLine()
            .AppendLine("end")
            .ToString()
    printf "%s" chained
    printfn "%s" (makeName "Mimoid")
    0
"#,
        "5 hi 42\n0 []\nstart:True\nend\nMimoid\n",
    );
}

#[test]
fn adjacent_minus_and_plus_parse_as_binary_operators() {
    assert_prints(
        r#"module Main

type SampleStatistics =
    { N: int
      mean: float
      variance: float }

type WelchStatistic =
    { T: float
      DF: int }

let sqr (x: float) = x * x

let welchStatistic s1 s2 =
    let f1 = s1.variance / float s1.N
    let f2 = s2.variance / float s2.N
    { T = (s1.mean-s2.mean)/sqrt(f1+f2)
      DF =
          if f1=0.0 && f2=0.0 then 1
          else sqr(f1+f2)/(sqr f1/float(s1.N-1)+sqr f2/float(s2.N-1)) |> int }

let subNeg x = x - 1
let addNeg x y = x + -y

[<EntryPoint>]
let main _ =
    let s1 = { N = 4; mean = 10.0; variance = 2.0 }
    let s2 = { N = 4; mean = 8.0; variance = 2.0 }
    let w = welchStatistic s1 s2
    printfn "%f %d" w.T w.DF
    printfn "%d %d %d %d" (10-3) (subNeg 5) (addNeg 10 3) ((fun n -> n * 2) -3)
    0
"#,
        "2.000000 6\n7 4 7 -6\n",
    );
}
