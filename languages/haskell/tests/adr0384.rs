//! ADR 0384: derive Generic1 for newtypes that directly wrap the final parameter.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

#[test]
fn adr0384_i1_i2_a1_derives_direct_newtype_fields() {
    let source = r#"
{-# LANGUAGE DataKinds, DeriveGeneric, KindSignatures #-}
module Main where
import Data.Kind (Type)
import GHC.Generics

newtype Tagged (s :: Bool) (b :: Type) = Tagged { unTagged :: b }
  deriving (Generic, Generic1)

newtype Positional a = Positional a deriving Generic1

main :: IO ()
main = do
  let tag = Tagged 42 :: Tagged 'True Int
  let rep@(M1 con@(M1 field@(M1 (Par1 value)))) = from1 tag
  print (value, unTagged (to1 rep :: Tagged 'True Int))
  print (datatypeName rep, moduleName rep, packageName rep, isNewtype rep)
  print (conName con, conIsRecord con, selName field)
  let pos = Positional 7 :: Positional Int
  let posRep@(M1 (M1 posField@(M1 (Par1 posValue)))) = from1 pos
  case (to1 posRep :: Positional Int) of
    Positional restored -> print (selName posField, posValue, restored)
"#;
    let modules = compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
    assert_e2e_wasm_and_native(
        &modules,
        "(42,42)\n(\"Tagged\",\"Main\",\"main\",True)\n(\"Tagged\",True,\"unTagged\")\n(\"\",7,7)\n",
    );
}

#[test]
fn adr0384_i3_a1_rejects_nested_newtype_fields() {
    let source = "module Main where\nnewtype Nested a = Nested (Maybe a) deriving Generic1\n";
    let error = compile_program(&[SourceText::utf8("Main.hs", source)]).unwrap_err();
    assert!(
        error.contains("deriving Generic1 is not supported"),
        "{error:?}"
    );
}
