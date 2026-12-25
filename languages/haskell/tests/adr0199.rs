//! ADR 0199: `Data.Map`, `Data.Set`, `Data.IntMap` and `Data.IntSet` work as those of
//! containers 0.7. The files in `fixtures/containers` hold the output of GHC 9.10.3 with `-O0`.

mod ghc_programs;

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{
    assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps, assert_wasip1,
};

fn compile(name: &str, src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&[SourceText::utf8("Main.hs", src)]).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn assert_output(name: &str, src: &str, expected: &str) {
    let mods = compile(name, src);
    assert_e2e_wasm_and_native(&mods, expected);
    assert_wasip1(&mods, expected);
}

/// The parts of a file whose headers are the lines that start with `@@`.
fn sections(file: &str) -> impl Iterator<Item = (&str, &str)> {
    file.split("@@")
        .skip(1)
        .map(|s| s.split_once('\n').expect("a header and a body"))
}

#[test]
fn adr0199_i1_lazy_and_strict_values() {
    assert_output(
        "strictness",
        include_str!("fixtures/containers/strictness.hs"),
        include_str!("fixtures/containers/strictness.txt"),
    );
}

/// The program also prints whether each `Map` and `Set` is valid (I2).
#[test]
fn adr0199_i2_i3_matches_containers() {
    assert_output(
        "operations",
        include_str!("fixtures/containers/operations.hs"),
        include_str!("fixtures/containers/operations.txt"),
    );
}

#[test]
fn adr0199_i4_which_key_is_kept() {
    assert_output(
        "keys",
        include_str!("fixtures/containers/keys.hs"),
        include_str!("fixtures/containers/keys.txt"),
    );
}

#[test]
fn adr0199_i3_list_utils() {
    assert_output(
        "nub",
        include_str!("fixtures/containers/nub.hs"),
        include_str!("fixtures/containers/nub.txt"),
    );
}

/// How many tests share the programs, so that no CI job has all of them.
const PARTS: usize = 4;

fn programs_match_ghc(part: usize) {
    let programs = sections(include_str!("fixtures/containers/programs.txt"));
    let results = sections(include_str!("fixtures/containers/programs.expected"));
    let pairs = programs.zip(results).skip(part).step_by(PARTS);
    for ((name, src), (header, expected)) in pairs {
        let (result_name, code) = header.split_once('|').expect("a name and an exit code");
        assert_eq!(name, result_name);
        if code == "0" {
            assert_output(name, src, expected);
        } else {
            assert_e2e_wasm_and_native_traps(&compile(name, src), "");
        }
    }
}

#[test]
fn adr0199_a1_programs_match_ghc_1() {
    programs_match_ghc(0);
}

#[test]
fn adr0199_a1_programs_match_ghc_2() {
    programs_match_ghc(1);
}

#[test]
fn adr0199_a1_programs_match_ghc_3() {
    programs_match_ghc(2);
}

#[test]
fn adr0199_a1_programs_match_ghc_4() {
    programs_match_ghc(3);
}

#[test]
fn adr0199_i7_operator_pattern_synonyms() {
    let programs = include_str!("fixtures/containers/operators.txt");
    ghc_programs::check(programs, "operator");
    ghc_programs::check(programs, "derived order");
}

/// The instances, the modules and the functions that the other programs do not use.
#[test]
fn adr0199_i3_modules_match_ghc() {
    ghc_programs::check(include_str!("fixtures/containers/modules.txt"), "modules");
}

/// Every public function has the type that GHC gives to it.
#[test]
fn adr0199_a2_types_match_ghc() {
    let mut modules = 0;
    for (name, src) in sections(include_str!("fixtures/containers/types.txt")) {
        compile(name, src);
        modules += 1;
    }
    assert_eq!(modules, 14);
}

/// A program that does not import the modules with these tables does not load them.
#[test]
fn adr0199_i6_no_change_without_containers() {
    for module in compile("A.hs", "main :: IO ()\nmain = print 1\n") {
        let names = format!("{module:?}");
        for part in [
            "Data.Map",
            "Data.Set",
            "Data.IntMap",
            "Data.IntSet",
            "Data.Sequence",
        ] {
            assert!(!names.contains(part), "{part}");
        }
    }
}
