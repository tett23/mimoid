//! ADR 0313: the escapes of the literals of OCaml.
//!
//! The expected output is that of `ocamlc` 5.7.0+dev0-2026-10-06, and the literals that are errors
//! here are errors there.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_ocaml::lower::FRONTEND;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[SourceText::utf8("main.ml", source)])
}

/// An unknown escape keeps its backslash (`I4`).
#[test]
fn adr0313_i1_i4_literals_match_the_compiler() {
    let modules = compile(include_str!("adr0313_literals.ml")).expect("compile OCaml");
    assert_e2e_without_and_with_optimization(&modules, include_str!("adr0313_literals.txt"));
}

#[test]
fn adr0313_i2_invalid_escapes_are_rejected() {
    for (literal, expected) in [
        (r"'\q'", r"invalid escape `\q`"),
        (r"'\999'", r"invalid escape `\999`"),
        (r"'\o777'", r"invalid escape `\o777`"),
        (r"'\u{e9}'", r"invalid escape `\u{e9}`"),
        (r"'\u{41}'", r"invalid escape `\u{41}`"),
        (r#""\999""#, r"invalid escape `\999`"),
        (r#""\o400""#, r"invalid escape `\o400`"),
        (r#""\u{110000}""#, r"invalid escape `\u{"),
        (r#""\u{d800}""#, r"invalid escape `\u{"),
        (r#""\u{0000041}""#, r"invalid escape `\u{"),
    ] {
        let source = format!("let x =\n  {literal}\n");
        let error = compile(&source).expect_err(literal);
        assert!(
            error.contains(&format!("2:3: {expected}")),
            "{literal}: {error}"
        );
    }
}
