//! Root ADR 0188: `Rational` is an exact fraction, and `RealFrac` has the values of GHC.
//!
//! The programs in `fixtures/adr0188` have the output of GHC 9.14.1 (`-O0`), except `Special.hs`,
//! where GHC changes a NaN and `-0.0`.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn check(source: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

fn compile_error(source: &str) -> String {
    match compile_program(&[SourceText::utf8("Main.hs", source)]) {
        Ok(_) => panic!("the program compiled:\n{source}"),
        Err(e) => e,
    }
}

macro_rules! fixture {
    ($name:literal) => {
        check(
            include_str!(concat!("fixtures/adr0188/", $name, ".hs")),
            include_str!(concat!("fixtures/adr0188/", $name, ".out")),
        )
    };
}

#[test]
fn adr0188_i1_ratios_are_reduced() {
    fixture!("Reduced");
}

#[test]
fn adr0188_i1_the_constructor_is_not_exported() {
    for (import, name) in [
        ("import Data.Ratio (Ratio (..))", "x (a :% _) = a"),
        ("import Prelude", "x (a :% _) = a"),
        ("import Data.Ratio (Ratio)", "x y = numerator y"),
        ("import Prelude", "x y = y % 2"),
    ] {
        let e = compile_error(&format!(
            "module Main where\n{import}\n{name}\nmain :: IO ()\nmain = print 1\n"
        ));
        assert!(
            e.contains(":%") || e.contains("numerator") || e.contains('%'),
            "{e}"
        );
    }
    check(
        "module Main where\ndata Ratio = Ratio Int\n(%) :: Int -> Int -> Int\na % b = a * b\n\
         numerator :: Ratio -> Int\nnumerator (Ratio n) = n\n\
         main :: IO ()\nmain = print (numerator (Ratio 3) % 4)\n",
        "12\n",
    );
}

#[test]
fn adr0188_i2_arithmetic_matches_ghc() {
    fixture!("Exact");
}

/// A2: 200 pairs of 30 bits, 200 of 60 bits, and 40 of 500 bits.
#[test]
fn adr0188_a2_random_pairs_match_ghc() {
    fixture!("Pairs");
}

#[test]
fn adr0188_i2_ratio_int_overflow_matches_ghc() {
    fixture!("IntOverflow");
}

#[test]
fn adr0188_i3_real_frac_matches_ghc() {
    fixture!("RealFrac");
}

#[test]
fn adr0188_i4_conversions_round_once() {
    fixture!("Convert");
}

/// A3: 1000 `Double`s and 1000 `Float`s.
#[test]
fn adr0188_a3_conversion_and_back_is_the_identity() {
    fixture!("RoundTrip");
}

/// A4: the lengths of golem from 0.01 to 10.00 in each unit.
#[test]
fn adr0188_a4_lengths_of_golem_match_ghc() {
    let mods = compile_program(&[
        SourceText::utf8("Lengths.hs", include_str!("fixtures/adr0188/Lengths.hs")),
        SourceText::utf8(
            "Golem/Length.hs",
            include_str!("fixtures/adr0188/Golem/Length.hs"),
        ),
        SourceText::utf8(
            "Golem/Length/Decimal.hs",
            include_str!("fixtures/adr0188/Golem/Length/Decimal.hs"),
        ),
    ])
    .expect("compile");
    assert_e2e_wasm_and_native(&mods, include_str!("fixtures/adr0188/Lengths.out"));
}

#[test]
fn adr0188_i5_real_to_frac_keeps_special_values() {
    fixture!("RealToFrac");
    check(
        include_str!("fixtures/adr0188/Special.hs"),
        "[NaN,Infinity,-Infinity,-0.0]\n\
         [NaN,Infinity,-Infinity,-0.0]\n\
         [NaN,Infinity,-Infinity,-0.0]\n\
         (-0.0,-0.0)\n",
    );
}

#[test]
fn adr0188_i6_fractional_literals_are_exact() {
    fixture!("Literals");
}

/// Compile each literal as an expression and as a pattern. A literal that is not `is_ok` is an error.
///
/// Each error takes long, so the tests below hold one kind of error each, and CI can run them in
/// different shards.
fn check_literals_beyond_the_range(cases: &[(&str, &str, bool)]) {
    for &(ty, literal, is_ok) in cases {
        for source in [
            format!(
                "module Main where\nmain :: IO ()\nmain = print ({literal} == ({literal} :: {ty}))\n"
            ),
            format!(
                "module Main where\nf :: {ty} -> Int\nf {literal} = 1\nf _ = 2\n\
                 main :: IO ()\nmain = print (f 0)\n"
            ),
        ] {
            if is_ok {
                compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
            } else {
                let e = compile_error(&source);
                assert!(e.contains("must be less than 2^4194304"), "{e}");
                assert!(e.contains("3:"), "{e}");
            }
        }
    }
}

#[test]
fn adr0188_i6_literals_above_the_range_are_errors() {
    check_literals_beyond_the_range(&[
        ("Double", "1e1000000000", true),
        ("Rational", "1e1000000000", false),
    ]);
}

#[test]
fn adr0188_i6_literals_below_the_range_are_errors() {
    check_literals_beyond_the_range(&[
        ("Float", "1e-1000000000", true),
        ("Rational", "1e-1000000000", false),
        ("Rational", "0e1000000000", true),
    ]);
}

#[test]
fn adr0188_i6_literals_with_a_huge_exponent_are_errors() {
    check_literals_beyond_the_range(&[
        ("Double", "1e99999999999999999999", true),
        ("Rational", "1e99999999999999999999", false),
    ]);
}

#[test]
fn adr0188_i7_show_read_enum_and_read_float() {
    fixture!("ShowRead");
    // GHC computes the power of ten here and does not end.
    check(
        "module Main where\nimport Numeric\nmain :: IO ()\nmain = do\n\
         \x20 print (map readFloat [\"1e1000000000\", \"1e-1000000000\"] :: [[(Double, String)]])\n\
         \x20 print (readFloat \"0e1000000000\" :: [(Rational, String)])\n",
        "[[(Infinity,\"\")],[(0.0,\"\")]]\n[(0 % 1,\"\")]\n",
    );
}

/// The exception is an `ArithException`, as in GHC.
#[test]
fn adr0188_i8_zero_denominator_throws_when_used() {
    let cases = [
        "1 % 0 :: Rational",
        "0 % 0 :: Rational",
        "1 / 0 :: Rational",
        "recip 0 :: Rational",
        "0 ^^ (-1 :: Int) :: Rational",
        "1 % 0 :: Ratio Int",
        "1 / 0 :: Ratio Int",
        "recip 0 :: Ratio Int",
    ];
    let mut source = String::from(
        "module Main where\nimport Control.Exception\nimport Data.Ratio\n\
         attempt :: Show a => a -> IO ()\n\
         attempt x = do\n  r <- try (evaluate x)\n  case r of\n\
         \x20   Left RatioZeroDenominator -> putStrLn \"zero\"\n    Left e -> throwIO e\n    Right v -> print v\n\
         main :: IO ()\nmain = do\n",
    );
    for c in cases {
        source.push_str(&format!("  attempt ({c})\n"));
    }
    source.push_str("  print (fst (1 :: Int, 1 % 0 :: Rational))\n");
    let mut expected = "zero\n".repeat(cases.len());
    expected.push_str("1\n");
    check(&source, &expected);
}
