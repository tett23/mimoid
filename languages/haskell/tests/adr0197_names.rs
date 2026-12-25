//! ADR 0197: the public names of the general modules. The expected outputs are those of GHC 9.10.3.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn matches(source: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", source)])
        .expect("the program should compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0197_i4_guard_matches_ghc() {
    matches(
        include_str!("fixtures/adr0197/guard.hs"),
        include_str!("fixtures/adr0197/guard.txt"),
    );
}

#[test]
fn adr0197_i4_control_monad_names_match_ghc() {
    matches(
        include_str!("fixtures/adr0197/control_monad_names.hs"),
        include_str!("fixtures/adr0197/control_monad_names.txt"),
    );
}

#[test]
fn adr0197_i4_data_list_names_match_ghc() {
    matches(
        include_str!("fixtures/adr0197/data_list_names.hs"),
        include_str!("fixtures/adr0197/data_list_names.txt"),
    );
}

#[test]
fn adr0197_i4_data_list_zips_match_ghc() {
    matches(
        include_str!("fixtures/adr0197/data_list_zips.hs"),
        include_str!("fixtures/adr0197/data_list_zips.txt"),
    );
}

/// `Data.Foldable`, `Data.Traversable` and `Data.Function`.
#[test]
fn adr0197_i4_traversal_names_match_ghc() {
    matches(
        include_str!("fixtures/adr0197/traversal_names.hs"),
        include_str!("fixtures/adr0197/traversal_names.txt"),
    );
}

/// `IOError` of the Prelude (ADR 0190), and the instance of `Exception` for `Void`.
#[test]
fn adr0197_i4_exception_names_match_ghc() {
    matches(
        include_str!("fixtures/adr0197/exceptions.hs"),
        include_str!("fixtures/adr0197/exceptions.txt"),
    );
}

/// The names of the base library that GHC does not export are not in scope.
#[test]
fn adr0197_i3_other_names_are_errors() {
    for (import, value, name) in [
        ("Prelude", "listFoldr (+) 0 [1, 2]", "listFoldr"),
        ("Prelude", "prim'addInt 1 2", "prim'addInt"),
        ("Numeric", "intToDigit 1", "intToDigit"),
        (
            "Utils.Containers.Internal.Prelude",
            "listLength [1]",
            "listLength",
        ),
    ] {
        let source =
            format!("module Main where\nimport {import}\nmain :: IO ()\nmain = print ({value})\n");
        let error = compile_program(&[SourceText::utf8("Main.hs", source)]).unwrap_err();
        assert!(
            error.contains(&format!("unknown function '{name}'")),
            "{error}"
        );
    }
}
