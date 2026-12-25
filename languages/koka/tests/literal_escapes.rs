//! The escapes in the character and string literals mean what they mean in Koka (checked with 3.2.9).

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("main.kk"), source)])
}

fn assert_prints(source: &str, expected: &str) {
    assert_e2e_wasm_and_native(&compile(source).expect("compile"), expected);
}

#[test]
fn escapes_are_decoded() {
    assert_prints(
        r#"fun main()
  println("\u00e9\x41\U01F600\t\"\\|")
  println('\u00e9'.int)
  println('\n'.int)
"#,
        "\u{e9}A\u{1F600}\t\"\\|\n233\n10\n",
    );
}

#[test]
fn half_a_surrogate_pair() {
    assert_prints(
        "fun main()\n  println(\"a\\uD800b\")\n  println('\\uD800'.int)\n",
        "a\u{FFFD}b\n55296\n",
    );
}

#[test]
fn an_escape_that_koka_does_not_have_is_an_error() {
    let err = compile("fun main()\n  println(\"\\U110000\")\n").expect_err("too large");
    assert!(err.contains("2:11: invalid escape"), "{err}");
}

#[test]
fn raw_strings_have_no_escapes() {
    assert_prints(
        "fun f(s)\n  match s\n    r\"\\n\" -> 1\n    _ -> 0\n\n\
         fun main()\n  println(r\"a\\nb|\")\n  println(r#\"q\"x\"\\t|\"#)\n\
         \x20 println(r##\"p\"#q|\"##)\n  val s = r\"l1\n  l2\"\n  println(s ++ \"|\")\n\
         \x20 println(f(\"\\\\n\") + f(\"n\"))\n",
        "a\\nb|\nq\"x\"\\t|\np\"#q|\nl1\n  l2|\n1\n",
    );
}
