//! Root ADR 0181: the functions of `Double` give the nearest value, and the rest matches GHC.
//!
//! The programs in `fixtures/adr0181` have the output of GHC 9.14.1 (`-O0`). `Special.out` has the
//! nearest values, which `scripts/check-float-functions.py` finds with `decimal`, where those of
//! GHC differ.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn check(source: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

/// The lines of `scripts/check-float-functions.py vectors`. The last 8 of each function need the
/// long computation.
const VECTORS: &str = include_str!("data/adr0181-math.txt");
const LONG_LINES: usize = 8;

/// The lines of each function, split before the last 8.
fn vectors() -> Vec<(Vec<&'static str>, Vec<&'static str>)> {
    let mut functions: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in VECTORS.lines().filter(|l| !l.starts_with('#')) {
        let name = line.split(' ').next().expect("a function");
        match functions.last_mut() {
            Some((last, lines)) if *last == name => lines.push(line),
            _ => functions.push((name, vec![line])),
        }
    }
    assert_eq!(functions.len(), 17);
    let split = |(name, mut lines): (&str, Vec<&'static str>)| {
        assert!(lines.len() >= 100, "{name} has {} lines", lines.len());
        let long = lines.split_off(lines.len() - LONG_LINES);
        (lines, long)
    };
    functions.into_iter().map(split).collect()
}

/// Checks the lines in a program that prints the ones that differ.
fn check_vectors(lines: &[&str]) {
    let mut source = include_str!("fixtures/adr0181/Vectors.hs").to_owned();
    source.push_str("\ntable :: Text\ntable = \"\\\n");
    for line in lines {
        source.push_str(&format!("  \\{line}\\n\\\n"));
    }
    source.push_str("  \\\"\n");
    check(&source, &format!("({},0)\n", lines.len()));
}

#[test]
fn adr0181_i1_functions_return_the_nearest_double() {
    let lines: Vec<&str> = vectors().into_iter().flat_map(|v| v.0).collect();
    check_vectors(&lines);
}

#[test]
fn adr0181_i9_short_and_long_paths_agree() {
    let lines: Vec<&str> = vectors().into_iter().flat_map(|v| v.1).collect();
    check_vectors(&lines);
}

#[test]
fn adr0181_i2_special_arguments_terminate() {
    check(
        include_str!("fixtures/adr0181/Special.hs"),
        include_str!("fixtures/adr0181/Special.out"),
    );
}

#[test]
fn adr0181_i4_casts_keep_the_bits() {
    check(
        include_str!("fixtures/adr0181/Casts.hs"),
        include_str!("fixtures/adr0181/Casts.out"),
    );
}

#[test]
fn adr0181_i5_real_float_and_enum_match_ghc() {
    check(
        include_str!("fixtures/adr0181/RealFloat.hs"),
        include_str!("fixtures/adr0181/RealFloat.out"),
    );
}

#[test]
fn adr0181_i6_read_rounds_once() {
    check(
        include_str!("fixtures/adr0181/Read.hs"),
        include_str!("fixtures/adr0181/Read.out"),
    );
}

/// The digits, the powers of ten, and the numbers near the middle of two `Float`s, where one
/// operation on `Double`s gives the result. The table has the bits of the nearest numbers.
#[test]
fn adr0181_i6_read_with_one_operation() {
    check(
        include_str!("fixtures/adr0181/ReadFast.hs"),
        include_str!("fixtures/adr0181/ReadFast.out"),
    );
}

#[test]
fn adr0181_i6_read_inverts_show() {
    check(
        include_str!("fixtures/adr0181/ReadShow.hs"),
        include_str!("fixtures/adr0181/ReadShow.out"),
    );
}

#[test]
fn adr0181_i7_fixed_digits_match_ghc() {
    check(
        include_str!("fixtures/adr0181/Digits.hs"),
        include_str!("fixtures/adr0181/Digits.out"),
    );
}

#[test]
fn adr0181_i8_comparisons_with_nan_match_ghc() {
    check(
        include_str!("fixtures/adr0181/Compare.hs"),
        include_str!("fixtures/adr0181/Compare.out"),
    );
}
