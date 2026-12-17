//! ADR 0107: Koka `ExternDecl` tabled mapping, `extern import` ignore, and lazy-error stub lowering.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps};
use std::path::Path;

fn compile_koka_sources(
    sources: &[(&str, &str)],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let paths: Vec<(&Path, &str)> = sources.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &paths)
}

#[test]
fn adr0107_i1_koka_extern_uses_tabled_impl() {
    let mods = compile_koka_sources(&[(
        "main.kk",
        r#"import std/core/int

fun main()
  println(40 + 2)
"#,
    )])
    .expect("compile koka tabled extern");
    assert_e2e_wasm_and_native(&mods, "42\n");
}

#[test]
fn adr0107_i2_unused_unimplemented_external_compiles_and_runs() {
    let mods = compile_koka_sources(&[(
        "main.kk",
        r#"extern g(x : int) : int
  c "my_stub"

fun main()
  println(1)
"#,
    )])
    .expect("compile module with unused unimplemented extern");
    assert_e2e_wasm_and_native(&mods, "1\n");
}

#[test]
fn adr0107_i3_called_unimplemented_external_traps_with_message() {
    let mods = compile_koka_sources(&[(
        "main.kk",
        r#"extern g(x : int) : int
  c "my_stub"

fun main()
  println(g(1))
"#,
    )])
    .expect("compile module calling unimplemented extern");
    assert_e2e_wasm_and_native_traps(&mods, "unsupported extern");
}

#[test]
fn adr0107_i4_koka_extern_import_is_ignored_as_metadata() {
    let mods = compile_koka_sources(&[(
        "main.kk",
        r#"extern import
  c file "x.h"

fun main()
  println(1)
"#,
    )])
    .expect("compile module with extern import");
    assert_e2e_wasm_and_native(&mods, "1\n");
}
