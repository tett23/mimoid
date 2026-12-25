//! ADR 0217: `Data.Complex`. The expected outputs are those of GHC 9.10.3.

#[allow(dead_code)]
mod ghc_programs;

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, run_wasm_and_native};

macro_rules! fixture {
    ($name:literal) => {
        (
            include_str!(concat!("fixtures/adr0217/", $name, ".hs")),
            include_str!(concat!("fixtures/adr0217/", $name, ".txt")),
        )
    };
}

fn matches((source, expected): (&str, &str)) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", source)])
        .expect("the program should compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0217_i1_arithmetic_matches_ghc() {
    matches(fixture!("arithmetic"));
}

/// The name and the two parts of each line.
fn values(text: &str) -> Vec<(&str, [f64; 2])> {
    text.lines()
        .map(|line| {
            let fields: Vec<&str> = line.split(' ').collect();
            let [name, re, im] = fields[..] else {
                panic!("{line:?} has not three fields");
            };
            (name, [re, im].map(|x| x.parse().expect("a number")))
        })
        .collect()
}

/// Each part differs from that of GHC by less than 2^-50, or 2^-50 of the value if that is more.
#[test]
fn adr0217_i2_functions_are_close_to_ghc() {
    let (source, expected) = fixture!("functions");
    let mods = compile_program(&[SourceText::utf8("Main.hs", source)])
        .expect("the program should compile");
    let (wasm, native) = run_wasm_and_native(&mods, false);
    let want = values(expected);
    for (target, out) in [("wasm", wasm), ("native", native)] {
        let out = String::from_utf8(out).expect("the output is text");
        let got = values(&out);
        assert_eq!(got.len(), want.len(), "{target}: {out}");
        for ((name, got), (want_name, want)) in got.iter().zip(&want) {
            assert_eq!(name, want_name, "{target}");
            for (g, w) in got.iter().zip(want) {
                let bound = w.abs().max(1.0) * 2f64.powi(-50);
                assert!((g - w).abs() < bound, "{target}: {name}: {g:?}, not {w:?}");
            }
        }
    }
}

#[test]
fn adr0217_i3_fields_are_strict() {
    matches(fixture!("strict"));
}

/// `read` follows with the `Read` instance (ADR 0197, step 4).
#[test]
fn adr0217_i4_show_and_read() {
    matches(fixture!("show"));
}

/// The other instances, with those in `Data.Functor.Classes`, `Data.Foldable1` and
/// `Control.DeepSeq`.
#[test]
fn adr0217_a3_instances_match_ghc() {
    matches(fixture!("instances"));
}

/// The modules for C memory are only there for native programs (ADR 0184).
#[test]
fn adr0217_a3_storable_matches_ghc() {
    ghc_programs::check_native("fixtures/adr0217/storable.hs", fixture!("storable").1);
}
