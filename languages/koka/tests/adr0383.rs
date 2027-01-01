use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn adr0383_i1_i2_a1_passes_binary_section_as_function() {
    let source = r#"module sections

fun apply-both(f : (bool, bool) -> bool) : bool
  f(True, False)

fun difference(f : (int, int) -> int) : int
  f(7, 2)

fun main()
  println(apply-both(_&&_).show)
  println(apply-both(_||_).show)
  println(difference(_-_).show)
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("sections.kk"), source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "False\nTrue\n5\n");
}

#[test]
fn adr0383_i3_a1_preserves_other_wildcards() {
    let source = r#"fun main()
  val (x, _) = (42, 0)
  val c = ctx Cons(x, hole)
  println((c ++. Nil).show)
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("sections.kk"), source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "[42]\n");
}
