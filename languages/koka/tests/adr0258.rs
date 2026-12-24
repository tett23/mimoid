//! ADR 0258: negative and huge lengths of `vector`.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_in_limited_memory, assert_e2e_runs_out_of_memory};
use std::path::Path;

fn compile(source: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("main.kk"), source)]).expect("compile Koka")
}

#[test]
fn adr0258_i5_negative_and_huge_lengths() {
    let small = compile(
        "fun size(n : int) : int\n  vector(n, 7).length\n\n\
         fun main()\n  println(size(0))\n  println(size(3))\n  println(size(-1))\n",
    );
    assert_e2e_in_limited_memory(&small, "0\n3\n0\n");
    let huge = compile(
        "fun size(n : int) : int\n  vector(n, 7).length\n\n\
         fun main()\n  println(\"start\")\n  println(size(1152921504606846976))\n",
    );
    assert_e2e_runs_out_of_memory(&huge, "start\n");
}
