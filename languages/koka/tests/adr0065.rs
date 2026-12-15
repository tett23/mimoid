//! ADR 0065: Koka's `int` is always exact, `finally` runs `fin` on exceptions too, and the
//! `show` of a `float64` returns the string Koka returns. One test per row of the boundary
//! table; each runs natively and on Wasm.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_main_prints(body: &str, expected: &str) {
    let src = format!("import std/num/float64\n\nfun main()\n{body}");
    let mods = compile_program(&FRONTEND, &[(Path::new("main.kk"), src.as_str())])
        .expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0065_i1_int_addition_beyond_64_bits_is_exact() {
    assert_main_prints(
        "  println(9223372036854775807 + 1)\n",
        "9223372036854775808\n",
    );
}

#[test]
fn adr0065_i1_pow_beyond_64_bits_is_exact() {
    assert_main_prints(
        "  println(2.pow(100))\n",
        "1267650600228229401496703205376\n",
    );
}

#[test]
fn adr0065_i2_finally_runs_fin_after_a_normal_return() {
    assert_main_prints(
        "  finally({ println(\"fin\") }) { println(\"body\") }\n",
        "body\nfin\n",
    );
}

#[test]
fn adr0065_i3_finally_rethrows_after_fin() {
    assert_main_prints(
        "  try(fn(e) { println(\"caught\") }) { finally({ println(\"fin\") }) { throw(\"e\") } }\n",
        "fin\ncaught\n",
    );
}

// The expectations of the `float64` rows follow `kk_double_show_fixed` and
// `kk_double_show_exp` of koka-lang/koka `6ae3355` (`kklib/src/string.c`).

#[test]
fn adr0065_i4_float_show_is_the_shortest_round_trip() {
    assert_main_prints("  println(0.1 + 0.2)\n", "0.30000000000000004\n");
}

#[test]
fn adr0065_i4_float_show_of_a_large_value_uses_the_exponent() {
    assert_main_prints("  println(1.0e300)\n", "1e+300\n");
}
