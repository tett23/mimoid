//! ADR 0221: the rest of GHC2021.

mod ghc_programs;

use mimoid_hs::program::{HaskellCompileOptions, compile_program, compile_program_with_options};
use mimoid_hs::types::Ty;
use mimoid_lang_common::cli::SourceText;

#[test]
fn adr0221_i1_programs_match_ghc() {
    ghc_programs::check(include_str!("adr0221/programs.txt"), "");
}

/// The programs of the survey that GHC accepts, but the one that calls C (`adr0184.rs` does).
#[test]
fn adr0221_a1_survey_matches_ghc() {
    ghc_programs::check_together(include_str!("adr0221/survey.txt"));
}

/// The programs of the survey that mimoid rejects.
#[test]
fn adr0221_a1_survey_errors_match_ghc() {
    ghc_programs::check(include_str!("adr0221/survey-errors.txt"), "");
}

const DERIVING: &str = include_str!("adr0221/deriving.txt");

/// The contexts of derived instances, standalone `deriving`, and `deriving` for a newtype.
#[test]
fn adr0221_i7_derived_contexts() {
    ghc_programs::check(DERIVING, "context");
    let source = "module M where
data P a = P Int deriving Show
data R a = R a [R a] deriving Show
data O a = O (Maybe a) deriving (Eq, Ord)
data H f g a = H (f (g a)) deriving Show
";
    let options = HaskellCompileOptions::default();
    let out = compile_program_with_options(&[SourceText::utf8("M.hs", source)], &options).unwrap();
    let contexts: Vec<String> = out
        .interface
        .instances
        .iter()
        .map(|i| {
            let context: Vec<String> = i.context.iter().map(|p| shown(&p.class, &p.args)).collect();
            format!("{} <= {}", shown(&i.class, &i.heads), context.join(", "))
        })
        .collect();
    for want in [
        "Prelude.Show M.P a <= ",
        "Prelude.Show M.R a <= Prelude.Show a",
        "Prelude.Eq M.O a <= Prelude.Eq a",
        "Prelude.Ord M.O a <= Prelude.Ord a",
        "Prelude.Show M.H a b c <= Prelude.Show a (b c)",
    ] {
        assert!(contexts.iter().any(|c| c == want), "{want}: {contexts:?}");
    }
}

fn shown(class: &str, types: &[Ty]) -> String {
    let types: Vec<String> = types.iter().map(Ty::to_string).collect();
    format!("{class} {}", types.join(" "))
}

#[test]
fn adr0221_i7_standalone_deriving() {
    ghc_programs::check(DERIVING, "standalone");
}

#[test]
fn adr0221_i8_newtype_deriving() {
    ghc_programs::check(DERIVING, "newtype");
}

#[test]
fn adr0221_i9_generic() {
    ghc_programs::check(DERIVING, "generic");
}

#[test]
fn adr0221_i1_constraint_kinds() {
    ghc_programs::check(DERIVING, "constraint");
}

#[test]
fn adr0221_a1_unsupported_deriving_is_named() {
    for (class, message) in [
        (
            "Lift",
            "deriving Lift needs TemplateHaskell, which is not supported (ADR 0221)",
        ),
        ("Data", "deriving Data is not supported (ADR 0221)"),
        ("Generic1", "deriving Generic1 is not supported (ADR 0221)"),
    ] {
        for deriving in [
            format!("data T a = T a deriving ({class})"),
            format!("data T a = T a\nderiving instance {class} (T a)"),
        ] {
            let source = format!("module Main where\n{deriving}\nmain = print 1\n");
            let error = compile_program(&[SourceText::utf8("A.hs", source)]).unwrap_err();
            assert!(error.contains(message), "{deriving}: {error}");
        }
    }
}
