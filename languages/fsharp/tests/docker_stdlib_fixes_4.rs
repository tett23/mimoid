//! E2E tests for round-4 F# stdlib/inference fixes:
//! - `System.Text.RegularExpressions.RegexOptions` enum constants and type alias expansion
//! - `let inline` monomorphization via `typeck` (ADR 0470)

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn regex_options_and_enum_type_aliases() {
    assert_prints(
        r#"module Main

type RO = System.Text.RegularExpressions.RegexOptions
type SC = System.StringComparison
type SSO = System.StringSplitOptions

let classifyOpt o =
    match o with
    | RO.None -> "none"
    | RO.Compiled -> "compiled"
    | _ -> "other"

[<EntryPoint>]
let main _ =
    let combined = RO.Compiled ||| RO.IgnoreCase ||| RO.Multiline
    printfn "%d %d %d %d %d"
        (int RO.None)
        (int RO.IgnoreCase)
        (int RO.Compiled)
        (int combined)
        (int System.Text.RegularExpressions.RegexOptions.NonBacktracking)
    printfn "%s %s" (classifyOpt RO.Compiled) (classifyOpt RO.None)
    printfn "%b" (System.String.Equals("abc", "ABC", SC.OrdinalIgnoreCase))
    printfn "%d" (String.concat "|" ("a,,b".Split([| ',' |], SSO.RemoveEmptyEntries))).Length
    0
"#,
        "0 1 8 11 1024\ncompiled none\ntrue\n3\n",
    );
}

#[test]
fn expecto_statistics_sample_statistics_monomorphizes() {
    // Expected values computed from Welford's online algorithm on [10; 11; 9; 10; 12]:
    // After 3 samples [10, 11, 9]: n=3, mean=10.0, M2=2.0 -> var=1.0
    // After 4 samples [10, 11, 9, 10]: n=4, mean=10.0, M2=2.0 -> var=2/3=0.666667
    // After 5 samples [10, 11, 9, 10, 12]: n=5, mean=10.4, M2=5.2 -> var=1.3
    assert_prints(
        r#"module Main

type SampleStatistics =
    { N: int
      mean: float
      variance: float }
    member s.standardDeviation = sqrt s.variance
    member s.meanStandardError = sqrt (s.variance / float s.N)

let inline private sqr x = x * x

[<Literal>]
let normInv99_995 = 3.890591886

let initialIntermediateStatistics =
    0, 0.0, 0.0

let inline updateIntermediateStatistics (n, m, s) x =
    let m' = m + (x - m) / float (n + 1)
    let s' = s + (x - m) * (x - m')
    if (x - m') * (x - m') * float n > (normInv99_995 * normInv99_995) * s' then n, m, s
    else n + 1, m', s'

let inline intermediateToSampleStatistics (n, m, s) =
    { N = n; mean = m; variance = s / float (n - 1) }

let inline sampleStatistics s =
    Seq.map float s
    |> Seq.scan updateIntermediateStatistics initialIntermediateStatistics
    |> Seq.skip 3
    |> Seq.map intermediateToSampleStatistics

let scale f s =
    { s with mean = s.mean * f; variance = s.variance * sqr f }

[<EntryPoint>]
let main _ =
    let rows = sampleStatistics [ 10; 11; 9; 10; 12 ] |> Seq.toList
    for r in rows do
        printfn "%d %.6f %.6f" r.N r.mean r.variance
    let s = { N = 4; mean = 10.0; variance = 4.0 }
    let s2 = scale 2.0 s
    printfn "%.6f %.6f %.6f %d" s.standardDeviation s2.mean s2.variance (sqr 3)
    0
"#,
        "3 10.000000 1.000000\n4 10.000000 0.666667\n5 10.400000 1.300000\n2.000000 20.000000 16.000000 9\n",
    );
}

