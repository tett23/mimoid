//! The escapes in the character and string literals mean what they mean in Scala 3 (checked with `scala-cli` 1.5.0).

use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_scala3::lower::FRONTEND;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.scala"), source)])
}

fn assert_prints(source: &str, expected: &str) {
    assert_e2e_wasm_and_native(&compile(source).expect("compile"), expected);
}

#[test]
fn escapes_are_decoded() {
    assert_prints(
        r#"@main def m(): Unit =
  println("\u00e9\uu0041\ud83d\ude00\t\"\\|")
  println(s"\u0041\t|")
  println(raw"\b|")
  println('\b'.toInt)
  println('\f'.toInt)
  println('\ud800'.toInt)
"#,
        "\u{e9}A\u{1F600}\t\"\\|\nA\t|\n\\b|\n8\n12\n55296\n",
    );
}

#[test]
fn a_string_with_half_a_character_is_an_error() {
    let err = compile("@main def m(): Unit =\n  println(\"\\ud800\")\n").expect_err("surrogate");
    assert!(
        err.contains("2:11: a string cannot hold the surrogate D800"),
        "{err}"
    );
}
