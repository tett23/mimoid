//! ADR 0172: `*`, `/`, `%`, `show`, `pow`, `float64` and `mul-exp10` of Koka's `int` at the
//! ends of the 63-bit immediates and of the `2^4096` range. The expected values are constants
//! or come from [`Nat`], which shares no code with the operations under test. Each program runs
//! natively and on Wasm.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps, run_wasm_and_native,
};
use std::cmp::Ordering;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// Held by the tests that use gigabytes, so that only one of them runs at a time.
static LARGE_MEMORY: Mutex<()> = Mutex::new(());

/// A non-negative integer in base `10^9`, the low digit first, without high zero digits.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Nat(Vec<u32>);

const BASE: u64 = 1_000_000_000;

impl Nat {
    fn of_digits(mut digits: Vec<u32>) -> Nat {
        while digits.last() == Some(&0) {
            digits.pop();
        }
        Nat(digits)
    }

    fn small(n: u32) -> Nat {
        Nat::of_digits(vec![
            (u64::from(n) % BASE) as u32,
            (u64::from(n) / BASE) as u32,
        ])
    }

    fn add(&self, other: &Nat) -> Nat {
        let mut out = Vec::new();
        let mut carry = 0;
        for i in 0..=self.0.len().max(other.0.len()) {
            let digit = |n: &Nat| u64::from(n.0.get(i).copied().unwrap_or(0));
            let sum = digit(self) + digit(other) + carry;
            out.push((sum % BASE) as u32);
            carry = sum / BASE;
        }
        Nat::of_digits(out)
    }

    fn mul(&self, other: &Nat) -> Nat {
        let mut out = vec![0u32; self.0.len() + other.0.len() + 1];
        for (i, a) in self.0.iter().enumerate() {
            let mut carry = 0;
            for (j, slot) in out[i..].iter_mut().enumerate() {
                let b = other.0.get(j).copied().unwrap_or(0);
                let sum = u64::from(*slot) + u64::from(*a) * u64::from(b) + carry;
                *slot = (sum % BASE) as u32;
                carry = sum / BASE;
            }
        }
        Nat::of_digits(out)
    }

    fn cmp(&self, other: &Nat) -> Ordering {
        let by_length = self.0.len().cmp(&other.0.len());
        by_length.then_with(|| self.0.iter().rev().cmp(other.0.iter().rev()))
    }

    fn is_zero(&self) -> bool {
        self.0.is_empty()
    }

    /// `2^n - 1` for `n >= 1`. `2^n` never ends in the digit zero, so there is no borrow.
    fn pow2_minus_1(n: u32) -> Nat {
        let mut digits = Nat::pow2(n).0;
        digits[0] -= 1;
        Nat::of_digits(digits)
    }

    fn pow2(n: u32) -> Nat {
        (0..n).fold(Nat::small(1), |acc, _| acc.add(&acc))
    }

    fn show(&self) -> String {
        let mut rev = self.0.iter().rev();
        let Some(first) = rev.next() else {
            return "0".to_owned();
        };
        rev.fold(first.to_string(), |text, digit| format!("{text}{digit:09}"))
    }

    fn parse(text: &str) -> Nat {
        assert!(!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()));
        let chunks = text.as_bytes().rchunks(9);
        let digit = |chunk: &[u8]| std::str::from_utf8(chunk).unwrap().parse().unwrap();
        Nat::of_digits(chunks.map(digit).collect())
    }
}

