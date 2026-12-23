//! Root ADR 0196: the wasm32-wasip1 executable runs `main`.

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_wasip1_start;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

#[test]
fn adr0196_i10_wasip1_runs_main_once() {
    let src = "object Main:\n  def main(args: Array[String]): Unit = println(\"a\")\n";
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.scala"), src)]).expect("compile");
    assert_wasip1_start(&mods, "a\n");
}
