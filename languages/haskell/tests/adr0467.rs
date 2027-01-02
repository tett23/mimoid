//! ADR 0467: `DeriveAnyClass` and `NFData` `DefaultSignatures`.

use mimoid_hs::extensions::HaskellExtensionScope;
use mimoid_hs::program::{
    HaskellCompileOptions, check_program, compile_program, compile_program_with_options,
};
use mimoid_hs::types::Ty;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn compile_and_assert(src: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)])
        .unwrap_or_else(|e| panic!("compile failed: {e}\n{src}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

fn compile_error(src: &str) -> String {
    match compile_program(&[SourceText::utf8("Main.hs", src)]) {
        Ok(_) => panic!("expected compile failure, succeeded:\n{src}"),
        Err(e) => e.to_string(),
    }
}

fn shown(class: &str, types: &[Ty]) -> String {
    let types: Vec<String> = types.iter().map(Ty::to_string).collect();
    format!("{class} {}", types.join(" "))
}

/// I1, I3: `DeriveAnyClass` uses `DefaultSignatures` / class defaults, supports parameterized,
/// recursive, multi-parameter, constrained-GADT, and standalone deriving, and keeps `stock`
/// deriving for built-in classes.
#[test]
fn adr0467_i1_i3_derive_anyclass_uses_default_signatures_and_keeps_stock() {
    // BorderStyle-equivalent record with Show, Read, Eq, Generic, NFData.
    let border_style = r#"{-# LANGUAGE DeriveGeneric #-}
{-# LANGUAGE DeriveAnyClass #-}
module Main where

import GHC.Generics
import Control.DeepSeq

data BorderStyle =
    BorderStyle { bsCornerTL :: Char
                , bsCornerTR :: Char
                , bsCornerBR :: Char
                , bsCornerBL :: Char
                , bsHorizontal :: Char
                , bsVertical :: Char
                }
                deriving (Show, Read, Eq, Generic, NFData)

ascii :: BorderStyle
ascii = BorderStyle '+' '+' '+' '+' '-' '|'

main :: IO ()
main = do
  let s = show ascii
      parsed = read s :: BorderStyle
  print (rnf ascii)
  print (parsed == ascii)
  putStrLn (show (force ascii))
"#;
    let expected_border = "()\nTrue\nBorderStyle {bsCornerTL = '+', bsCornerTR = '+', bsCornerBR = '+', bsCornerBL = '+', bsHorizontal = '-', bsVertical = '|'}\n";
    compile_and_assert(border_style, expected_border);

    // Parameterized, recursive, empty, phantom, multi-param, constrained-GADT, and standalone.
    let poly_and_multi = r#"{-# LANGUAGE DeriveGeneric, DeriveAnyClass, DerivingStrategies, DefaultSignatures, MultiParamTypeClasses, StandaloneDeriving, GADTs #-}
module Main where

import GHC.Generics
import Control.DeepSeq
import Data.Typeable (Typeable)

data Box a = Box a
  deriving (Eq, Show, Generic, NFData)

data Tree a = Leaf a | Node (Tree a) (Tree a)
  deriving (Eq, Show, Generic, NFData)

data Empty
  deriving (Generic, NFData)

data Phantom a = Phantom
  deriving (Eq, Show, Generic, NFData)

class Tag a where
  tag :: a -> String
  tag _ = "tag"

data NoConstraint a = NoConstraint a
  deriving Tag

data Foo = Foo

class PairTag x a where
  pairTag :: x -> a -> String
  default pairTag :: (Show x, Show a) => x -> a -> String
  pairTag x a = show x ++ ":" ++ show a

data Tagged a = Tagged a
  deriving (Show, PairTag Int)

data Stand a = Stand a
  deriving (Show, Generic)

deriving anyclass instance NFData a => NFData (Stand a)
deriving instance Show a => PairTag Bool (Stand a)

data Key k where
  Key :: Eq k => k -> Key k
  deriving (Typeable, Tag)

class Eq a => SubEq a where
  subEq :: a -> a -> Bool
  default subEq :: Eq a => a -> a -> Bool
  subEq = (==)

data SubBox a = SubBox a
  deriving (Eq, SubEq)

main :: IO ()
main = do
  print (rnf (Box (1 :: Int)))
  print (rnf (Node (Leaf 'a') (Leaf 'b')))
  print (rnf (Phantom :: Phantom Foo))
  putStrLn (tag (NoConstraint Foo))
  putStrLn (pairTag (7 :: Int) (Tagged True))
  print (rnf (Stand (42 :: Int)))
  putStrLn (pairTag False (Stand 'z'))
  putStrLn (tag (Key (1 :: Int)))
  print (subEq (SubBox (3 :: Int)) (SubBox 3))
"#;
    let expected_poly = "()\n()\n()\ntag\n7:Tagged True\n()\nFalse:Stand 'z'\ntag\nTrue\n";
    compile_and_assert(poly_and_multi, expected_poly);

    // Verify inferred instance contexts on parameterized / recursive / multi-param anyclass types.
    let ctx_src = r#"{-# LANGUAGE DeriveGeneric, DeriveAnyClass, DefaultSignatures, MultiParamTypeClasses #-}
module M where

import GHC.Generics
import Control.DeepSeq

data Box a = Box a deriving (Generic, NFData)
data Tree a = Leaf a | Node (Tree a) (Tree a) deriving (Generic, NFData)
data Phantom a = Phantom deriving (Generic, NFData)

class Tag a where
  tag :: a -> String
  tag _ = "tag"

data NoCtx a = NoCtx a deriving Tag

class PairTag x a where
  pairTag :: x -> a -> String
  default pairTag :: (Show x, Show a) => x -> a -> String
  pairTag x a = show x ++ show a

data Tagged a = Tagged a deriving (Show, PairTag Int)
"#;
    let out = compile_program_with_options(
        &[SourceText::utf8("M.hs", ctx_src)],
        &HaskellCompileOptions::default(),
    )
    .expect("compile M");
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
        "Control.DeepSeq.Internal.NFData M.Box a <= Control.DeepSeq.Internal.NFData a",
        "Control.DeepSeq.Internal.NFData M.Tree a <= Control.DeepSeq.Internal.NFData a",
        "Control.DeepSeq.Internal.NFData M.Phantom a <= ",
        "M.Tag M.NoCtx a <= ",
        "M.PairTag Prelude.Int M.Tagged a <= Prelude.Show a",
    ] {
        assert!(contexts.iter().any(|c| c == want), "{want}: {contexts:?}");
    }

    // Explicit `deriving anyclass Eq` uses Eq's default method rather than stock field equality.
    let explicit_anyclass_stock = r#"{-# LANGUAGE DeriveAnyClass, DerivingStrategies #-}
module Main where
import Control.Exception

data OnlyAnyEq = OnlyAnyEq Int
  deriving anyclass Eq

main :: IO ()
main = print (OnlyAnyEq 1 == OnlyAnyEq 2)
"#;
    let err = compile_program(&[SourceText::utf8("Main.hs", explicit_anyclass_stock)]);
    // `Eq` has mutually recursive defaults `(/=)` / `(==)`, so compiling succeeds and
    // calling it does not use stock equality (or triggers stack/non-termination if forced).
    assert!(err.is_ok(), "deriving anyclass Eq should compile: {err:?}");
}

/// I2: Without `DeriveAnyClass`, both explicit `deriving anyclass` and implicit non-stock
/// deriving are rejected; with `DeriveAnyClass`, explicit `deriving stock` on a non-stock class
/// is still rejected.
#[test]
fn adr0467_i2_rejects_anyclass_when_extension_disabled() {
    let implicit = r#"{-# LANGUAGE DeriveGeneric #-}
module Main where
import GHC.Generics
import Control.DeepSeq
data T = T Int deriving (Generic, NFData)
main :: IO ()
main = print (rnf (T 1))
"#;
    let err = compile_error(implicit);
    assert!(err.contains("not supported"), "{err}");

    let explicit = r#"{-# LANGUAGE DerivingStrategies #-}
module Main where
class C a where
  m :: a -> String
  m _ = "c"
data T = T deriving anyclass C
main :: IO ()
main = putStrLn (m T)
"#;
    let err = compile_error(explicit);
    assert!(err.contains("anyclass"), "{err}");

    let standalone_implicit = r#"{-# LANGUAGE StandaloneDeriving #-}
module Main where
class C a where
  m :: a -> String
  m _ = "c"
data T = T
deriving instance C T
main :: IO ()
main = putStrLn (m T)
"#;
    let err = compile_error(standalone_implicit);
    assert!(err.contains("not supported"), "{err}");

    let standalone_explicit = r#"{-# LANGUAGE StandaloneDeriving, DerivingStrategies #-}
module Main where
class C a where
  m :: a -> String
  m _ = "c"
data T = T
deriving anyclass instance C T
main :: IO ()
main = putStrLn (m T)
"#;
    let err = compile_error(standalone_explicit);
    assert!(err.contains("anyclass"), "{err}");

    let stock_non_stock = r#"{-# LANGUAGE DeriveAnyClass, DerivingStrategies #-}
module Main where
class C a where
  m :: a -> String
  m _ = "c"
data T = T deriving stock C
main :: IO ()
main = putStrLn (m T)
"#;
    let err = compile_error(stock_non_stock);
    assert!(err.contains("not supported"), "{err}");
}

/// I1, I3: When both `DeriveAnyClass` and `GeneralizedNewtypeDeriving` are enabled on a `newtype`,
/// strategy-less deriving chooses `anyclass` for non-stock classes while `deriving newtype` still
/// chooses `newtype` and built-in stock classes stay stock/newtype.
#[test]
fn adr0467_i1_i3_newtype_strategy_precedence() {
    let both_enabled = r#"{-# LANGUAGE DeriveAnyClass, GeneralizedNewtypeDeriving, DerivingStrategies, StandaloneDeriving, DeriveGeneric #-}
module Main where
import GHC.Generics
import Control.DeepSeq

class Label a where
  label :: a -> String
  label _ = "anyclass"

instance Label Int where
  label _ = "newtype-int"

newtype ImplicitAny = ImplicitAny Int
  deriving (Eq, Show, Label)

newtype ExplicitNew = ExplicitNew Int
  deriving (Eq, Show)
  deriving newtype Label

newtype StandAny = StandAny Int
deriving instance Label StandAny

newtype StandNew = StandNew Int
deriving newtype instance Label StandNew

newtype GenericBox a = GenericBox a
  deriving (Eq, Show, Generic, NFData)

main :: IO ()
main = do
  putStrLn (label (ImplicitAny 1))
  putStrLn (label (ExplicitNew 1))
  putStrLn (label (StandAny 1))
  putStrLn (label (StandNew 1))
  print (ImplicitAny 1 == ImplicitAny 1)
  print (ExplicitNew 1)
  print (rnf (GenericBox (5 :: Int)))
"#;
    compile_and_assert(
        both_enabled,
        "anyclass\nnewtype-int\nanyclass\nnewtype-int\nTrue\nExplicitNew 1\n()\n",
    );

    // Without DeriveAnyClass, GeneralizedNewtypeDeriving still uses `newtype`.
    let gnd_only = r#"{-# LANGUAGE GeneralizedNewtypeDeriving #-}
module Main where

class C a where
  label :: a -> String
  label _ = "anyclass"

instance C Int where
  label _ = "newtype-int"

newtype OnlyGnd = OnlyGnd Int
  deriving (Show, C)

main :: IO ()
main = putStrLn (label (OnlyGnd 1))
"#;
    compile_and_assert(gnd_only, "newtype-int\n");

    // Compiler option `-XDeriveAnyClass` via HaskellExtensionScope also enables it.
    let no_pragma = r#"module Main where
class C a where
  label :: a -> String
  label _ = "anyclass"
data T = T deriving C
main :: IO ()
main = putStrLn (label T)
"#;
    let opts = HaskellCompileOptions {
        extensions: vec![HaskellExtensionScope {
            path: None,
            names: vec!["DeriveAnyClass".to_owned()],
        }],
        ..HaskellCompileOptions::default()
    };
    let out = compile_program_with_options(&[SourceText::utf8("Main.hs", no_pragma)], &opts)
        .expect("compile with extension option");
    assert_e2e_wasm_and_native(std::slice::from_ref(&out.core), "anyclass\n");
}

/// I4: `NFData` uses `Generic` `DefaultSignatures` only when `GHC.Generics` is imported;
/// without `GHC.Generics`, `Control.DeepSeq.Internal`'s `MIMOID_REQUIRED rnf` rejection holds.
#[test]
fn adr0467_i4_nfdata_derive_anyclass_requires_generics() {
    let without_generics = r#"{-# LANGUAGE DeriveAnyClass #-}
module Main where
import Control.DeepSeq
data T = T Int deriving NFData
main :: IO ()
main = return ()
"#;
    let err = compile_error(without_generics);
    assert!(
        err.contains("does not define 'rnf', which has no default definition"),
        "{err}"
    );

    // Without GHC.Generics, `GHC.Generics` is not loaded into the program.
    let no_gen_ok = r#"module Main where
import Control.DeepSeq
main :: IO ()
main = print (rnf (1 :: Int))
"#;
    let mods = check_program(&[SourceText::utf8("Main.hs", no_gen_ok)]).expect("check");
    assert!(
        mods.iter().all(|(name, _)| name != "GHC.Generics"),
        "unexpected GHC.Generics: {mods:?}"
    );

    // With GHC.Generics imported, deriving NFData without Generic fails for missing Generic.
    let generics_no_derive_generic = r#"{-# LANGUAGE DeriveAnyClass #-}
module Main where
import GHC.Generics
import Control.DeepSeq
data T = T Int deriving NFData
main :: IO ()
main = return ()
"#;
    let err = compile_error(generics_no_derive_generic);
    assert!(err.contains("GHC.Generics.Generic"), "{err}");

    // With GHC.Generics + DeriveGeneric + DeriveAnyClass, rnf evaluates nested fields deeply.
    let deep_eval = r#"{-# LANGUAGE DeriveGeneric, DeriveAnyClass #-}
module Main where
import Control.DeepSeq
import Control.Exception (ErrorCall(..), evaluate, try)
import GHC.Generics

data Inner = Inner Int String
  deriving (Generic, NFData)

data Outer = Outer Inner Inner
  deriving (Generic, NFData)

main :: IO ()
main = do
  let x = Outer (Inner 1 "ok") (Inner 2 (error "boom"))
  r <- try (evaluate (rnf x))
  case r of
    Left (ErrorCall msg) -> putStrLn msg
    Right () -> putStrLn "ok"
"#;
    compile_and_assert(deep_eval, "boom\n");
}
