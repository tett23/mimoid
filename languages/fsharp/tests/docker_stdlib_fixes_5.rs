//! E2E tests for round-5 F# stdlib/inference fixes:
//! - Compile-time Thompson NFA subset for `System.Text.RegularExpressions.Regex` (with type aliases)
//! - Primitive .NET `TryParse` family (`SByte`/`Byte`/`Int16`/`UInt16`/`Int32`/`UInt32`/`Int64`/`UInt64`/`Double`/`Single`/`Char`)
//! - Primitive .NET `MinValue` / `MaxValue` / `Epsilon` / `NaN` / `Infinity` constants
//! - SRTP `let inline` trait-call deferral and `static member TryParse` call-site specialization

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, expected);
}

fn assert_compile_err_contains(source: &str, needle: &str) {
    let err = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)])
        .expect_err("expected compile error");
    assert!(
        err.contains(needle),
        "expected error containing {needle:?}, got: {err}"
    );
}

#[test]
fn regex_thompson_nfa_identifier_patterns_and_operations() {
    assert_prints(
        r#"module Main

type R = System.Text.RegularExpressions.Regex
type RO = System.Text.RegularExpressions.RegexOptions

let invalidChars = R("[^_$a-zA-Z0-9]", RO.Compiled)
let validIdent = R("^[_$a-zA-Z][_$a-zA-Z0-9]*$", RO.Compiled)
let wordOrNum = new System.Text.RegularExpressions.Regex("(foo|bar)\\d+", RO.IgnoreCase)
let lineStart = R("^ab", RO.Multiline)
let anyLine = R("a.b", RO.Singleline)
let anyNoLine = R("a.b", RO.None)

let check (r: R) s = r.IsMatch(s)

[<EntryPoint>]
let main _ =
    printfn "%b %b %b %b"
        (validIdent.Match("foo_1$").Success)
        (validIdent.Match("1abc").Success)
        (validIdent.Match("").Success)
        (check validIdent "Bar")
    printfn "%s %s"
        (invalidChars.Replace("a-b.c", "_"))
        (invalidChars.Replace("ok_1", "_"))
    let m = wordOrNum.Match("xx BAR42 yy")
    printfn "%b %d %d %s" m.Success m.Index m.Length m.Value
    printfn "%s" (R("x").Replace("axbxc", "$$"))
    printfn "%b %b %b"
        (lineStart.IsMatch("zz\nab"))
        (anyLine.IsMatch("a\nb"))
        (anyNoLine.IsMatch("a\nb"))
    printfn "%s" (R("a*").Replace("b", "-"))
    let nul: string = null
    let caughtNull =
        try
            validIdent.IsMatch(nul) |> ignore
            false
        with :? System.ArgumentNullException -> true
    let caughtDollar =
        try
            R("a").Replace("a", "$1") |> ignore
            false
        with :? System.NotSupportedException -> true
    printfn "%b %b" caughtNull caughtDollar
    0
"#,
        "true false false true\na_b_c ok_1\ntrue 3 5 BAR42\na$b$c\ntrue true false\n-b-\ntrue true\n",
    );
}

#[test]
fn regex_rejects_unsupported_syntax_options_and_dynamic_patterns() {
    assert_compile_err_contains(
        r#"module Main
open System.Text.RegularExpressions
let r = Regex("(?=a)a")
"#,
        "unsupported",
    );
    assert_compile_err_contains(
        r#"module Main
open System.Text.RegularExpressions
let r = Regex("a{2,3}")
"#,
        "unsupported",
    );
    assert_compile_err_contains(
        r#"module Main
open System.Text.RegularExpressions
let r = Regex("a*?")
"#,
        "unsupported",
    );
    assert_compile_err_contains(
        r#"module Main
open System.Text.RegularExpressions
let r = Regex("(a)\\1")
"#,
        "unsupported",
    );
    assert_compile_err_contains(
        r#"module Main
open System.Text.RegularExpressions
let r = Regex("abc", RegexOptions.RightToLeft)
"#,
        "unsupported",
    );
    assert_compile_err_contains(
        r#"module Main
open System.Text.RegularExpressions
let make p = Regex(p)
"#,
        "dynamic pattern",
    );
}

