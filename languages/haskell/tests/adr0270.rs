//! ADR 0270: pattern synonyms take the dictionaries of their constraints.

mod ghc_programs;

use mimoid_hs::program::{
    HaskellCompileOptions, compile_program_with_options, compile_with_bodies,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

const PROGRAMS: &str = include_str!("adr0270/programs.txt");

#[test]
fn adr0270_i1_i2_synonyms_match_ghc() {
    ghc_programs::check(PROGRAMS, "synonym");
}

#[test]
fn adr0270_i3_invalid_synonyms_are_errors() {
    ghc_programs::check(PROGRAMS, "invalid");
}

#[test]
fn adr0270_i4_definition_order_does_not_matter() {
    ghc_programs::check(PROGRAMS, "order");
}

#[test]
fn adr0270_i5_exported_synonyms_work_at_two_types() {
    ghc_programs::check(PROGRAMS, "exported");
}

/// `module M` in an export list.
#[test]
fn adr0270_i5_modules_export_the_synonyms_that_they_import() {
    ghc_programs::check(PROGRAMS, "reexported");
}

#[test]
fn adr0270_i6_unconstrained_synonyms_take_no_dictionary() {
    let source = "{-# LANGUAGE PatternSynonyms #-}
pattern P x = (x, True)
pattern One = 1
main = print (case ('a', True) of { P c -> c; _ -> 'b' }, P 'c', One :: Int)
";
    let out = compile_program_with_options(
        &[SourceText::utf8("Main.hs", source)],
        &HaskellCompileOptions::default(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let params = |name: &str| {
        let f = out.core.funcs.iter().find(|f| f.name == name);
        f.unwrap_or_else(|| panic!("no function {name}"))
            .params
            .len()
    };
    assert_eq!(params("Main__1match_P"), 1);
    assert_eq!(params("Main__P"), 1);
    // `Eq` and `Num`.
    assert_eq!(params("Main__1match_One"), 3);
}

/// The base library infers the bodies of functions with signatures at their first use
/// (ADR 0283).
#[test]
fn adr0270_i5_library_bodies_on_demand_use_synonyms() {
    let main = r#"{-# LANGUAGE PatternSynonyms #-}
import B
main = do
  print (isOne (1 :: Int), isOne (1.5 :: Double), case 'c' of { Later n -> n })
  print (halves (12 :: Int), rename (True, 'c', 3), first (3 :: Int, 'd'))
  print (case (1 :: Integer) of { One -> One + 1; n -> n } , case (8 :: Int) of { Half n -> n; _ -> 0 })
"#;
    let library = r#"{-# LANGUAGE PatternSynonyms, ViewPatterns #-}
module B where

pattern One = 1

pattern Half n <- (half -> Just n)

pattern R {flag, name} <- (flag, name, 3) where R f n = (f, n, 3)

pattern Later :: Int -> Char
pattern Later n <- (code -> n)

pattern Pair {first, second} = (first, second)

half :: Integral a => a -> Maybe a
half n = if even n then Just (n `div` 2) else Nothing

code :: Char -> Int
code = length . show

isOne :: (Eq a, Num a) => a -> Bool
isOne One = True
isOne _ = False

halves :: Integral a => a -> Int
halves (Half (Half _)) = 2
halves (Half _) = 1
halves _ = 0

rename :: (Bool, Char, Int) -> (Bool, Char, Int)
rename r = r {name = if flag r then 'x' else 'y'}
"#;
    let files = [
        SourceText::utf8("Main.hs", main),
        SourceText::utf8("B.hs", library),
    ];
    for all in [false, true] {
        let (out, _) = compile_with_bodies(&files, &HaskellCompileOptions::default(), all)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_e2e_wasm_and_native(&[out.core], "(True,False,3)\n(2,(True,'x',3),3)\n(2,4)\n");
    }
}
