use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

#[test]
fn adr0360_i1_i2_i3_a1_a2_formats_and_raises_a_failure() {
    let source = r#"module Main
let check f = try f () with e -> printfn "%s" e.Message
let () =
    check (fun () -> failwithf "plain")
    check (fun () -> Printf.failwithf "bad %s: %d" "n" 3)
    let reject = Microsoft.FSharp.Core.ExtraTopLevelOperators.failwithf "bad %d"
    printfn "ready"
    check (fun () -> reject 3)
    let failwithf x = x
    printfn "%s" (failwithf "ok")
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "plain\nbad n: 3\nready\nbad 3\nok\n");
}
