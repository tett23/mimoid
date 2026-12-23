//! Root ADR 0225: prefix operators, `^` and the `%` of `float64` call the definition that the
//! operand types select.
//!
//! The expected output of `PREFIX`, `LIBRARY`, `INFIX` and `UNCHANGED` is that of Koka 3.2.9.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::{FRONTEND, library_operators_without_plan};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps};
use std::path::Path;

fn compile(src: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("ops.kk"), src)])
}

fn assert_prints(src: &str, expected: &str) {
    assert_e2e_wasm_and_native(&compile(src).expect("compile Koka"), expected);
}

fn assert_error(src: &str, expected: &str) {
    let error = compile(src)
        .err()
        .unwrap_or_else(|| panic!("no error for {src}"));
    assert!(error.contains(expected), "{src}\n{error}");
}

const PREFIX: &str = r#"import std/num/int64
import std/num/int32
import std/num/float64

struct pt
  x : int
  y : int

fun (~)(p : pt) : pt
  Pt(~p.x, ~p.y)

fun (!)(p : pt) : int
  p.x + 100

noinline fun pow2(k : int, a : int) : div int
  if k <= 0 then a else pow2(k - 1, a * 2)

fun main()
  println(~5)
  println(~(~5))
  println(~5 + 1)
  println(10 - ~5)
  println(5.negate)
  println(min(~3, 1))
  println(~(-4611686018427387904))
  println(~(pow2(70, 1)))
  println((~5.int64).show)
  println((~5.int32).show)
  println(~2.0 < 0.0)
  println(1.0 / ~0.0 < 0.0)
  println([1,2].map(fn(i) ~i).show)
  val p = ~Pt(1,2)
  println(p.x)
  println(p.y)
  println(!Pt(1,2))
"#;
const PREFIX_OUT: &str = "-5\n5\n-4\n15\n-5\n-3\n4611686018427387904\n-1180591620717411303424\n\
-5\n-5\nTrue\nTrue\n[-1,-2]\n-1\n-2\n101\n";

/// Without `std/num/float64`, the only `(~)` in sight is that of `int`.
const UNTYPED: &str = r#"fun f(x)
  ~x

fun main()
  println(f(5))
"#;

#[test]
fn adr0225_i1_prefix_operators_call_the_selected_definition() {
    assert_prints(PREFIX, PREFIX_OUT);
    assert_prints(UNTYPED, "-5\n");
}

const LIBRARY: &str = r#"import std/num/float64
import std/num/ddouble
import std/num/decimal

fun main()
  println((2.5.ddouble - 1.0.ddouble).float64 == 1.5)
  println((5.decimal - 7.decimal) == (0 - 2).decimal)
"#;

#[test]
fn adr0225_i1_library_code_negates() {
    assert_prints(LIBRARY, "True\nTrue\n");
}

const INFIX: &str = r#"import std/num/float64

fun main()
  println(7 ^ 2)
  println(2 ^ 10)
  println(7 ^ 0)
  println(7.5 % 2.0 == 1.5)
  println(-7.5 % 2.0 == -1.5)
  println(5.5 % ~2.0 == 1.5)
"#;

#[test]
fn adr0225_i2_power_and_float_remainder() {
    assert_prints(INFIX, "49\n1024\n1\nTrue\nTrue\nTrue\n");
}

#[test]
fn adr0225_i3_unknown_operators_are_errors() {
    let power = "import std/num/float64\n\nfun main()\n  println(2.0 ^ 3.0 == 8.0)\n";
    assert_e2e_wasm_and_native_traps(&compile(power).expect("compile Koka"), "unsupported extern");
    assert_error(
        "fun main()\n  println(~\"a\")\n",
        "no overload of `(~)` for `(string) -> _`",
    );
    assert_error(
        "fun f(x)\n  if !x then 1 else 2\n\nfun main()\n  println(f(True))\n",
        "ambiguous name `!`",
    );
    assert_error(
        "fun main()\n  val g = fn(y) !y\n  println(g(True))\n",
        "ambiguous name `!`",
    );
}

const UNCHANGED: &str = r#"fun main()
  println(!True)
  println(!(!True))
  val r = ref(5)
  println(!r)
  println([True,False].map(fn(b) !b).show)
"#;

