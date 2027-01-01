//! E2E tests for round-7 F# .NET stdlib fixes:
//! - `System.Globalization.CultureInfo.InvariantCulture` (identity, boxing, properties)
//! - 3-argument `<Number>.TryParse(s, NumberStyles, IFormatProvider)` with real `NumberStyles` semantics
//! - `System.String.Format` and `System.Text.StringBuilder.AppendFormat` composite formatting
//! - Unqualified `StringBuilder(...)` type-checking without span underflow panic

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn culture_info_invariant_culture_properties_and_identity() {
    assert_prints(
        r#"module Main

open System
open System.Globalization

[<EntryPoint>]
let main _ =
    let ic = CultureInfo.InvariantCulture
    let ic2 = System.Globalization.CultureInfo.InvariantCulture
    printfn "%d %d %b" ic.Name.Length ic.LCID ic.IsReadOnly
    printfn "%s %s %s" ic.TwoLetterISOLanguageName ic.ThreeLetterISOLanguageName ic.DisplayName
    printfn "%d" (ic.ToString()).Length
    printfn "%b %b %b %b"
        (Object.ReferenceEquals(ic, ic2))
        (Object.ReferenceEquals(ic, null))
        (Object.ReferenceEquals(ic, ""))
        (Object.ReferenceEquals(box ic, box ic2))
    let o: obj = box ic
    printfn "%b %b" (o :? CultureInfo) (o :? string)
    0
"#,
        "0 127 true\niv IVL Invariant Language (Invariant Country)\n0\ntrue false false true\ntrue false\n",
    );
}

#[test]
fn styled_try_parse_websharper_extensions_and_number_styles() {
    assert_prints(
        r#"module Main

open System
open System.Globalization

type Int32 with
    static member FromString (text: string) =
        let ic = CultureInfo.InvariantCulture
        match Int32.TryParse(text, NumberStyles.Any, ic) with
        | true, x -> Some x
        | _ -> None

type Int64 with
    static member FromString (text: string) =
        let ic = CultureInfo.InvariantCulture
        match Int64.TryParse(text, NumberStyles.Any, ic) with
        | true, x -> Some x
        | _ -> None

type Double with
    static member FromString (text: string) =
        let ic = CultureInfo.InvariantCulture
        match Double.TryParse(text, NumberStyles.Any, ic) with
        | true, x -> Some x
        | _ -> None

let fmtInt (o: int option) =
    match o with
    | Some v -> sprintf "Some(%d)" v
    | None -> "None"

let fmtInt64 (o: int64 option) =
    match o with
    | Some v -> sprintf "Some(%d)" v
    | None -> "None"

let fmtFloat (o: float option) =
    match o with
    | Some v -> sprintf "Some(%g)" v
    | None -> "None"

[<EntryPoint>]
let main _ =
    let ic = CultureInfo.InvariantCulture
    printfn "%s %s %s %s"
        (fmtInt (Int32.FromString " 42 "))
        (fmtInt (Int32.FromString "1,234.00"))
        (fmtInt (Int32.FromString "(55)"))
        (fmtInt (Int32.FromString "12.5"))
    printfn "%s %s %s"
        (fmtInt (Int32.FromString "1e3"))
        (fmtInt (Int32.FromString "42-"))
        (fmtInt (Int32.FromString "2147483648"))
    printfn "%s %s %s"
        (fmtInt64 (Int64.FromString "-9223372036854775808"))
        (fmtInt64 (Int64.FromString "9223372036854775807"))
        (fmtInt64 (Int64.FromString "9223372036854775808"))
    printfn "%s %s %s %s"
        (fmtFloat (Double.FromString "1,234.5"))
        (fmtFloat (Double.FromString "(2.5)"))
        (fmtFloat (Double.FromString "1.5e2"))
        (fmtFloat (Double.FromString "bad"))

    let (h1, hv1) = Int32.TryParse("ff", NumberStyles.HexNumber, ic)
    let (h2, hv2) = Int32.TryParse("ffffffff", NumberStyles.HexNumber, ic)
    let (h3, _) = Int32.TryParse("0xff", NumberStyles.HexNumber, ic)
    let (h4, _) = Int32.TryParse("-1", NumberStyles.HexNumber, ic)
    printfn "%b %d %b %d %b %b" h1 hv1 h2 hv2 h3 h4

    let (b1, bv1) = Int32.TryParse("1010", NumberStyles.BinaryNumber, ic)
    let (b2, _) = Int32.TryParse("102", NumberStyles.BinaryNumber, ic)
    printfn "%b %d %b" b1 bv1 b2

    let (n1, _) = Int32.TryParse(" 1", NumberStyles.None, ic)
    let (n2, _) = Int32.TryParse("-1", NumberStyles.None, ic)
    let (n3, nv3) = Int32.TryParse("123", NumberStyles.None, null)
    let (n4, _) = Int32.TryParse("1,000", NumberStyles.Integer, ic)
    let (n5, nv5) = Int32.TryParse("1,000", NumberStyles.Number, ic)
    printfn "%b %b %b %d %b %b %d" n1 n2 n3 nv3 n4 n5 nv5

    let (infOk, infVal) = Double.TryParse("-Infinity", NumberStyles.Any, ic)
    let (nanOk, nanVal) = Double.TryParse("NaN", NumberStyles.Any, ic)
    printfn "%b %b %b %b" infOk (Double.IsNegativeInfinity infVal) nanOk (Double.IsNaN nanVal)
    0
"#,
        "Some(42) Some(1234) Some(-55) None\nSome(1000) Some(-42) None\nSome(-9223372036854775808) Some(9223372036854775807) None\nSome(1234.5) Some(-2.5) Some(150) None\ntrue 255 true -1 false false\ntrue 10 false\nfalse false true 123 false true 1000\ntrue true true true\n",
    );
}

