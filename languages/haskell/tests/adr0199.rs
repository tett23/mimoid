//! ADR 0199: `Data.Map`, `Data.Set`, `Data.IntMap` and `Data.IntSet` work as those of
//! containers 0.7. The files in `fixtures/containers` hold the output of GHC 9.10.3 with `-O0`.
//!
//! The modules are written for mimoid until the ones of containers can be imported, so that
//! `PENDING` lists the programs of the ADR that need the rest.

mod ghc_programs;

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{
    assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps, assert_wasip1,
};

/// `Data.Map.Merge.Strict`, `Read`, and the modules of the steps 2 and 4.
const PENDING: [&str; 7] = [
    "map alterF and merge",
    "seq functions",
    "seq patterns",
    "seq monad and zip",
    "tree",
    "graph",
    "map read",
];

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

#[test]
fn adr0199_a1_programs_match_ghc() {
    let programs = sections(include_str!("fixtures/containers/programs.txt"));
    let results = sections(include_str!("fixtures/containers/programs.expected"));
    let mut pending = Vec::new();
    for ((name, src), (header, expected)) in programs.zip(results) {
        let (result_name, code) = header.split_once('|').expect("a name and an exit code");
        assert_eq!(name, result_name);
        if PENDING.contains(&name) {
            pending.push(name);
        } else if code == "0" {
            assert_output(name, src, expected);
        } else {
            assert_e2e_wasm_and_native_traps(&compile(name, src), "");
        }
    }
    assert_eq!(pending, PENDING);
}

#[test]
fn adr0199_i7_operator_pattern_synonyms() {
    ghc_programs::check(include_str!("fixtures/containers/operators.txt"), "operator");
}
