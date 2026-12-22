//! ADR 0185: Koka's `int` is exact beyond 4096 bits. Each program runs natively and on Wasm.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps};
use std::path::Path;

fn compile(body: &str) -> Vec<mimoid::frontend_ir::FrontendCoreModule> {
    let src = format!("import std/num/float64\n\n{body}");
    compile_program(&FRONTEND, &[(Path::new("main.kk"), src.as_str())]).expect("compile program")
}

/// Asserts that `println` of each expression, with `a = 10^2000 - 1` and `b = 10^2000 + 1`,
/// prints the text beside it.
fn assert_rows(rows: &[(&str, String)]) {
    let mut body = "fun show-all(a : int, b : int)\n".to_owned();
    for (expr, _) in rows {
        body.push_str(&format!("  println({expr})\n"));
    }
    body.push_str("\nfun main()\n  show-all(pow(10, 2000) - 1, pow(10, 2000) + 1)\n");
    let expected: String = rows.iter().map(|(_, text)| format!("{text}\n")).collect();
    assert_e2e_wasm_and_native(&compile(&body), &expected);
}

#[test]
fn adr0185_i1_koka_int_beyond_4096_bits() {
    let nines = |n: usize| "9".repeat(n);
    let ten_to = |n: usize| format!("1{}", "0".repeat(n));
    let truth = || "True".to_owned();
    assert_rows(&[
        ("a", nines(2000)),
        ("a * b", nines(4000)),
        ("a * b / b", nines(2000)),
        ("a * b % b", "0".to_owned()),
        // The remainder is never negative.
        ("(0 - a * b - 1) / b", format!("-{}", ten_to(2000))),
        ("(0 - a * b - 1) % b", ten_to(2000)),
        ("(a * b + 1) / (0 - b)", format!("-{}", nines(2000))),
        ("divmod(0 - a * b - 1, 0 - b).fst", ten_to(2000)),
        ("divmod(0 - a * b - 1, 0 - b).snd", ten_to(2000)),
        ("0 - a", format!("-{}", nines(2000))),
        ("b - a", "2".to_owned()),
        ("a < b && 0 - a > 0 - b && a != b", truth()),
        ("count-digits(a * b)", "4000".to_owned()),
        ("is-exp10((a + 1) * 7)", "2000".to_owned()),
        ("is-odd(a * b)", truth()),
        ("mul-exp10(a + 1, -1500)", ten_to(500)),
        ("mul-exp10(a, -1500)", nines(500)),
        ("mul-exp10(0 - a, -1500)", format!("-{}", ten_to(500))),
        ("mul-exp10(a, -2000)", "0".to_owned()),
        ("mul-exp10(0 - a, -2001)", "-1".to_owned()),
        ("pow(a, 2) == a * a", truth()),
        ("float64(a).is-posinf", truth()),
        ("float64(0 - a).is-neginf", truth()),
        ("float64(a / pow(10, 1800)) == 1.0e200", truth()),
    ]);
}

#[test]
fn adr0185_i2_koka_int_above_the_limit_stops() {
    let body = "fun main()\n  println(\"started\")\n  println(pow(3, 18446744073709551616))\n";
    assert_e2e_wasm_and_native_traps(&compile(body), "started");
}
