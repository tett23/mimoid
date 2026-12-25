//! ADR 0203: `Text.Printf` from base 4.20.2.0. The expected results are those of GHC 9.10.3.

mod ghc_programs;

use mimoid_hs::program::{check_program, compile_program};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_wasip1};

const PROGRAMS: &str = include_str!("fixtures/printf/programs.txt");

#[test]
fn adr0203_i1_matches_base() {
    ghc_programs::check(PROGRAMS, "i1 base ");
}

/// Every conversion with every length, and with widths, precisions and flags (A2, A3).
#[test]
fn adr0203_i1_table_matches_base() {
    let src = include_str!("fixtures/printf/Table.hs");
    let expected = include_str!("fixtures/printf/table.txt");
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
    assert_wasip1(&mods, expected);
}

#[test]
fn adr0203_i1_text_arguments() {
    ghc_programs::check(PROGRAMS, "i1 text ");
}

#[test]
fn adr0203_i2_printf_in_do() {
    ghc_programs::check(PROGRAMS, "i2 ");
}

#[test]
fn adr0203_i3_error_messages() {
    ghc_programs::check(PROGRAMS, "i3 ");
}

fn loads_printf(imports: &str) -> bool {
    let src = format!("module Main where\n{imports}\nmain :: IO ()\nmain = putStrLn \"a\"\n");
    check_program(&[SourceText::utf8("Main.hs", &src)])
        .expect("check")
        .iter()
        .any(|(name, _)| name == "Text.Printf")
}

/// The instances for `Text` are in `Text.Printf`, so `Data.Text` does not load it.
#[test]
fn adr0203_i4_not_loaded_without_import() {
    let text = "import qualified Data.Text as T\nimport qualified Data.Text.Lazy as TL";
    assert!(!loads_printf(""));
    assert!(!loads_printf(text));
    assert!(loads_printf("import Text.Printf"));
}
