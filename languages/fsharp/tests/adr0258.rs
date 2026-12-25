//! ADR 0258: negative and huge lengths of the arrays of F#.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_in_limited_memory, assert_e2e_runs_out_of_memory};
use std::path::Path;

fn compile(source: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile F#")
}

#[test]
fn adr0258_i5_negative_and_huge_lengths() {
    let caught = compile(
        r#"module Main

let zero (n: int) : int = try Array.length (Array.zeroCreate n) with _ -> -100
let create (n: int) : int = try Array.length (Array.create n 7) with _ -> -100
let init (n: int) : int = try Array.length (Array.init n (fun i -> i)) with _ -> -100
let message (n: int) : string =
  try
    let a = Array.zeroCreate n
    "none"
  with e -> e.Message

[<EntryPoint>]
let main _ =
  printfn "%d %d %d" (zero 0) (zero 3) (zero -1)
  printfn "%d %d %d" (create 0) (create 3) (create -1)
  printfn "%d %d %d" (init 0) (init 3) (init -1)
  printfn "%s" (message -1)
  0
"#,
    );
    assert_e2e_in_limited_memory(
        &caught,
        "0 3 -100\n0 3 -100\n0 3 -100\n\
         The input must be non-negative.\ncount = -1 (Parameter 'count')\n",
    );
    let huge = compile(
        r#"module Main

[<EntryPoint>]
let main _ =
  printfn "start"
  let n = 1152921504606846976L
  printfn "%d" (try Array.length (Array.zeroCreate n) with _ -> -100)
  0
"#,
    );
    assert_e2e_runs_out_of_memory(&huge, "start\n");
}
