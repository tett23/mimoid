//! Root ADR 0196: the wasm32-wasip1 executable runs `main`.

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_wasip1_start;
use std::path::Path;

#[test]
fn adr0196_i10_wasip1_runs_main_once() {
    let src = "module Main\n\nmain : IO ()\nmain = putStr \"a\"\n";
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile");
    assert_wasip1_start(&mods, "a");
}
