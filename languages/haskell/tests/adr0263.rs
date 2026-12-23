//! Root ADR 0263: `[X ..]` of an enumeration ends at its last constructor.
//! The outputs are GHC 9.10.3's.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn assert_output(source: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", source)])
        .unwrap_or_else(|e| panic!("{e} for\n{source}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0263_i1_enum_from_ends_at_the_last_constructor() {
    assert_output(
        r#"
import Data.Char (GeneralCategory (..))
import Data.Proxy (Proxy (..))

data C = X | Y | Z | W deriving (Show, Eq, Enum, Bounded)
data One = One deriving (Show, Enum)

main = do
  print ([X ..], [W ..], [One ..])
  print ([False ..], [LT ..], [() ..])
  print (zip [X ..] "abcdef")
  print ([PrivateUse ..], [Proxy :: Proxy Int ..])
"#,
        "([X,Y,Z,W],[W],[One])\n\
         ([False,True],[LT,EQ,GT],[()])\n\
         [(X,'a'),(Y,'b'),(Z,'c'),(W,'d')]\n\
         ([PrivateUse,NotAssigned],[Proxy])\n",
    );
}

#[test]
fn adr0263_i2_enum_from_then_ends_at_the_bounds() {
    assert_output(
        r#"
data C = X | Y | Z | W deriving (Show, Eq, Enum, Bounded)

main = do
  print ([X, Y ..], [X, Z ..], [X, W ..])
  print ([W, Z ..], [W, Y ..], [Z, X ..])
  print ([True, False ..], [GT, EQ ..])
  print (take 3 [Y, Y ..], take 3 [(), () ..])
"#,
        "([X,Y,Z,W],[X,Z],[X,W])\n\
         ([W,Z,Y,X],[W,Y],[Z,X])\n\
         ([True,False],[GT,EQ,LT])\n\
         ([Y,Y,Y],[(),(),()])\n",
    );
}

#[test]
fn adr0263_i3_handwritten_instances_use_the_default() {
    assert_output(
        r#"
import Control.Exception

data H = HA | HB | HC deriving Show
instance Enum H where
  fromEnum HA = 0
  fromEnum HB = 1
  fromEnum HC = 2
  toEnum 0 = HA
  toEnum 1 = HB
  toEnum 2 = HC
  toEnum _ = error "bad"

main = do
  print (take 3 [HA ..])
  r <- try (evaluate (length (show [HA ..])))
  putStrLn (either (\(ErrorCall m) -> m) show r)
"#,
        "[HA,HB,HC]\n\
         bad\n",
    );
}
