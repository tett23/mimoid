//! ADR 0076: Koka non-implicit named arguments, defaults, and constructor arguments.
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
fn adr0076_i1_named_argument_before_trailing_block_matches_slot() {
    let main = r#"fun render(a : string, b : () -> string, c : string = "def") : string
  a ++ ":" ++ c ++ ":" ++ b()

fun main()
  println(render("hi", c = "ok") { "blk" })
"#;
    assert_prints(&[("main.kk", main)], "hi:ok:blk\n");
}

#[test]
fn adr0076_i2_omitted_optional_parameter_uses_default_function() {
    let lib = r#"module lib

pub fun render(a : string, b : () -> string, c : string = "def") : string
  a ++ ":" ++ c ++ ":" ++ b()
"#;
    let main = r#"import lib

fun main()
  println(render("hi") { "nil" })
"#;
    assert_prints(&[("main.kk", main), ("lib.kk", lib)], "hi:def:nil\n");
}

#[test]
fn adr0076_i3_constructor_supports_named_arguments_and_defaults() {
    let lib = r#"module cfg

pub struct cfg
  x : int
  label : string = "base"
  y : int = 10
"#;
    let main = r#"import cfg

fun main()
  val c = Cfg(label = "top", 3)
  println(c.x.show ++ ":" ++ c.label ++ ":" ++ c.y.show)
"#;
    assert_prints(&[("main.kk", main), ("cfg.kk", lib)], "3:top:10\n");
}

#[test]
fn adr0076_i4_named_explicit_param_function_works_as_first_class_value() {
    let main = r#"fun inc(n : int) : int
  n + 1

fun main()
  println([1, 2].map(inc).show)
"#;
    assert_prints(&[("main.kk", main)], "[2,3]\n");
}

#[test]
fn adr0076_i5_unknown_or_duplicate_named_argument_fails() {
    let base = r#"fun render(a : string, b : () -> string, c : string = "def") : string
  a ++ ":" ++ c ++ ":" ++ b()
"#;
    let unknown = format!(
        "{base}\nfun main()\n  println(render(\"hi\", unknown = \"x\") {{ \"a\" }})\n"
    );
    let err1 = compile_program(&FRONTEND, &[(Path::new("main.kk"), &unknown)])
        .expect_err("unknown named argument must fail");
    assert!(
        err1.contains("no overload of `render`"),
        "expected no overload error, got: {err1}"
    );
    let dup = format!(
        "{base}\nfun main()\n  println(render(\"a\", a = \"b\") {{ \"c\" }})\n"
    );
    let err2 = compile_program(&FRONTEND, &[(Path::new("main.kk"), &dup)])
        .expect_err("duplicate/mismatched named argument must fail");
    assert!(
        err2.contains("no overload of `render`"),
        "expected no overload error, got: {err2}"
    );
}

#[test]
fn adr0076_i2_dependent_default_reads_earlier_parameter() {
    let main = r#"fun slice-len(xs : list<int>, off : int = 1, count : int = xs.length - off) : int
  count

fun main()
  println(slice-len([10, 20, 30, 40], off = 2))
"#;
    assert_prints(&[("main.kk", main)], "2\n");
}
