//! ADR 0200: `NonEmpty`, `Data.List.NonEmpty` and `Data.Foldable1`.
//!
//! The expected results are those of GHC 9.10.3.

mod ghc_programs;

use mimoid_hs::lower::HASKELL_GRAMMAR;
use mimoid_hs::program::{
    HaskellCompileOptions, compile_base_library_module_with_parser_and_options, compile_program,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::peghs::PeghsGrammar;

fn matches(source: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", source)])
        .expect("the program should compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

/// Each function of `Data.List.NonEmpty` with one element, with more, with an infinite list,
/// and with undefined parts.
#[test]
fn adr0200_i1_matches_ghc() {
    matches(
        include_str!("fixtures/nonempty/functions.hs"),
        include_str!("fixtures/nonempty/functions.txt"),
    );
}

/// The default methods of `Foldable1` from `foldMap1` and from `foldrMap1`, too.
#[test]
fn adr0200_i1_foldable1_matches_ghc() {
    matches(
        include_str!("fixtures/nonempty/foldable1.hs"),
        include_str!("fixtures/nonempty/foldable1.txt"),
    );
}

/// `initsNE` and `tailsNE` of text and bytestring, at their types in GHC.
#[test]
fn adr0200_i1_text_and_bytestring_match_ghc() {
    matches(
        include_str!("fixtures/nonempty/text.hs"),
        include_str!("fixtures/nonempty/text.txt"),
    );
}

/// Every name of the modules has the type that GHC gives.
#[test]
fn adr0200_a2_names_have_the_types_of_ghc() {
    matches(include_str!("fixtures/nonempty/names.hs"), "'a'\n");
}

/// What another compiler sees of the modules.
#[test]
fn adr0200_i3_hidden_without_import() {
    let grammar = PeghsGrammar::load(HASKELL_GRAMMAR, None).expect("the grammar");
    let parser =
        move |_: &str, text: &str| match grammar.parse_raw_cbor_cst_bytes(text.as_bytes())? {
            (0, cbor) => Ok(cbor),
            (rc, _) => Err(format!("rc={rc}")),
        };
    for (module, visible) in [("Prelude", false), ("Data.List.NonEmpty", true)] {
        let out = compile_base_library_module_with_parser_and_options(
            module,
            &HaskellCompileOptions::default(),
            &parser,
        )
        .unwrap_or_else(|e| panic!("{module}: {e}"));
        let interface = out.interface;
        let types: Vec<&str> = interface.data_types.iter().map(|d| &*d.name).collect();
        assert_eq!(types.contains(&"NonEmpty"), visible, "{module}: {types:?}");
        assert!(interface.exports.iter().all(|e| e.name != "sconcat"));
    }
}

/// The default of `sconcat` combines from the right.
#[test]
fn adr0200_i4_sconcat_default() {
    matches(
        r#"module Main where
import Data.List.NonEmpty (NonEmpty (..))
import Data.Semigroup

newtype P = P String deriving Show
instance Semigroup P where
  P a <> P b = P ("(" ++ a ++ b ++ ")")

newtype Q = Q String deriving Show
instance Semigroup Q where
  sconcat (Q a :| as) = Q ("[" ++ a ++ concat [b | Q b <- as] ++ "]")

main :: IO ()
main = do
  print (sconcat (P "a" :| [P "b", P "c"]), P "a" <> (P "b" <> P "c"))
  print (sconcat (P "a" :| []))
  print (Q "a" <> Q "b", mconcat [["x"], ["y"]])
"#,
        "(P \"(a(bc))\",P \"(a(bc))\")\nP \"a\"\n(Q \"[ab]\",[\"x\",\"y\"])\n",
    );
}

/// The programs of the ADR, and the names that a program sees (I2 and I3).
#[test]
fn adr0200_a1_programs_match_ghc() {
    ghc_programs::check(include_str!("fixtures/nonempty/programs.txt"), "");
}

/// `Foldable1` and `Bifoldable1` of the types of `Data.Monoid`, `Data.Semigroup` and `Data.Functor`.
#[test]
fn adr0200_a1_more_instances() {
    matches(
        include_str!("fixtures/nonempty/more_instances.hs"),
        include_str!("fixtures/nonempty/more_instances.txt"),
    );
}
