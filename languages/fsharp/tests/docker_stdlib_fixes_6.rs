//! E2E tests for round-6 F# .NET stdlib fixes:
//! - `System.Collections.Generic.HashSet<'T>` (`HashSet()`, `HashSet(items)`, `Add`, `Contains`, `Remove`, `Clear`, `Count`)
//! - Module-level receiver method calls (`ReservedWords.Contains x`)
//! - `System.Globalization.NumberStyles` enum constants and bitwise combinations
//! - `System.Object.ReferenceEquals` with .NET reference-identity semantics
//! - `System.String(char[])` and `System.String(char[], int, int)` constructors

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn hash_set_operations_and_module_level_receiver() {
    assert_prints(
        r#"module Main

let ReservedWords =
    System.Collections.Generic.HashSet [|
        "abstract"
        "class"
        "let"
        "class"
    |]

let IsReserved x = ReservedWords.Contains x

[<EntryPoint>]
let main _ =
    printfn "%d %b %b %b"
        ReservedWords.Count
        (IsReserved "class")
        (IsReserved "foo")
        (ReservedWords.Contains("abstract"))

    let s = new System.Collections.Generic.HashSet<string>()
    let nul: string = null
    printfn "%b %b %b %d" (s.Add("a")) (s.Add("a")) (s.Add(nul)) s.Count
    printfn "%b %b %b %d" (s.Contains(nul)) (s.Remove("a")) (s.Remove("a")) s.Count
    s.Clear()
    printfn "%d %b" s.Count (s.Contains(nul))

    let nums = System.Collections.Generic.HashSet [ 1; 2; 2; 3 ]
    let copy = System.Collections.Generic.HashSet(nums)
    ignore (nums.Add(4))
    printfn "%d %d %b %b" nums.Count copy.Count (nums.Contains(4)) (copy.Contains(4))

    let floats = System.Collections.Generic.HashSet [| System.Double.NaN; 1.0 |]
    printfn "%b %b %d" (floats.Add(System.Double.NaN)) (floats.Contains(System.Double.NaN)) floats.Count
    0
"#,
        "3 true false true\ntrue false true 2\ntrue true false 1\n0 false\n4 3 true false\nfalse true 2\n",
    );
}

#[test]
fn number_styles_enum_values_and_bitwise_flags() {
    assert_prints(
        r#"module Main

open System.Globalization

type NS = System.Globalization.NumberStyles

[<EntryPoint>]
let main _ =
    let combined = NumberStyles.Number ||| NumberStyles.AllowExponent ||| NumberStyles.AllowDecimalPoint
    printfn "%d %d %d %d"
        (int NumberStyles.None)
        (int NumberStyles.Integer)
        (int NumberStyles.Number)
        (int combined)
    printfn "%d %d %d %d"
        (int NumberStyles.HexNumber)
        (int NumberStyles.Float)
        (int NumberStyles.Currency)
        (int NumberStyles.Any)
    printfn "%d %d %b"
        (int System.Globalization.NumberStyles.BinaryNumber)
        (int NS.AllowParentheses)
        ((combined &&& NumberStyles.AllowExponent) = NumberStyles.AllowExponent)
    0
"#,
        "0 7 111 239\n515 167 383 511\n1027 16 true\n",
    );
}

#[test]
fn object_reference_equals_and_of_null_semantics() {
    assert_prints(
        r#"module Main

let inline ofNull (value: 'nullableValue) : 'nullableValue option =
    if System.Object.ReferenceEquals(value, null) then
        None
    else
        Some value

[<EntryPoint>]
let main _ =
    let a = [| 1; 2 |]
    let b = [| 1; 2 |]
    let r1 = ref 10
    let r2 = ref 10
    let ns: string = null
    let no: obj = null
    let eq = System.Object.ReferenceEquals

    printfn "%b %b %b %b"
        (System.Object.ReferenceEquals(null, null))
        (System.Object.ReferenceEquals("hi", null))
        (System.Object.ReferenceEquals(ns, null))
        (System.Object.ReferenceEquals(null, no))

    printfn "%b %b %b %b"
        (System.Object.ReferenceEquals(1, 1))
        (System.Object.ReferenceEquals(0, null))
        (System.Object.ReferenceEquals(true, true))
        (System.Object.ReferenceEquals(box 1, box 1))

    printfn "%b %b %b %b %b"
        (System.Object.ReferenceEquals(a, a))
        (System.Object.ReferenceEquals(a, b))
        (System.Object.ReferenceEquals(r1, r1))
        (System.Object.ReferenceEquals(r1, r2))
        (System.Object.ReferenceEquals(box r1, box r1))

    printfn "%b %b %b"
        (System.Object.ReferenceEquals(box a, box b))
        (System.Object.ReferenceEquals(box no, null))
        (eq (a, a))

    printfn "%b %b %b %b %b"
        (Option.isSome (ofNull "hi"))
        (Option.isNone (ofNull ns))
        (Option.isSome (ofNull 0))
        (Option.isNone (ofNull no))
        (Option.isSome (ofNull (box 0)))
    0
"#,
        "true false true true\nfalse false false false\ntrue false true false true\nfalse true true\ntrue true true true true\n",
    );
}

#[test]
fn system_string_char_array_constructors_and_websharper_formatter() {
    assert_prints(
        r#"module Main

let ReservedWords =
    System.Collections.Generic.HashSet [| "abstract"; "class"; "do"; "let" |]

let makeFormatter () =
    let digits = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_$"
    fun (x: int) ->
        if x < 64 then
            string digits.[x]
        else
            let buf = Array.zeroCreate<char> 6
            let mutable i = 6
            let mutable k = x
            while k >= 64 do
                i <- i - 1
                buf.[i] <- digits.[k % 64]
                k <- k / 64
            i <- i - 1
            buf.[i] <- digits.[k]
            let s = System.String(buf, i, 6 - i)
            if ReservedWords.Contains s then s + "_1" else s

[<EntryPoint>]
let main _ =
    let fmt = makeFormatter ()
    printfn "%s %s %s" (fmt 0) (fmt 64) (fmt 65)
    let chars = [| 'h'; 'e'; 'l'; 'l'; 'o' |]
    printfn "%s %s %s"
        (System.String(chars))
        (System.String(chars, 1, 3))
        (System.String(chars, 0, 0))
    let nul: char[] = null
    printfn "%d" (System.String(nul)).Length
    let caughtNull =
        try
            System.String(nul, 0, 0) |> ignore
            false
        with :? System.ArgumentNullException -> true
    let caughtNeg =
        try
            System.String(chars, -1, 1) |> ignore
            false
        with :? System.ArgumentOutOfRangeException -> true
    let caughtOverflow =
        try
            System.String(chars, 3, 5) |> ignore
            false
        with :? System.ArgumentOutOfRangeException -> true
    printfn "%b %b %b" caughtNull caughtNeg caughtOverflow
    0
"#,
        "a ba bb\nhello ell \n0\ntrue true true\n",
    );
}
