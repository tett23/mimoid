use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, outputs_wasm_and_native};
use std::path::Path;

#[test]
fn adr0389_i1_prints_inferred_string_main_result_once() {
    let source = r#"fun message()
  "done"

fun main()
  println("line")
  message()
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("main.kk"), source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "line\ndone\n");
}

#[test]
fn adr0389_i2_preserves_unit_main_output() {
    let source = "fun main()\n  println(\"line\")\n";
    let modules = compile_program(&FRONTEND, &[(Path::new("main.kk"), source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "line\n");
}

#[test]
fn adr0389_i3_does_not_print_a_string_result_when_main_throws() {
    let source = "fun main(): exn string\n  throw(\"stop\")\n";
    let modules = compile_program(&FRONTEND, &[(Path::new("main.kk"), source)]).unwrap();
    for output in outputs_wasm_and_native(&modules) {
        assert_eq!(output.stdout, b"uncaught exception: stop\n");
        assert_eq!(output.status.code(), Some(1), "{output:?}");
    }
}
