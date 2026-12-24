//! ADR 0258: negative and huge lengths of the arrays and the buffers of Idris 2.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_in_limited_memory, assert_e2e_runs_out_of_memory};
use std::path::Path;

fn compile(body: &str) -> Vec<FrontendCoreModule> {
    let source = format!(
        "module Main\n\nimport Data.Buffer\nimport Data.IOArray\n\n\
         array, bytes : Int -> IO ()\n\
         array n = do\n  arr <- newArray n\n  writeArray arr 0 5\n  \
         putStrLn \"array\"\n\
         bytes n = do\n  Just b <- newBuffer n | Nothing => putStrLn \"no buffer\"\n  putStrLn \"buffer\"\n\nmain : IO ()\nmain = do\n{body}"
    );
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), source.as_str())]).expect("compile Idris")
}

#[test]
fn adr0258_i5_negative_and_huge_lengths() {
    assert_e2e_in_limited_memory(
        &compile("  array 0\n  array 3\n  bytes 3\n"),
        "array\narray\nbuffer\n",
    );
    for call in [
        "array (0 - 1)",
        "array 1152921504606846976",
        "bytes (0 - 1)",
    ] {
        let mods = compile(&format!("  putStrLn \"start\"\n  {call}\n"));
        assert_e2e_runs_out_of_memory(&mods, "start\n");
    }
}
