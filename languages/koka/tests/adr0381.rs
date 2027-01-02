use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn adr0381_i1_a1_module_constant() {
    let source =
        "module tests/check\nimport std/core/debug\nfun main() { println(file/kk-module) }\n";
    let modules = compile_program(
        &FRONTEND,
        &[(Path::new("/synthetic-outer/root/tests/check.kk"), source)],
    )
    .unwrap();
    assert_e2e_wasm_and_native(&modules, "tests/check\n");
}

#[test]
fn adr0381_i2_a1_effect_operation_caller() {
    let source = "module tests/check\nimport reporter\nfun main()\n  with handler\n    fun report(module-name) println(module-name)\n  report()\n";
    let reporter =
        "module reporter\npub effect current-module\n  fun report(?kk-module : string) : ()\n";
    let modules = compile_program(
        &FRONTEND,
        &[
            (Path::new("/synthetic-outer/root/tests/check.kk"), source),
            (Path::new("reporter.kk"), reporter),
        ],
    )
    .unwrap();
    assert_e2e_wasm_and_native(&modules, "tests/check\n");
}

#[test]
fn adr0381_i3_a1_preserves_user_definition() {
    let source = "module tests/check\nimport std/core/debug\nval file/kk-module = \"local\"\nfun main() { println(file/kk-module) }\n";
    let modules = compile_program(&FRONTEND, &[(Path::new("tests/check.kk"), source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "local\n");
}

#[test]
fn adr0381_i1_file_and_line_constants_and_implicit_file_line() {
    let source = r#"module tests/check
import std/core/debug
import reporter

fun main()
  println(file/kk-file)
  println(file/kk-line)
  println(file/kk-file-line())
  report-loc()
"#;
    let reporter = r#"module reporter
pub fun report-loc(?kk-file-line : string) : console ()
  println("at " ++ ?kk-file-line)
"#;
    let modules = compile_program(
        &FRONTEND,
        &[
            (Path::new("/synthetic-outer/root/tests/check.kk"), source),
            (Path::new("reporter.kk"), reporter),
        ],
    )
    .unwrap();
    assert_e2e_wasm_and_native(
        &modules,
        "tests/check.kk\n7\ntests/check.kk(8)\nat tests/check.kk(9)\n",
    );
}

#[test]
fn adr0381_i3_preserves_user_file_and_line_definitions() {
    let source = r#"module tests/check
import std/core/debug
val file/kk-file : string = "custom.kk"
val file/kk-line : int = 99
fun main()
  println(file/kk-file)
  println(file/kk-line.show)
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("tests/check.kk"), source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "custom.kk\n99\n");
}
