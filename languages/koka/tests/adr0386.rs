use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn adr0386_i1_i2_a1_selects_from_receiver() {
    let source = r#"module selectors

struct box
  value: int

fun apply-box(f : box -> int) : int
  f(Box(40)) + f(Box(2))

fun main()
  println(apply-box(_.value).show)
  println(apply-box(fn(receiver) receiver.value).show)
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("selectors.kk"), source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "42\n42\n");
}

#[test]
fn adr0386_i3_a1_preserves_other_holes() {
    let source = r#"fun main()
  val (x, _) = (42, 0)
  val c = ctx Cons(x, hole)
  println((c ++. Nil).show)
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("selectors.kk"), source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "[42]\n");
}