#[test]
fn adr0225_i4_not_and_dereference_are_unchanged() {
    assert_prints(UNCHANGED, "False\nTrue\n5\n[False,True]\n");
}

/// Edge cases first, then 400 pairs of a fixed seed: subnormal numbers, any finite bits, small
/// integers, and exponents apart by more than 63, where the quotient does not fit in 64 bits.
fn remainder_pairs() -> Vec<(f64, f64)> {
    let mut state = 0x0225_u64;
    let mut next = move || {
        // SplitMix64.
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let mut number = move |kind: u64| {
        let bits = next();
        let sign = bits & (1 << 63);
        let fraction = bits & ((1 << 52) - 1);
        let with_exponent = |e: u64| f64::from_bits(sign | (e << 52) | fraction);
        match kind {
            0 => f64::from_bits(sign | (fraction >> (next() % 50))),
            1 => with_exponent(next() % 0x7FF),
            2 => (next() % 101) as f64 - 50.0,
            3 => with_exponent(1023 + 70 + next() % 60),
            _ => with_exponent(1023 - next() % 5),
        }
    };
    let edges = [
        (1.0e300, 2.0),
        (1.0e19, 3.0),
        (123456789.125, 0.001),
        (1.0e18, 0.001),
        (-4.0, 2.0),
        (f64::MAX, 5.0e-324),
        (f64::MAX, f64::MAX),
        (5.0e-324, f64::MAX),
    ];
    let random = (0..400).map(|i| match i % 5 {
        0 => (number(0), number(0)),
        1 => (number(1), number(1)),
        2 => (number(2), number(2)),
        3 => (number(3), number(4)),
        _ => (number(1), number(0)),
    });
    edges
        .into_iter()
        .chain(random.collect::<Vec<_>>())
        .collect()
}

/// The shortest decimal literal that reads back as `x`.
fn literal(x: f64) -> String {
    let s = format!("{x:e}");
    let (digits, exponent) = s.split_once('e').expect("exponent");
    let point = if digits.contains('.') { "" } else { ".0" };
    format!("{digits}{point}e{exponent}")
}

#[test]
fn adr0225_i5_float_remainder_is_fmod() {
    let pairs: Vec<(f64, f64)> = remainder_pairs()
        .into_iter()
        .filter(|(_, y)| *y != 0.0)
        .collect();
    assert!(pairs.len() >= 400);
    assert!(pairs.iter().any(|(_, y)| y.is_subnormal()));
    assert!(pairs.iter().any(|(x, y)| (x / y).abs() > 2.0_f64.powi(63)));

    let mut src = String::from(
        r#"import std/num/float64

noinline fun check(i : int, x : float64, y : float64, want : float64) : console ()
  val r = x % y
  if r == want && (1.0 / r < 0.0) == (1.0 / want < 0.0) then () else println(i)

noinline fun nan-of(x : float64, y : float64) : console ()
  println((x % y).is-nan)

"#,
    );
    let groups: Vec<&[(f64, f64)]> = pairs.chunks(40).collect();
    for (g, group) in groups.iter().enumerate() {
        src.push_str(&format!("noinline fun group{g}() : console ()\n"));
        for (i, (x, y)) in group.iter().enumerate() {
            src.push_str(&format!(
                "  check({}, {}, {}, {})\n",
                g * 40 + i,
                literal(*x),
                literal(*y),
                literal(x % y)
            ));
        }
        src.push('\n');
    }
    src.push_str("fun main()\n");
    for g in 0..groups.len() {
        src.push_str(&format!("  group{g}()\n"));
    }
    src.push_str(
        r#"  nan-of(1.0, 0.0)
  nan-of(posinf, 2.0)
  nan-of(nan, 2.0)
  nan-of(2.0, nan)
  println(5.5 % posinf == 5.5)
  println(1.0 / (~4.0 % 2.0) < 0.0)
  println("done")
"#,
    );
    assert_prints(&src, "True\nTrue\nTrue\nTrue\nTrue\nTrue\ndone\n");
}

#[test]
fn adr0225_a3_every_library_operator_has_a_plan() {
    let (missing, total) = library_operators_without_plan().expect("check the library");
    assert!(missing.is_empty(), "{missing:#?}");
    // `!`, `~` and `^`: the walk really reaches the library.
    assert!(total >= 100, "{total}");
}
