//! ADR 0341 §3: constructor casts preserve type identity and laziness.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

const SOURCE: &str = r#"
module Main where
import Data.Typeable

data LeftBox a = LeftBox Int
data RightBox a = RightBox Int
data PairBox a b = PairBox Int

main :: IO ()
main = do
  print (case gcast1 [LeftBox 42 :: LeftBox Bool] :: Maybe [LeftBox Bool] of
           Just [LeftBox n] -> n
           _ -> 0)
  print (case gcast1 (error "cast forced input" :: [LeftBox Bool]) :: Maybe [RightBox Bool] of
           Nothing -> True
           _ -> False)
  print (case gcast1 (error "cast forced input" :: [PairBox Int Bool]) :: Maybe [PairBox Char Bool] of
           Nothing -> True
           _ -> False)
  print (case gcast2 [PairBox 43 :: PairBox Int Bool] :: Maybe [PairBox Int Bool] of
           Just [PairBox n] -> n
           _ -> 0)
  print (case gcast2 [PairBox 43 :: PairBox Int Bool] :: Maybe [Either Int Bool] of
           Nothing -> True
           _ -> False)
  print (case gcast1 (error "cast forced input" :: [LeftBox Bool]) :: Maybe [LeftBox Bool] of
           Just _ -> True
           Nothing -> False)
  print (typeOf1 (error "typeOf1 forced input" :: PairBox Int Bool) == typeOf1 (PairBox 0 :: PairBox Int Char))
  print (typeOf1 (PairBox 0 :: PairBox Int Bool) == typeOf1 (PairBox 0 :: PairBox Char Bool))
"#;

#[test]
fn adr0341_i7_casts_compare_constructors_without_evaluating_payloads() {
    let modules = compile_program(&[SourceText::utf8("Main.hs", SOURCE)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, "42\nTrue\nTrue\n43\nTrue\nTrue\nTrue\nFalse\n");
}