#[test]
fn inline_specialization_distinct_call_sites_and_recursion_guard() {
    assert_prints(
        r#"module Main

let inline sqr x = x * x
let inline toFloatList s = Seq.map float s |> Seq.toList

let rec inline countdown n =
    if n <= 0 then 0 else 1 + countdown (n - 1)

[<EntryPoint>]
let main _ =
    printfn "%d %.1f" (sqr 3) (sqr 2.5)
    printfn "%A" (toFloatList [ 1; 2; 3 ])
    printfn "%A" (toFloatList [ 1.5; 2.5 ])
    printfn "%d" (countdown 5)
    0
"#,
        "9 6.2\n[1.0; 2.0; 3.0]\n[1.5; 2.5]\n5\n",
    );
}

#[test]
fn expecto_statistics_sample_statistics_monomorphizes_cross_file() {
    let driver = r#"module Driver
open Expecto

let fmtOpt (o: int option) =
    match o with
    | Some x -> "Some " + string x
    | None -> "None"

[<EntryPoint>]
let main _ =
    let s1 = { N = 5; mean = 10.0; variance = 4.0 }
    let s2 = { N = 5; mean = 20.0; variance = 4.0 }
    printfn "sd=%.6f" s1.standardDeviation
    printfn "se=%.6f" s1.meanStandardError
    let sc = Statistics.scale 2.0 s1
    printfn "scale=%.2f,%.2f" sc.mean sc.variance
    let w = Statistics.welchStatistic s1 s2
    printfn "welch=%.6f,%d" w.T w.DF
    printfn "test=%s" (fmtOpt (Statistics.welchTest w))
    let w0 = Statistics.welchStatistic { N = 5; mean = 10.0; variance = 0.0 } { N = 5; mean = 10.0; variance = 0.0 }
    printfn "test0=%s" (fmtOpt (Statistics.welchTest w0))
    let samples = Statistics.sampleStatistics [ 10; 11; 9; 10; 12 ] |> Seq.toList
    printfn "samples=%d" samples.Length
    let piped = [ 1.0; 2.0; 3.0; 4.0 ] |> Statistics.sampleStatistics |> Seq.toList
    printfn "piped=%d" piped.Length
    0
"#;
    let stats = r#"namespace Expecto

type SampleStatistics =
    { N: int
      mean: float
      variance: float }
    member s.standardDeviation = sqrt s.variance
    member s.meanStandardError = sqrt (s.variance / float s.N)

module internal Statistics =
    let inline private sqr x = x * x

    [<Literal>]
    let normInv99_995 = 3.890591886

    let initialIntermediateStatistics = 0, 0.0, 0.0

    let inline updateIntermediateStatistics (n, m, s) x =
        let m' = m + (x - m) / float (n + 1)
        let s' = s + (x - m) * (x - m')
        if (x - m') * (x - m') * float n > (normInv99_995 * normInv99_995) * s' then n, m, s
        else n + 1, m', s'

    let inline intermediateToSampleStatistics (n, m, s) =
        { N = n; mean = m; variance = s / float (n - 1) }

    let inline sampleStatistics s =
        Seq.map float s
        |> Seq.scan updateIntermediateStatistics initialIntermediateStatistics
        |> Seq.skip 3
        |> Seq.map intermediateToSampleStatistics

    let scale f s = { s with mean = s.mean * f; variance = s.variance * sqr f }

    type WelchStatistic = { T: float; DF: int }

    let welchStatistic s1 s2 =
        let f1 = s1.variance / float s1.N
        let f2 = s2.variance / float s2.N
        { T = (s1.mean - s2.mean) / sqrt (f1 + f2)
          DF =
              if f1 = 0.0 && f2 = 0.0 then 1
              else sqr (f1 + f2) / (sqr f1 / float (s1.N - 1) + sqr f2 / float (s2.N - 1)) |> int }

    let welchTest w =
        if System.Double.IsNaN w.T then None
        elif abs w.T > 5.0 then sign w.T |> Some
        elif abs w.T < 0.1 then Some 0
        else None
"#;
    let modules = compile_program(
        &FRONTEND,
        &[
            (Path::new("Driver.fs"), driver),
            (Path::new("Statistics.fs"), stats),
        ],
    )
    .expect("compile");
    assert_e2e_wasm_and_native(
        &modules,
        "sd=2.000000\nse=0.894427\nscale=20.00,16.00\nwelch=-7.905694,8\ntest=Some -1\ntest0=None\nsamples=3\npiped=2\n",
    );
}