#[test]
fn primitive_try_parse_exact_bounds_and_first_class() {
    assert_prints(
        r#"module Main

open System

let private tryParseWith (f: string -> bool * _) s =
    match f s with
    | true, v -> Some v
    | false, _ -> None

let parseInt16 = tryParseWith Int16.TryParse
let parseInt32 = tryParseWith Int32.TryParse
let parseInt64 = tryParseWith Int64.TryParse
let parseFloat = tryParseWith Double.TryParse

[<EntryPoint>]
let main _ =
    printfn "%A %A %A" (parseInt16 " -32768 ") (parseInt16 "32767") (parseInt16 "32768")
    printfn "%A %A %A" (parseInt32 "42") (parseInt32 "0x10") (parseInt32 "1_000")
    printfn "%A %A %A"
        (parseInt64 "-9223372036854775808")
        (parseInt64 "9223372036854775807")
        (parseInt64 "9223372036854775808")
    let uOk, uVal = UInt64.TryParse "18446744073709551615"
    let uOver, _ = UInt64.TryParse "18446744073709551616"
    let bNeg, _ = Byte.TryParse "-1"
    let sbOk, sbVal = SByte.TryParse "-128"
    let u16Ok, u16Val = UInt16.TryParse "65535"
    let u32Ok, u32Val = UInt32.TryParse "4294967295"
    printfn "%b %u %b %b %b %d %b %u %b %u"
        uOk uVal uOver bNeg sbOk sbVal u16Ok u16Val u32Ok u32Val
    printfn "%A %A %A %A"
        (parseFloat " +123.45e-2 ")
        (parseFloat "-.5")
        (parseFloat "123.")
        (parseFloat "1e")
    let nanOk, nanVal = Double.TryParse "NaN"
    let infOk, infVal = Double.TryParse "-Infinity"
    let sglOk, sglVal = Single.TryParse "1.5"
    let cOk, cVal = Char.TryParse "Z"
    let cBad, _ = Char.TryParse "ZZ"
    let nul: string = null
    let nulOk, _ = Int32.TryParse nul
    printfn "%b %b %b %b %b %.1f %b %c %b %b"
        nanOk (Double.IsNaN nanVal)
        infOk (Double.IsNegativeInfinity infVal)
        sglOk (float sglVal)
        cOk cVal cBad nulOk
    0
"#,
        "Some -32768s Some 32767s None\nSome 42 None None\nSome -9223372036854775808L Some 9223372036854775807L None\ntrue 18446744073709551615 false false true -128 true 65535 true 4294967295\nSome 1.2345 Some -0.5 Some 123.0 None\ntrue true true true true 1.5 true Z false false\n",
    );
}

#[test]
fn primitive_min_max_constants() {
    assert_prints(
        r#"module Main

open System

[<EntryPoint>]
let main _ =
    printfn "%d %d %d %d" (int SByte.MinValue) (int SByte.MaxValue) (int Byte.MinValue) (int Byte.MaxValue)
    printfn "%d %d %d %d" (int Int16.MinValue) (int Int16.MaxValue) (int UInt16.MinValue) (int UInt16.MaxValue)
    printfn "%d %d %u %u" Int32.MinValue Int32.MaxValue UInt32.MinValue UInt32.MaxValue
    printfn "%d %d %u %u" Int64.MinValue Int64.MaxValue UInt64.MinValue UInt64.MaxValue
    printfn "%d %d" (int Char.MinValue) (int Char.MaxValue)
    printfn "%b %b %b %b"
        (Double.IsNaN Double.NaN)
        (Double.IsPositiveInfinity Double.PositiveInfinity)
        (Double.IsNegativeInfinity Double.NegativeInfinity)
        (Double.MinValue < 0.0 && Double.MaxValue > 0.0 && Double.Epsilon > 0.0)
    printfn "%b %b"
        (Single.MinValue < 0.0f && Single.MaxValue > 0.0f && Single.Epsilon > 0.0f)
        (Double.IsNaN (float Single.NaN))
    0
"#,
        "-128 127 0 255\n-32768 32767 0 65535\n-2147483648 2147483647 0 4294967295\n-9223372036854775808 9223372036854775807 0 18446744073709551615\n0 65535\ntrue true true true\ntrue true\n",
    );
}

#[test]
fn srtp_inline_try_parse_defers_and_specializes() {
    assert_prints(
        r#"module Main

let inline tryParse< ^value
    when ^value: (static member TryParse: string * byref< ^value > -> bool)>
    (valueToParse: string)
    : ^value option =
    let mutable output = Unchecked.defaultof< ^value>
    let parsed =
        (^value: (static member TryParse: string * byref< ^value > -> bool) (valueToParse, &output))
    match parsed with
    | true -> Some output
    | _ -> None

let inline tryGetValue (key: 'key) (dictionary: ^Dictionary) : ^value option =
    let mutable output = Unchecked.defaultof< ^value>
    let parsed =
        (^Dictionary: (member TryGetValue: 'key * byref< ^value > -> bool) (dictionary, key, &output))
    match parsed with
    | true -> Some output
    | false -> None

[<EntryPoint>]
let main _ =
    let a: int option = tryParse "42"
    let b: int option = tryParse "nope"
    let c: bool option = tryParse "True"
    let d: float option = tryParse "3.5"
    let e: int16 option = tryParse "7"
    printfn "%A %A %A %A %A" a b c d e
    0
"#,
        "Some 42 None Some true Some 3.5 Some 7s\n",
    );
}
