//! Root ADR 0174: a constructor that is built and taken apart in one function keeps the lazy
//! values in its fields alive.

use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;

#[test]
fn adr0174_i1_haskell_lazy_fields_compare_equal() {
    let src = r#"module Main where

i :: Int -> Int
i n = if n <= 0 then 0 else 1 + i (n - 1)

data P = P Int Int
data Q a = Q a
data S = S !Int Int

sumP :: P -> Int
sumP (P a b) = a + b

unQ :: Q a -> a
unQ (Q a) = a

sumS :: S -> Int
sumS (S a b) = a + b

fromMaybe0 :: Maybe Int -> Int
fromMaybe0 (Just n) = n
fromMaybe0 Nothing = 0

main :: IO ()
main = do
  print (fst (i 5 + 1, 'a') == 6)
  print (fst (i 5 + 1, 1 :: Int) == 6)
  print (snd ('a', i 5 + 1) == 6)
  print (sumP (P (i 5 + 1) (i 6 + 1)) == 13)
  print (unQ (Q (i 5 + 1)) == 6)
  print (fromMaybe0 (Just (i 5 + 1)) == 6)
  print (sumS (S (i 5 + 1) (i 6 + 1)) == 13)
  print (fst (show (i 5), 'a') == "5")
  print (fst (i 5 + 1, 'a') + snd ('b', i 7 + 1))
"#;
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile Haskell");
    let expected = format!("{}14\n", "True\n".repeat(8));
    assert_e2e_without_and_with_optimization(&mods, &expected);
}
