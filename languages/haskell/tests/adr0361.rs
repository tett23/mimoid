//! ADR 0361: a constrained constructor can accompany the redundant Typeable deriving clause.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::run_wasm_and_native;

const KEY: &str = r#"{-# LANGUAGE GADTs, StandaloneDeriving, DeriveDataTypeable #-}
module Main where

import Data.Typeable (Typeable)

class Hash k where hash :: k -> Int
instance Hash Int where hash = id

data Key k r where
  Key :: (Typeable k, Hash k, Eq k) => k -> Key k r
  deriving Typeable

deriving instance Eq (Key k r)

main :: IO ()
main = print [Key (1 :: Int) == Key 1, Key (1 :: Int) == Key 2]
"#;

#[test]
fn adr0361_i1_a1_redundant_typeable_preserves_comparisons() {
    for source in [KEY.to_owned(), KEY.replace("  deriving Typeable\n", "")] {
        let modules = compile_program(&[SourceText::utf8("Main.hs", source.as_str())]).unwrap();
        let (wasm, native) = run_wasm_and_native(&modules, false);
        assert_eq!(wasm, b"[True,False]\n");
        assert_eq!(native, b"[True,False]\n");
    }
}

#[test]
fn adr0361_i2_typeable_does_not_admit_other_attached_derivations() {
    let source = KEY.replace("deriving Typeable", "deriving (Typeable, Show)");
    let error = compile_program(&[SourceText::utf8("Main.hs", source.as_str())]).unwrap_err();
    assert!(error.contains("the constructor 'Key' has type variables or a context of its own"));
}

#[test]
fn adr0361_i3_independent_existential_fields_remain_distinct() {
    let source = r#"{-# LANGUAGE GADTs, StandaloneDeriving #-}
module Main where

data Hidden where
  Hide :: Eq a => a -> Hidden

deriving instance Eq Hidden

main :: IO ()
main = print True
"#;
    let error = compile_program(&[SourceText::utf8("Main.hs", source)]).unwrap_err();
    assert!(error.contains("type mismatch"), "{error}");
}
