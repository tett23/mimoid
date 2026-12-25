//! ADR 0308: an exception that nothing catches is written as Koka writes it.
//!
//! The expected outputs are those of Koka 3.2.9, whose exit code is 0.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::outputs_wasm_and_native;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("main.kk"), source)])
}

#[test]
fn adr0308_i6_an_uncaught_exception_is_written() {
    let source = r#"fun f(n : int) : exn int
  if n > 1 then throw("in f") else n
fun main()
  println("hi")
  println(f(1))
  println(f(2))
"#;
    let mods = compile(source).expect("compile");
    for out in outputs_wasm_and_native(&mods) {
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "hi\n1\nuncaught exception: in f\n"
        );
        assert_eq!(out.status.code(), Some(1), "{out:?}");
    }
}