/// The sign and the magnitude of a decimal integer.
fn parse_signed(text: &str) -> (bool, Nat) {
    let (neg, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    (neg, Nat::parse(digits))
}

fn compile(body: &str) -> Vec<FrontendCoreModule> {
    let src = format!("import std/num/float64\n\n{body}");
    compile_program(&FRONTEND, &[(Path::new("main.kk"), src.as_str())]).expect("compile program")
}

/// Assert that `println` of each expression prints the text beside it.
fn assert_rows(rows: &[(String, String)]) {
    let mut body = "fun main()\n".to_owned();
    let mut expected = String::new();
    for (expr, text) in rows {
        body.push_str(&format!("  println({expr})\n"));
        expected.push_str(&format!("{text}\n"));
    }
    assert_e2e_wasm_and_native(&compile(&body), &expected);
}

fn row(expr: impl Into<String>, text: impl Into<String>) -> (String, String) {
    (expr.into(), text.into())
}

/// Assert that `expr` stops the program after it has started.
fn assert_stops(expr: &str) {
    let body = format!("fun main()\n  println(\"started\")\n  println({expr})\n");
    assert_e2e_wasm_and_native_traps(&compile(&body), "started");
}

#[test]
fn adr0172_i1_products_at_the_immediate_limit() {
    assert_rows(&[
        row("(-2147483648) * (-2147483648)", "4611686018427387904"),
        row("(-2147483648) * 2147483647", "-4611686016279904256"),
        row("(-2147483648) * 2147483648", "-4611686018427387904"),
        row("(-2147483649) * (-2147483648)", "4611686020574871552"),
        row("4611686018427387904 / 1", "4611686018427387904"),
        row("4611686018427387904 / 2", "2305843009213693952"),
    ]);
}

#[test]
fn adr0172_i1_division_and_show_at_the_upper_limit() {
    let _guard = LARGE_MEMORY.lock().unwrap_or_else(PoisonError::into_inner);
    let max = Nat::pow2_minus_1(4096).show();
    let max_less_1 = {
        let mut digits = Nat::pow2_minus_1(4096).0;
        digits[0] -= 1;
        Nat::of_digits(digits).show()
    };
    let half = Nat::pow2(4095).show();
    let exp10_1233 = format!("1{}", "0".repeat(1233));
    assert_eq!((max.len(), half.len()), (1234, 1233));
    // A program that shows such an integer uses gigabytes, so compare instead of showing.
    let equal = |expr: String, value: &str| row(format!("{expr} == {value}"), "True");
    assert_rows(&[
        equal(format!("{half} / 1"), &half),
        equal(format!("{max} / 1"), &max),
        row(format!("{max} / {max}"), "1"),
        row(format!("{max_less_1} / {max}"), "0"),
        equal(format!("{max} / (-1)"), &format!("-{max}")),
        equal(format!("(-{max}) / 2"), &format!("-{half}")),
        row(format!("divmod(-{max}, -{max}).fst"), "1"),
        row(format!("divmod(-{max}, -{max}).snd"), "0"),
        row("divmod(-7, -2).fst", "4"),
        row("divmod(-7, -2).snd", "1"),
        row(format!("{max} / 0"), "0"),
        equal(format!("{max} % 0"), &max),
        equal(format!("abs(-{max})"), &max),
        row(format!("{max} % 3"), "0"),
        row(format!("(-{max}) % 7"), "6"),
        row(format!("is-odd({half})"), "False"),
        row(format!("is-odd({max})"), "True"),
    ]);
    // These work on the decimal digits. One program each, for the memory.
    for program in [
        row(max.clone(), &max),
        row(format!("-{max}"), format!("-{max}")),
        row(format!("count-digits({max})"), "1234"),
        row(format!("count-digits(-{half})"), "1233"),
        row(format!("is-exp10({exp10_1233})"), "1233"),
        row(format!("is-exp10({max})"), "0"),
    ] {
        assert_rows(&[program]);
    }
}

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// An integer of exactly `bits` bits.
    fn nat(&mut self, bits: u32) -> Nat {
        let two16 = Nat::small(1 << 16);
        let mut out = Nat::small(u32::from(bits > 0));
        let mut left = bits.saturating_sub(1);
        while left > 0 {
            let take = left.min(16);
            let low = (self.next() & ((1 << take) - 1)) as u32;
            let scale = if take == 16 {
                two16.clone()
            } else {
                Nat::small(1 << take)
            };
            out = out.mul(&scale).add(&Nat::small(low));
            left -= take;
        }
        out
    }
}

/// A dividend and a divisor, each with whether it is negative.
type Pair = (bool, Nat, bool, Nat);

#[test]
fn adr0172_i1_generated_divisions_satisfy_the_identity() {
    let _guard = LARGE_MEMORY.lock().unwrap_or_else(PoisonError::into_inner);
    // `show` keeps the memory of its intermediate values, which grows with the cube of the
    // length: one program for the 504 short dividends and one for each of the 8 long ones.
    const SHORT: u32 = 504;
    let mut rng = Rng(172);
    let mut pair = |i: u32, x_bits: u32, y_limit: u32| -> Pair {
        let x = rng.nat(x_bits);
        let y_bits = 1 + (rng.next() % u64::from(y_limit)) as u32;
        (i & 1 != 0, x, i & 2 != 0, rng.nat(y_bits))
    };
    let short: Vec<Pair> = (0..SHORT).map(|i| pair(i, i * 512 / SHORT, 512)).collect();
    assert_identity(&short);
    // Four of the full length, where doubling the divisor past the dividend can overflow.
    for (i, x_bits) in (0..).zip([1024, 2048, 3072, 3584, 4096, 4096, 4096, 4096]) {
        assert_identity(&[pair(i, x_bits, 4096)]);
    }
}

