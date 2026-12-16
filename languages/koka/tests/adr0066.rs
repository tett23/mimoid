//! ADR 0066: Koka big-integer patterns, `@index` / `assign/@index` indexing, and
//! untyped operators failing as `ambiguous name` rather than assuming `int`.
//! One test per row of the boundary table; runnable rows verify both native and Wasm.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(src: &str, expected: &str) {
    let mods =
        compile_program(&FRONTEND, &[(Path::new("main.kk"), src)]).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0066_i1_big_integer_pattern_matches_equal_value_only() {
    let src = r#"fun f(x : int) : string
  match x
    18446744073709551616 -> "big"
    _ -> "other"

fun main()
  println(f(1))
  println(f(18446744073709551616))
"#;
    assert_prints(src, "other\nbig\n");
}

#[test]
fn adr0066_i2_list_index_default_returns_element_or_default() {
    let src = r#"fun main()
  val xs = [10,20,30]
  println(xs[1].default(0))
  println(xs[5].default(-1))
"#;
    assert_prints(src, "20\n-1\n");
}

#[test]
fn adr0066_i2_list_index_returns_maybe() {
    let src = r#"fun main()
  val xs = [10,20,30]
  println(xs[1])
"#;
    assert_prints(src, "Just(20)\n");
}

#[test]
fn adr0066_i3_vector_index_assign_updates_element() {
    let src = r#"fun main()
  var v := vector(3, 0)
  v[1] := 5
  println(v[1])
"#;
    assert_prints(src, "5\n");
}

#[test]
fn adr0066_i4_untyped_operator_is_ambiguous() {
    let src = r#"fun g(a, b) a == b

fun main()
  println(g('a', 'b'))
"#;
    let err = compile_program(&FRONTEND, &[(Path::new("main.kk"), src)])
        .expect_err("expected ambiguous name error");
    assert!(
        err.contains("ambiguous name"),
        "expected `ambiguous name`, got: {err}"
    );
}

#[test]
fn adr0066_i5_typed_char_operator_works() {
    let src = r#"fun g(a : char, b : char) a == b

fun main()
  println(g('a', 'b'))
"#;
    assert_prints(src, "False\n");
}

#[test]
fn adr0066_i5_int_literal_addition_works() {
    let src = "fun main()\n  println(1 + 2)\n";
    assert_prints(src, "3\n");
}
