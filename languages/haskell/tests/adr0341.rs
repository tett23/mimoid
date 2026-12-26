//! ADR 0341: stock Data exposes constructor metadata and visits fields in source order.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;

#[test]
fn adr0341_i7_derived_data_rebuilds_values() {
    let source = r#"{-# LANGUAGE DeriveDataTypeable #-}
module Main where
import Data.Data

data SourcePos = SourcePos String !Int !Int
  deriving (Eq, Data, Typeable)

main :: IO ()
main =
  let x = SourcePos "file" 2 3
      c = toConstr x
  in print (showConstr c, constrIndex c, dataTypeName (dataTypeOf x),
            gmapQ (show . typeOf) x, indexConstr (dataTypeOf x) (constrIndex c) == c)
"#;
    let modules = compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
    assert_e2e_without_and_with_optimization(
        &modules,
        "(\"SourcePos\",1,\"Main.SourcePos\",[\"[Char]\",\"Int\",\"Int\"],True)\n",
    );
}

#[test]
fn adr0341_i7_standalone_data_uses_constructor_metadata() {
    let source = r#"{-# LANGUAGE StandaloneDeriving, DeriveDataTypeable #-}
module Main where
import Data.Data

data Sample a = NoSample | Sample { payload :: a } deriving (Eq)
deriving instance Data a => Data (Sample a)

field :: Data a => a
field = case cast (7 :: Int) of
  Just x -> x
  Nothing -> error "unexpected field type"

main :: IO ()
main =
  let x = Sample (7 :: Int)
      c = toConstr x
      y = fromConstrB field c :: Sample Int
  in print (showConstr c, constrFields c, constrIndex c, x == y,
            gmapT id x == x, (fromConstr (toConstr (NoSample :: Sample Int)) :: Sample Int) == NoSample)
"#;
    let modules = compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
    assert_e2e_without_and_with_optimization(
        &modules,
        "(\"Sample\",[\"payload\"],2,True,True,True)\n",
    );
}

#[test]
fn adr0341_i7_choice_traversal_changes_fields_in_order() {
    let source = r#"{-# LANGUAGE DeriveDataTypeable #-}
module Main where
import Data.Data

data Value = Empty | Pair Int Int | Named String Int
  deriving (Data, Show)

increase :: Data a => a -> [a]
increase x = case cast x of
  Nothing -> []
  Just n -> case cast ((n :: Int) + 10) of
    Nothing -> []
    Just y -> [y]

main :: IO ()
main = do
  print (gmapMp increase (Pair 1 2))
  print (gmapMo increase (Pair 1 2))
  print (gmapMp increase (Named "x" 2))
  print (gmapMo increase Empty)
"#;
    let modules = compile_program(&[SourceText::utf8("Main.hs", source)]).expect("compile");
    assert_e2e_without_and_with_optimization(
        &modules,
        "[Pair 11 12,Pair 11 2,Pair 1 12]\n[Pair 11 2,Pair 1 12]\n[Named \"x\" 12]\n[]\n",
    );
}
