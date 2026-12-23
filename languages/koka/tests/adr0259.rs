//! ADR 0259: no handler of a Koka program catches the call of an unimplemented `extern`.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_without_and_with_optimization,
};
use std::path::Path;

const EXTERN: &str = "extern g(x : int) : int\n  c \"my_stub\"\n\n";
const MESSAGE: &str = "unsupported extern `main/g`\n";

fn compile(body: &str) -> Vec<FrontendCoreModule> {
    let source = format!("{EXTERN}{body}");
    compile_program(&FRONTEND, &[(Path::new("main.kk"), source.as_str())]).expect("compile Koka")
}

#[test]
fn adr0259_i1_try_does_not_catch_an_unsupported_extern() {
    let mods = compile(
        r#"fun main()
  try(fn(e) { println("caught") }) { println(g(1)) }
"#,
    );
    assert_e2e_stops_after(&mods, MESSAGE);
}

#[test]
fn adr0259_i1_finally_does_not_run_after_an_unsupported_extern() {
    let mods = compile(
        r#"fun main()
  try(fn(e) { println("caught") })
    finally({ println("fin") })
      println(g(1))
"#,
    );
    assert_e2e_stops_after(&mods, MESSAGE);
}

#[test]
fn adr0259_i2_earlier_output_is_kept() {
    let mods = compile("fun main()\n  println(\"a\")\n  println(g(1))\n");
    assert_e2e_stops_after(&mods, &format!("a\n{MESSAGE}"));
}

#[test]
fn adr0259_i3_an_unused_result_still_stops() {
    let mods = compile("fun main()\n  val x = g(1)\n  println(\"after\")\n");
    assert_e2e_stops_after(&mods, MESSAGE);
}

#[test]
fn adr0259_i4_an_uncalled_extern_changes_nothing() {
    let mods = compile("fun unused(x : int) : int\n  g(x)\n\nfun main()\n  println(\"ok\")\n");
    assert_e2e_without_and_with_optimization(&mods, "ok\n");
}