/// Divide each pair in Koka and check the identity with [`Nat`].
fn assert_identity(pairs: &[Pair]) {
    let mut body =
        "fun row(x : int, y : int)\n  println(x)\n  println(x / y)\n  println(x % y)\n\n"
            .to_owned();
    body.push_str("fun main()\n");
    for (x_neg, x, y_neg, y) in pairs {
        let sign = |neg: &bool| if *neg { "-" } else { "" };
        let (sx, sy) = (sign(x_neg), sign(y_neg));
        body.push_str(&format!("  row({sx}{}, {sy}{})\n", x.show(), y.show()));
    }
    let (wasm, native) = run_wasm_and_native(&compile(&body), false);
    for (host, stdout) in [("wasm", wasm), ("native", native)] {
        let stdout = String::from_utf8(stdout).expect("utf8 stdout");
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines.len(), pairs.len() * 3, "{host}");
        for (printed, (x_neg, x, y_neg, y)) in lines.chunks(3).zip(pairs) {
            let at = format!(
                "{host}: x_neg={x_neg} x={} y_neg={y_neg} y={}",
                x.show(),
                y.show()
            );
            let sign = if *x_neg && !x.is_zero() { "-" } else { "" };
            assert_eq!(printed[0], format!("{sign}{}", x.show()), "{at}");
            let (q_neg, q) = parse_signed(printed[1]);
            let (r_neg, r) = parse_signed(printed[2]);
            assert!(!r_neg && r.cmp(y) == Ordering::Less, "{at}");
            // `x == q * y + r` with every term moved to the side where it is non-negative.
            let product = q.mul(y);
            if *x_neg {
                assert_eq!(x.add(&r), product, "{at}");
            } else {
                assert_eq!(*x, product.add(&r), "{at}");
            }
            assert_eq!(q_neg, !q.is_zero() && x_neg != y_neg, "{at}");
        }
    }
}

#[test]
fn adr0172_i2_pow_matches_kklib() {
    assert_rows(&[
        row("pow(-1, -1)", "-1"),
        row("pow(-1, -2)", "1"),
        row("pow(-1, 18446744073709551616)", "1"),
        row("pow(-1, 18446744073709551617)", "-1"),
        row("pow(0, 0)", "1"),
        row("pow(0, -1)", "0"),
        row("pow(1, -1)", "1"),
        row("pow(2, -1)", "0"),
        row(
            format!("pow(2, 4095) == {}", Nat::pow2(4095).show()),
            "True",
        ),
    ]);
    assert_stops("pow(2, 4096)");
}

#[test]
fn adr0172_i3_huge_ints_convert_to_infinity() {
    // `2^1024 - 2^971 == (2^53 - 1) * 2^971`.
    let largest = Nat::pow2_minus_1(53).mul(&Nat::pow2(971)).show();
    let below = Nat::pow2_minus_1(1024).show();
    let limit = Nat::pow2(1024).show();
    let max = Nat::pow2_minus_1(4096).show();
    // `show` of a `float64` takes long to compile, so compare instead of showing.
    assert_rows(&[
        row(
            format!("float64({largest}) == 1.7976931348623157e308"),
            "True",
        ),
        row(format!("float64({below}).is-posinf"), "True"),
        row(format!("float64({limit}).is-posinf"), "True"),
        row(format!("float64(-{max}).is-neginf"), "True"),
    ]);
}

#[test]
fn adr0172_i5_mul_exp10_follows_the_table() {
    assert_rows(&[
        row("mul-exp10(1234, 2)", "123400"),
        row("mul-exp10(1234, -2)", "12"),
        row("mul-exp10(1200, -2)", "12"),
        row("mul-exp10(-1234, -2)", "-13"),
        row("mul-exp10(-1200, -2)", "-13"),
        row("mul-exp10(5, -2000)", "0"),
        row("mul-exp10(-5, -2000)", "-1"),
        row("mul-exp10(-5, -18446744073709551616)", "-1"),
        row("mul-exp10(0, 5000)", "0"),
        row("mul-exp10(0, -3)", "0"),
        row("mul-exp10(7, 0)", "7"),
        row(
            format!("mul-exp10(1, 1233) == 1{}", "0".repeat(1233)),
            "True",
        ),
    ]);
    assert_stops("mul-exp10(1, 1234)");
    assert_stops("mul-exp10(5, 18446744073709551616)");
}
