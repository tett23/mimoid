//! ADR 0078: Koka auto-generated constructor tester predicates (`is-<ctor>`).
//! One test per row of the boundary table; runnable rows verify both native and Wasm.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(inputs: &[(&str, &str)], expected: &str) {
    let paths: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    let mods = compile_program(&FRONTEND, &paths).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0078_i1_constructor_testers_direct_and_dot() {
    let main = r#"fun main()
  val xs : list<int> = []
  println(xs.is-nil)
  println([1].is-nil)
  println(is-just(Just(1)))
  println(is-nothing(Just(1)))
"#;
    assert_prints(&[("main.kk", main)], "True\nFalse\nTrue\nFalse\n");
}

#[test]
fn adr0078_i2_constructor_tester_as_function_value() {
    let main = r#"fun main()
  val xs : list<list<int>> = [[1], [], [2]]
  println(xs.remove(is-nil).length)
"#;
    assert_prints(&[("main.kk", main)], "2\n");
}

#[test]
fn adr0078_i3_private_type_tester_not_visible_from_other_module() {
    let a = "module a\n\ntype priv\n  A\n  B\n\npub fun mk() : priv\n  A\n";
    let main = "import a\n\nfun main()\n  println(is-a(mk()))\n";
    let err = compile_program(
        &FRONTEND,
        &[(Path::new("main.kk"), main), (Path::new("a.kk"), a)],
    )
    .expect_err("private type tester must not be exported");
    assert!(
        err.contains("unresolved name `is-a`"),
        "expected unresolved name `is-a`, got: {err}"
    );
}

#[test]
fn adr0078_i4_explicit_function_takes_precedence_over_generated_tester() {
    let main = r#"type pair
  Same
  Diff

fun is-same(p : pair) : bool
  False

fun is-left(x : either<int, int>) : bool
  False

fun main()
  val v : either<int, int> = Left(1)
  println(is-left(v))
  println(is-same(Same))
"#;
    assert_prints(&[("main.kk", main)], "False\nFalse\n");
}
