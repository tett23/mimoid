use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn adr0387_i1_i2_a1_matches_callable_stem() {
    let source = r#"module casecalls

fun kind/pickOne(x: int): int
  x

fun main()
  fun localOne(x: int): int
    x
  val actual = std/core/list/zipWith([40], [2], fn(x, y) x + y)
  println(actual.show)
  println(kind/pickone(42).show)
  println(localone(42).show)
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("casecalls.kk"), source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "[42]\n42\n42\n");
}

#[test]
fn adr0387_i3_a1_rejects_case_mismatches() {
    for (source, expected) in [
        (
            "fun main()\n  val pickOne = 42\n  println(pickone.show)\n",
            "should be cased as",
        ),
        (
            "fun pickOne(x: int): int\n  x\nfun apply(f: int -> int): int\n  f(42)\nfun main()\n  println(apply(pickone).show)\n",
            "should be cased as",
        ),
        (
            "fun main()\n  val pickOne = 42\n  val pickone = 23\n  println(pickone.show)\n",
            "duplicate spelling",
        ),
        (
            "fun pickOne(x: int): int\n  x\nfun pickone(x: int): int\n  x\nfun main()\n  println(pickOne(42).show)\n",
            "duplicate spelling",
        ),
    ] {
        let error = compile_program(&FRONTEND, &[(Path::new("casecalls.kk"), source)]).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
}