#[test]
fn string_format_and_string_builder_append_format() {
    assert_prints(
        r#"module Main

open System
open System.Text

[<EntryPoint>]
let main _ =
    printfn "%s" (System.String.Format("\"{0}\"", "hi"))
    printfn "%s" (System.String.Format("`{0}{1}", "ab", "${"))
    printfn "%s" (System.String.Format("Parser error at line {0}, column {1}: {2}", 3, 7, "oops"))
    printfn "%s" (System.String.Format("{{0}} [{0,4}] [{1,-4}]", "a", "b"))
    printfn "%s" (System.String.Format("u{0:x4} U{1:X4} d{2:d4} neg{3:D4}", 10, 26, 7, -42))
    printfn "%s" (System.String.Format("{0:x} {1:x}", -1, -1L))

    // char does not implement IFormattable in .NET, so :x4 is ignored.
    printfn "%s" (System.String.Format("[{0:x4}]", 'A'))

    let nul: string = null
    let caughtNull =
        try
            System.String.Format(nul, "x") |> ignore
            false
        with :? ArgumentNullException -> true
    let caughtRange =
        try
            System.String.Format("{1}", "only0") |> ignore
            false
        with :? FormatException -> true
    let caughtBrace =
        try
            System.String.Format("bad } brace", "x") |> ignore
            false
        with :? FormatException -> true
    printfn "%b %b %b" caughtNull caughtRange caughtBrace

    // Unqualified StringBuilder alias (regression for typeck/exprs.rs span underflow)
    let buf = StringBuilder(16)
    buf.AppendFormat(@"\u{0:x4}", int '\n') |> ignore
    buf.AppendFormat("-{0}:{1}", "ok", 99) |> ignore
    printfn "%s" (buf.ToString())
    0
"#,
        "\"hi\"\n`ab${\nParser error at line 3, column 7: oops\n{0} [   a] [b   ]\nu000a U001A d0007 neg-0042\nffffffff ffffffffffffffff\n[A]\ntrue true true\n\\u000a-ok:99\n",
    );
}
