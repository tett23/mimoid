//! ADR 0079: FSharp.Core stdlib from source and .NET dependency boundary.

use mimoid_fsharp::lower::FRONTEND;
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
fn adr0079_i1_result_and_value_option_constructors() {
    let src = r#"module Main

let checkResult r =
    match r with
    | Ok x -> x
    | Error _ -> 0

let checkVOpt v =
    match v with
    | ValueSome x -> x
    | ValueNone -> -1

[<EntryPoint>]
let main _ =
    printfn "%d" (checkResult (Ok 42))
    printfn "%d" (checkResult (Error "bad"))
    printfn "%d" (checkVOpt (ValueSome 7))
    printfn "%d" (checkVOpt ValueNone)
    0
"#;
    let mods = compile_all(&[("Main.fs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n0\n7\n-1\n");
}

#[test]
fn adr0079_i2_i4_fsharp_core_modules_and_literals() {
    let src = r#"module Main

[<EntryPoint>]
let main _ =
    let xs = [1; 2; 3]
    let ys = [4; 5]
    let zs = xs @ ys
    let sum = zs |> List.map (fun x -> x * 2) |> List.fold (fun acc x -> acc + x) 0
    let arr = Array.map (fun x -> x * 2) [| 10; 11 |]
    let v = defaultArg (Option.map (fun x -> x + 2) (Some 40)) 0
    let r = Result.defaultValue 0 (Result.map (fun x -> x + 1) (Ok 41))
    let m = Map.empty |> Map.add "k" 42
    let mv = defaultArg (Map.tryFind "k" m) 0
    let s = Set.empty |> Set.add 10 |> Set.add 20
    let sc = if Set.contains 20 s && not false then 1 else 0
    let sq = Seq.ofList [1; 2; 3] |> Seq.filter (fun x -> x > 1) |> Seq.fold (fun a x -> a + x) 0
    let txt = String.concat "," ["a"; "b"]
    let arr2 = Array.zeroCreate<int> 2
    arr2[0] <- 100
    arr2[1] <- arr[1]
    printfn "%d" sum
    printfn "%d" arr2[1]
    printfn "%d" v
    printfn "%d" r
    printfn "%d" mv
    printfn "%d" sc
    printfn "%d" sq
    printfn "%s" txt
    printfn "%s" (sprintf "%s:%d" "ok" 42)
    0
"#;
    let mods = compile_all(&[("Main.fs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "30\n22\n42\n42\n42\n1\n5\na,b\nok:42\n");
}

#[test]
fn adr0079_i3_user_module_overrides_embedded_fsharp_core() {
    let custom_list = r#"module List

let length _xs = 99
"#;
    let main = r#"module Main

[<EntryPoint>]
let main _ =
    printfn "%d" (List.length [1])
    0
"#;
    let mods = compile_all(&[("Main.fs", main), ("List.fs", custom_list)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "99\n");
}

#[test]
fn adr0079_i5_user_code_cannot_call_internal_mimoid_primitives() {
    let src = r#"module Main

[<EntryPoint>]
let main _ =
    printfn "%d" (__mimoid_str_len "abc")
    0
"#;
    let err = compile_all(&[("Main.fs", src)]).expect_err("must reject internal primitive");
    assert!(err.contains("unresolved name `__mimoid_str_len`"), "{err}");
}

#[test]
fn adr0079_i6_unknown_member_and_dotnet_bcl_are_reported() {
    let src1 = r#"module Main

[<EntryPoint>]
let main _ =
    let x = 1
    printfn "%d" x.NonExistentProp
    0
"#;
    let err1 = compile_all(&[("Main.fs", src1)]).expect_err("must reject unknown member");
    assert!(err1.contains("unresolved name `NonExistentProp`"), "{err1}");

    let src2 = r#"module Main

open System

[<EntryPoint>]
let main _ =
    let s = Span.Empty
    0
"#;
    let err2 = compile_all(&[("Main.fs", src2)]).expect_err("must reject unprovided .NET BCL");
    assert!(err2.contains("unresolved name `Span.Empty`"), "{err2}");
}
