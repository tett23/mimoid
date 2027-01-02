//! E2E tests for round-8 F# compiler and stdlib fixes (WebSharper.Core.JavaScript parity):
//! - Optional parameters (`?opt`), `defaultArg`, `?name = Some x` / `?name = None`, named argument reordering
//! - Method and indexer overloading (`Write(string)` vs `Write(char)`, `Item`)
//! - Enum `string` / `HasFlag` / type abbreviations + `[<Sealed>]` attribute inheritance
//! - `exception E of ... with override this.ToString()` / `this.Message` and `Data0`/`Data1`
//! - Single-case, local partial, and nested active patterns, `(|O|_|)` direct calls, `let rec f = function ...`, multi-field DU ctor values
//! - `StringReader`, `StringBuilder` (`Append(sb)`, `Remove`, `AppendLine()`), `Char.IsControl`, `Char.GetUnicodeCategory`, `StartsWith`/`EndsWith`
//! - `seq.GetEnumerator()`, `ResizeArray`, `Dictionary`, `Array.Parallel.map`, `.fsi` static type members

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, expected);
}

fn assert_prints_files(files: &[(&str, &str)], expected: &str) {
    let inputs: Vec<(&Path, &str)> = files.iter().map(|(p, s)| (Path::new(p), *s)).collect();
    let modules = compile_program(&FRONTEND, &inputs).expect("compile");
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn optional_params_and_named_args() {
    assert_prints(
        r#"module Main

type Cfg(?sourceMap: bool, ?isBundle: bool) =
    let sm = defaultArg sourceMap false
    let bd = defaultArg isBundle false
    member _.Summary() = sprintf "%b:%b" sm bd
    member _.Format(x: int, ?tag: string, ?sep: string) =
        let t = defaultArg tag "v"
        let s = defaultArg sep "="
        sprintf "%s%s%d" t s x

let logStep tag v =
    printfn "eval:%s" tag
    v

[<EntryPoint>]
let main _ =
    let c1 = Cfg()
    let c2 = Cfg(true)
    let c3 = Cfg(isBundle = true)
    let c4 = Cfg(?sourceMap = Some true, ?isBundle = None)
    let flag = Some true
    let c5 = Cfg(?sourceMap = flag)
    printfn "%s %s %s %s %s" (c1.Summary()) (c2.Summary()) (c3.Summary()) (c4.Summary()) (c5.Summary())
    printfn "%s|%s|%s"
        (c1.Format(1))
        (c1.Format(2, sep = ":", tag = "k"))
        (c1.Format(3, ?tag = Some "p", ?sep = Some "->"))
    let ordered = c1.Format(logStep "a" 7, sep = logStep "b" "/", tag = logStep "c" "n")
    printfn "%s" ordered
    0
"#,
        "false:false true:false false:true true:false true:false\nv=1|k:2|p->3\neval:a\neval:b\neval:c\nn/7\n",
    );
}

#[test]
fn overloaded_methods_and_indexers() {
    assert_prints(
        r#"module Main

type Buffer() =
    let mutable out = ""
    member _.Write(s: string) = out <- out + s
    member _.Write(c: char) = out <- out + string c
    member _.Write(n: int) = out <- out + sprintf "[%d]" n
    member _.Read() = out
    member _.Item
        with get (i: int) = out.[i]
    member _.Item
        with get (k: string) = out.StartsWith(k)

[<EntryPoint>]
let main _ =
    let b = Buffer()
    b.Write("ab")
    b.Write('!')
    b.Write(42)
    printfn "%s|%c|%b|%b" (b.Read()) b.[2] b.["ab"] b.["zz"]
    0
"#,
        "ab![42]|!|true|false\n",
    );
}

#[test]
fn enum_has_flag_string_abbrev_and_attribute() {
    assert_prints(
        r#"module Main

[<System.Flags>]
type Modifiers =
    | None = 0
    | Export = 1
    | Async = 2
    | Generator = 4
    | ``+`` = 8

type Mod = Modifiers

[<System.AttributeUsage(System.AttributeTargets.Class)>]
[<Sealed>]
type MarkerAttribute(name: string) =
    inherit System.Attribute()
    member _.Name = name

[<Marker("ok")>]
type Marked() =
    member _.Ping() = 7

[<EntryPoint>]
let main _ =
    let m = Mod.Export ||| Mod.Async
    let plus = Mod.``+``
    printfn "%b %b %b %s %d %d"
        (m.HasFlag(Mod.Export))
        (m.HasFlag(Mod.Generator))
        (Modifiers.None.HasFlag(Mod.Async))
        (string m)
        (int plus)
        ((Marked()).Ping())
    printfn "%O %O" Mod.Async plus
    0
"#,
        "true false false 3 8 7\nAsync +\n",
    );
}

#[test]
fn exception_with_members_and_overrides() {
    assert_prints(
        r#"module Main

type Line = int
type Column = int

exception ParserError of Line * Column * string with
    override this.ToString() =
        sprintf "Parser error at line %d, column %d: %s" this.Data0 this.Data1 this.Data2

exception CustomMsg of int * string with
    override this.Message =
        sprintf "code=%d msg=%s" this.Data0 this.Data1

[<EntryPoint>]
let main _ =
    let msg1 =
        try
            raise (ParserError(3, 14, "bad"))
            ""
        with
        | ParserError(l, c, s) as ex -> sprintf "%d:%d:%s|%s" l c s ex.Message
    let msg2 =
        try
            raise (CustomMsg(9, "fail"))
            ""
        with
        | ex -> sprintf "%s" ex.Message
    printfn "%s" msg1
    printfn "%s" msg2
    0
"#,
        "3:14:bad|ParserError (3, 14, \"bad\")\ncode=9 msg=fail\n",
    );
}

#[test]
fn active_patterns_rec_lambda_and_du_ctor_value() {
    assert_prints(
        r#"module Main

type Layout =
    | Empty
    | W of string
    | T of string
    | Horiz of Layout * Layout

let (|IgnoreW|) x =
    match x with
    | W s -> s
    | T s -> s
    | Empty -> ""
    | Horiz _ -> "<h>"

let render atoms =
    let rec (|O|_|) xs =
        match xs with
        | [] -> None
        | Empty :: ys -> (|O|_|) ys
        | y :: _ -> Some y
    let (|FirstW|_|) xs =
        match xs with
        | W p :: ys -> Some (p, ys)
        | _ -> None
    let rec (|LastT|_|) xs =
        match xs with
        | T _ :: LastT res -> Some res
        | T p :: ys -> Some (p, ys)
        | _ -> None
    let rec loop acc xs =
        match xs with
        | [] -> acc
        | (W s as x) :: ys | (T s as x) :: ys ->
            let sep =
                match x, ys with
                | _, [] -> ""
                | W _, O(W _) -> " "
                | T a, O(T b | W b) when a = b -> "/"
                | _ -> ""
            loop (acc + s + sep) ys
        | LastT (p, ys) -> loop (acc + "<last:" + p + ">") ys
        | FirstW (p, ys) -> loop (acc + "<first:" + p + ">") ys
        | _ :: ys -> loop acc ys
    loop "" atoms

let simplify layout =
    let pair f a b =
        match a, b with
        | Empty, x | x, Empty -> x
        | _ -> f (a, b)
    let rec simp = function
        | Horiz (a, b) -> pair Horiz (simp a) (simp b)
        | Empty -> Empty
        | x -> x
    match simp layout with
    | Horiz (IgnoreW a, IgnoreW b) -> a + ":" + b
    | IgnoreW s -> s

[<EntryPoint>]
let main _ =
    printfn "%s" (render [W "a"; Empty; W "b"; T "+"; T "+"; W "c"])
    printfn "%s|%s"
        (simplify (Horiz (Horiz (W "x", Empty), T "y")))
        (simplify (Horiz (Empty, Empty)))
    0
"#,
        "a b+/+c\nx:y|\n",
    );
}

#[test]
fn string_reader_builder_char_unicode_and_prefix_suffix() {
    assert_prints(
        r#"module Main

open System
open System.IO
open System.Text
open System.Globalization

[<EntryPoint>]
let main _ =
    let sr = new StringReader("A0!")
    let rec drain (r: TextReader) acc =
        let p = r.Peek()
        let c = r.Read()
        if c = -1 then acc else drain r (acc + sprintf "%d=%c;" p (char c))
    let sb = StringBuilder()
    sb.Append('x').Append("yz").AppendLine() |> ignore
    let sb2 = StringBuilder("12345")
    sb2.Remove(1, 2) |> ignore
    sb.Append(sb2) |> ignore
    let text = string sb
    printfn "%s" (drain sr "")
    printfn "%b %b %b %b"
        (Char.IsControl('\n'))
        (Char.IsControl('A'))
        (Char.GetUnicodeCategory('A') = UnicodeCategory.UppercaseLetter)
        (Char.GetUnicodeCategory('0') = UnicodeCategory.DecimalDigitNumber)
    printfn "%b %b %b %b"
        (text.StartsWith("xyz"))
        (text.EndsWith("145"))
        (text.StartsWith("no"))
        (text.EndsWith("no"))
    0
"#,
        "65=A;48=0;33=!;\ntrue false true true\ntrue true false false\n",
    );
}

#[test]
fn enumerator_resize_array_dict_and_parallel_map() {
    assert_prints(
        r#"module Main

open System.Collections.Generic

let alternate s1 s2 =
    seq {
        use e1 = (s1 : seq<int>).GetEnumerator()
        use e2 = (s2 : seq<int>).GetEnumerator()
        while e1.MoveNext() && e2.MoveNext() do
            yield e1.Current
            yield e2.Current
    }

[<EntryPoint>]
let main _ =
    let alt = alternate [1; 3] [2; 4; 6] |> Seq.toArray
    let ra = ResizeArray<string>()
    ra.Add("a")
    ra.Add("b")
    let arr = ra.ToArray()
    ra.Clear()
    let d = Dictionary<string, int>()
    d.Add("k1", 10)
    d.Add("k2", 20)
    let ok1, v1 = d.TryGetValue("k1")
    let ok3, v3 = d.TryGetValue("k3")
    let hadK2 = d.ContainsKey("k2")
    let rmK2 = d.Remove("k2")
    let p = [| 1; 2; 3 |] |> Array.Parallel.map (fun x -> x * x)
    printfn "%d:%d,%d,%d,%d" alt.Length alt.[0] alt.[1] alt.[2] alt.[3]
    printfn "%d:%s:%s:%d" arr.Length arr.[0] arr.[1] ra.Count
    printfn "%b:%d %b:%d %b:%b %d:%d" ok1 v1 ok3 v3 hadK2 rmK2 d.["k1"] d.Count
    printfn "%d,%d,%d" p.[0] p.[1] p.[2]
    d.Clear()
    printfn "cleared=%d" d.Count
    0
"#,
        "4:1,2,3,4\n2:a:b:0\ntrue:10 false:0 true:true 10:1\n1,4,9\ncleared=0\n",
    );
}

#[test]
fn fsi_signature_exposes_static_member_on_record() {
    assert_prints_files(
        &[
            (
                "Main.fs",
                r#"module Main

open LibMod

[<EntryPoint>]
let main _ =
    let s = Source.FromString "hello"
    printfn "%s:%d" s.Text s.Pos
    0
"#,
            ),
            (
                "LibMod.fsi",
                r#"module LibMod

type Source =
    { Text: string; Pos: int }
    static member FromString : string -> Source
"#,
            ),
            (
                "LibMod.fs",
                r#"module LibMod

type Source =
    { Text: string; Pos: int }
    static member FromString s = { Text = s; Pos = s.Length }
"#,
            ),
        ],
        "hello:5\n",
    );
}
