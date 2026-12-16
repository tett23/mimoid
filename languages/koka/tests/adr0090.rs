//! ADR 0090: Koka user `extern` boundary, `cctx` and `ssize_t` comparisons, and
//! higher-order / lambda argument type inference order.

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
fn adr0090_i1_user_extern_reports_unsupported_declaration() {
    let main = "extern foo() : int { c \"my_foo\" }\n\nfun main()\n  println(1)\n";
    let err = compile_program(&FRONTEND, &[(Path::new("main.kk"), main)])
        .expect_err("user ExternDecl must be rejected");
    assert!(
        err.contains("unsupported declaration") && err.contains("ExternDecl"),
        "expected unsupported declaration ExternDecl, got: {err}"
    );
}

#[test]
fn adr0090_i2_cctx_construct_and_apply() {
    let main = r#"fun main()
  val c1 : ctx<int> = cctx/empty()
  println(c1 ++. 42)
"#;
    assert_prints(&[("main.kk", main)], "42\n");
}

#[test]
fn adr0090_i3_ssize_t_comparisons() {
    let main = r#"import std/core/vector

fun main()
  println(1.ssize_t == 1.ssize_t)
  println(1.ssize_t != 2.ssize_t)
  println(1.ssize_t < 2.ssize_t)
  println(1.ssize_t <= 1.ssize_t)
  println(2.ssize_t > 1.ssize_t)
  println(2.ssize_t >= 2.ssize_t)
"#;
    assert_prints(&[("main.kk", main)], "True\nTrue\nTrue\nTrue\nTrue\nTrue\n");
}

#[test]
fn adr0090_i4_map_string_overload() {
    let main = r#"fun main()
  println(['a', 'b'].map(string).join(","))
  println([1, 2].map(show).join(","))
"#;
    assert_prints(&[("main.kk", main)], "a,b\n1,2\n");
}

#[test]
fn adr0090_i4_lambda_body_disambiguates_overload() {
    let main = r#"fun pick(x : int, f : int -> int) : int
  f(x)

fun pick(x : int, f : string -> int) : int
  f(x.show)

fun main()
  println(pick(10, fn(p) p + 5))
"#;
    assert_prints(&[("main.kk", main)], "15\n");
}
