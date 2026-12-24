//! ADR 0201: the failure of a pattern of `do`, transformers and `SPECIALIZE`.

mod ghc_programs;

use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;

fn check(prefix: &str) {
    ghc_programs::check(include_str!("fixtures/transformers/programs.txt"), prefix);
}

#[test]
fn adr0201_i1_do_failure_calls_fail() {
    check("i1 ");
}

#[test]
fn adr0201_i2_monad_fail_only_for_failable_patterns() {
    check("i2 ");
}

/// The programs of the investigation, and more functions of each module.
#[test]
fn adr0201_i3_matches_transformers() {
    check("i3 ");
}

#[test]
fn adr0201_i4_lazy_and_strict_state() {
    check("i4 ");
}

/// Every name of the modules has the type that GHC gives.
#[test]
fn adr0201_a2_names_have_the_types_of_ghc() {
    let source = include_str!("fixtures/transformers/names.hs");
    compile_program_with_options(
        &[SourceText::utf8("A.hs", source)],
        &HaskellCompileOptions::default(),
    )
    .expect("the names have the types");
}

/// A program that does not import the modules does not load them.
#[test]
fn adr0201_i8_no_change_without_transformers() {
    let sources = [SourceText::utf8("A.hs", "main :: IO ()\nmain = print 1\n")];
    let out = compile_program_with_options(&sources, &HaskellCompileOptions::default())
        .expect("the program compiles");
    let names = format!("{:?}", out.core);
    for part in ["Trans", "Backwards", "Contravariant"] {
        assert!(!names.contains(part), "{part}");
    }
}

#[test]
fn adr0201_i7_specialized_versions_agree() {
    check("i7 ");
}

#[test]
fn adr0201_i9_invalid_specialize_is_an_error() {
    check("i9 ");
}

/// The calls in `main` go to the versions, and only to them where the types are known.
#[test]
fn adr0201_i7_calls_use_versions() {
    let source = "\
class C a where { m :: a -> Int }
instance C Int where { m x = x }
instance C a => C [a] where { {-# SPECIALIZE instance C [Int] #-}; m = sum . map m }
f :: C a => a -> Int
f x = m x + m [x]
{-# SPECIALIZE f :: Int -> Int #-}
main :: IO ()
main = print (f (1 :: Int) + m [2 :: Int])
";
    let sources = [SourceText::utf8("A.hs", source)];
    let out = compile_program_with_options(&sources, &HaskellCompileOptions::default())
        .expect("the program compiles");
    let body = |part: &str| {
        let f = out.core.funcs.iter().find(|f| f.name.ends_with(part));
        format!(
            "{:?}",
            f.unwrap_or_else(|| panic!("no function {part}")).body
        )
    };
    let main = body("_main");
    assert!(main.contains("f__1spec0"), "{main}");
    assert!(main.contains("m__1spec0"), "{main}");
    let f = body("_f__1spec0");
    assert!(f.contains("m__1spec0"), "{f}");
    assert!(!f.contains("_dict_f_0"), "{f}");
}
