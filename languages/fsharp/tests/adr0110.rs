//! ADR 0110: Visibility of `Operators` definitions for `Async` and `Builders` chunks in `FSharpCore.fs`.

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
fn adr0110_i1_i6_async_catch_without_operators_call() {
    let src = r#"module Main

[<EntryPoint>]
let main _ =
    let res = Async.RunSynchronously (Async.Catch (Async.Return 42))
    let out =
        match res with
        | Choice1Of2 v -> v
        | Choice2Of2 _ -> -1
    printfn "%d" out
    0
"#;
    let mods = compile_all(&[("Main.fs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "42\n");
}

#[test]
fn adr0110_i2_async_builder_without_operators_call() {
    let src = r#"module Main

[<EntryPoint>]
let main _ =
    let out = Async.RunSynchronously (async { return 7 })
    printfn "%d" out
    0
"#;
    let mods = compile_all(&[("Main.fs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "7\n");
}

#[test]
fn adr0110_i3_all_fourteen_fsharp_core_chunks_compile() {
    let cases: [(&str, &str); 14] = [
        (
            "Operators",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = id 1\n    0\n",
        ),
        (
            "Option",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = Option.defaultValue 0 (Some 1)\n    0\n",
        ),
        (
            "ValueOption",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = ValueOption.defaultValue 0 (ValueSome 1)\n    0\n",
        ),
        (
            "Result",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = Result.defaultValue 0 (Ok 1)\n    0\n",
        ),
        (
            "__CoreList",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = List.isEmpty [1]\n    0\n",
        ),
        (
            "List",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = List.length [1]\n    0\n",
        ),
        (
            "Array",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = Array.length [| 1 |]\n    0\n",
        ),
        (
            "Seq",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = Seq.length (Seq.ofList [1])\n    0\n",
        ),
        (
            "String",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = String.length \"a\"\n    0\n",
        ),
        (
            "Map",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = Map.isEmpty Map.empty\n    0\n",
        ),
        (
            "Set",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = Set.isEmpty Set.empty\n    0\n",
        ),
        (
            "Printf",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = Printf.sprintf \"ok\"\n    0\n",
        ),
        (
            "Async",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = Async.RunSynchronously (Async.Catch (Async.Return 1))\n    0\n",
        ),
        (
            "Builders",
            "module Main\n\n[<EntryPoint>]\nlet main _ =\n    let _ = Async.RunSynchronously (async { return 1 })\n    0\n",
        ),
    ];

    for (chunk, src) in cases {
        compile_all(&[("Main.fs", src)])
            .unwrap_or_else(|e| panic!("chunk `{chunk}` failed to compile: {e}"));
    }
}

#[test]
fn adr0110_i4_unused_fsharp_core_emits_no_extra_module() {
    let src = r#"module Main

[<EntryPoint>]
let main _ =
    0
"#;
    let mut mods = compile_all(&[("Main.fs", src)]).expect("compile");
    // The entry writes the message of an exception in UTF-8 (ADR 0321).
    mods.retain(|m| !m.funcs.iter().all(|f| f.name.starts_with("__utf16_")));
    assert_eq!(
        mods.len(),
        1,
        "expected only user module, got {}",
        mods.len()
    );
    assert!(
        mods[0]
            .funcs
            .iter()
            .all(|f| !f.name.starts_with("Operators__")),
        "unexpected Operators function in user module"
    );
}

#[test]
fn adr0110_i5_user_operators_overrides_embedded() {
    let custom_ops = r#"module Operators

let id _x = 99
"#;
    let main = r#"module Main

[<EntryPoint>]
let main _ =
    let _ = Option.defaultValue 0 (Some 1)
    printfn "%d" (Operators.id 1)
    0
"#;
    let mods = compile_all(&[("Main.fs", main), ("Operators.fs", custom_ops)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "99\n");
}
