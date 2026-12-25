//! ADR 0080: F# types, members, object expressions, computation expressions, .fsi, top-level do, and grammar gaps.

use mimoid_fsharp::lower::{FRONTEND, parse};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile_all(
    inputs: &[(&str, &str)],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let paths: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &paths)
}

#[test]
fn adr0080_i1_enums_and_literals_in_expr_and_pattern() {
    let src = r#"module Main

type Level =
    | Low = 1
    | High = 2

[<Literal>]
let Magic = 40

let score lvl =
    match lvl with
    | Level.Low -> Magic + int Level.Low
    | Level.High -> Magic + int Level.High
    | _ -> 0

let matchLit x =
    match x with
    | Magic -> 100
    | _ -> x

[<EntryPoint>]
let main _ =
    printfn "%d" (score Level.High)
    printfn "%d" (matchLit 40)
    printfn "%d" (matchLit 7)
    0
"#;
    let mods = compile_all(&[("Main.fs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n100\n7\n");
}

#[test]
fn adr0080_i2_classes_members_type_extensions() {
    let src = r#"module Main

type Counter(init: int) =
    let mutable v = init
    member this.Add(d: int) =
        v <- v + d
        v
    member this.Value = v
    static member Create(start: int) = Counter(start)

type Counter with
    member this.Mul(k: int) = this.Value * k

[<EntryPoint>]
let main _ =
    let c = Counter.Create(10)
    let a = c.Add(11)
    let m = c.Mul(2)
    printfn "%d" a
    printfn "%d" m
    0
"#;
    let mods = compile_all(&[("Main.fs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "21\n42\n");
}

#[test]
fn adr0080_i3_object_expressions() {
    let src = r#"module Main

type IFoo =
    abstract Apply: int -> int

let run (f: IFoo) x = f.Apply x

[<EntryPoint>]
let main _ =
    let delta = 1
    let objExpr =
        { new IFoo with
            member _.Apply x = x + delta }
    printfn "%d" (run objExpr 41)
    0
"#;
    let mods = compile_all(&[("Main.fs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n");
}

#[test]
fn adr0080_i4_computation_expressions_custom_seq_and_async() {
    let src = r#"module Main

type MaybeBuilder() =
    member _.Bind(x, f) =
        match x with
        | Some v -> f v
        | None -> None
    member _.Return(x) = Some x
    member _.ReturnFrom(x) = x

let maybe = MaybeBuilder()

let addOpt a b =
    maybe {
        let! x = a
        let! y = b
        return x + y
    }

let runAsync () =
    let comp =
        async {
            let! a = async { return 20 }
            let! b = async { return 22 }
            return a + b
        }
    Async.RunSynchronously comp

[<EntryPoint>]
let main _ =
    let r1 = defaultArg (addOpt (Some 40) (Some 2)) 0
    let r2 = defaultArg (addOpt (Some 40) None) -1
    let xs = seq {
        yield 10
        yield 32
    }
    let r3 = xs |> Seq.fold (fun acc x -> acc + x) 0
    let r4 = runAsync ()
    printfn "%d" r1
    printfn "%d" r2
    printfn "%d" r3
    printfn "%d" r4
    0
"#;
    let mods = compile_all(&[("Main.fs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n-1\n42\n42\n");
}

#[test]
fn adr0080_i5_fsi_signature_filters_public_names_without_duplicate_tags() {
    let fsi = r#"module Lib

type Token =
    | Alpha of int
    | Beta

val pubFn : int -> int
"#;
    let fs = r#"module Lib

type Token =
    | Alpha of int
    | Beta

let hiddenFn x = x * 2

let pubFn x = hiddenFn x + 2
"#;
    let ok_main = r#"module Main

[<EntryPoint>]
let main _ =
    let t = Lib.Alpha 20
    let n =
        match t with
        | Lib.Alpha v -> v
        | Lib.Beta -> 0
    printfn "%d" (Lib.pubFn n)
    0
"#;
    let mods = compile_all(&[("Main.fs", ok_main), ("Lib.fsi", fsi), ("Lib.fs", fs)])
        .expect("compile with fsi");
    assert_e2e_wasm_and_native(&mods, "42\n");

    let bad_main = r#"module Main

[<EntryPoint>]
let main _ =
    printfn "%d" (Lib.hiddenFn 21)
    0
"#;
    let err = compile_all(&[("Main.fs", bad_main), ("Lib.fsi", fsi), ("Lib.fs", fs)])
        .expect_err("hiddenFn must not be exported outside Lib.fs");
    assert!(err.contains("unresolved name `Lib.hiddenFn`"), "{err}");
}

#[test]
fn adr0080_i6_top_level_do_executes_and_bare_expr_still_errors() {
    let init_mod = r#"module InitMod

do printfn "init"

let mutable count = 1
"#;
    // The file with the entry point runs its `do` first, and another file does when one of its
    // values is read (ADR 0316).
    let main = r#"module Main

do printfn "start"

[<EntryPoint>]
let main _ =
    printfn "main"
    printfn "%d" InitMod.count
    0
"#;
    let mods = compile_all(&[("Main.fs", main), ("InitMod.fs", init_mod)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "start\nmain\ninit\n1\n");

    let bare = r#"module Bad

printfn "bare"
"#;
    let err = compile_all(&[("Bad.fs", bare)]).expect_err("bare expr must remain unsupported");
    assert!(err.contains("unsupported declaration `SeqItem`"), "{err}");
}

#[test]
fn adr0080_i7_post_adr0060_grammar_gaps_parse() {
    let cases = [
        (
            "auto_prop_let",
            "module M\ntype T() =\n    static member val X =\n        let a = 1\n        a + 1\n        with get\n",
        ),
        (
            "plus_const_and_dot_ops",
            "module M\nlet (.&) a b = a && b\nlet f x =\n    match x with\n    | +1 -> true\n    | _ -> true .& false\n",
        ),
        (
            "extern_access",
            "module M\nextern int private fcntl(int fd, int cmd, int arg)\n",
        ),
        ("nullable_type", "module M\nlet f (x: 'T | null) = x\n"),
        (
            "typar_member_and_il_inline",
            "module M\nlet inline retype (x: 'T) : 'U = (# \"\" x: 'U #)\nlet f () = 'T.TryParse(\"1\")\n",
        ),
        ("dynamic_op_paren", "module M\nlet f x k = x?(k)\n"),
        (
            "inherit_with",
            "module M\ntype S() =\n    inherit Base() with\n        let mutable v = 0\n",
        ),
        (
            "multiline_string_in_parens",
            "module M\nlet f loc =\n  a\n  >=> resp (\n    GetBytes(\"<html>\n  <body>\n    <a href=\\\"\" + loc + \"\\\">ok</a>\n  </body>\n</html>\"))\n",
        ),
    ];
    for (name, src) in cases {
        parse(src).unwrap_or_else(|e| panic!("case `{name}` failed to parse: {e}"));
    }
}
