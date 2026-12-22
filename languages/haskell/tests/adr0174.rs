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

/// Every field below was read after the `Drop` of the constructor had freed its thunk, or is
/// a neighbouring form that was already right.
#[test]
fn adr0174_i1_haskell_lazy_fields_match_literal_patterns() {
    let src = r#"module Main where

int :: Int
int = 7

integer :: Integer
integer = 7

char :: Char
char = 'q'

double :: Double
double = 7.5

string :: String
string = "ab"

bool :: Bool
bool = True

justInt :: Maybe Int
justInt = Just 7

f :: Int -> Int
f n = if n > 100 then f (n - 1) else n

check :: String -> Bool -> IO ()
check name ok = putStrLn (name ++ (if ok then " ok" else " wrong"))

main :: IO ()
main = do
  check "list" (case [int] of { [7] -> True; _ -> False })
  check "tuple" (case (int, 4 :: Int) of { (7, 4) -> True; _ -> False })
  check "Just Int" (case Just int of { Just 7 -> True; _ -> False })
  check "Int" (case int of { 7 -> True; _ -> False })
  check "==" (if int == 7 then True else False)
  check "Just Integer" (case Just integer of { Just 7 -> True; _ -> False })
  check "Just Char" (case Just char of { Just 'q' -> True; _ -> False })
  check "Just Double" (case Just double of { Just 7.5 -> True; _ -> False })
  check "Just String" (case Just string of { Just "ab" -> True; _ -> False })
  check "Just Bool" (case Just bool of { Just True -> True; _ -> False })
  check "Just call" (case Just (f 7) of { Just 7 -> True; _ -> False })
  check "top-level Just" (case justInt of { Just 7 -> True; _ -> False })
  check "local" (let y = 7 :: Int in case Just y of { Just 7 -> True; _ -> False })
"#;
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile Haskell");
    let names = [
        "list",
        "tuple",
        "Just Int",
        "Int",
        "==",
        "Just Integer",
        "Just Char",
        "Just Double",
        "Just String",
        "Just Bool",
        "Just call",
        "top-level Just",
        "local",
    ];
    let expected: String = names.iter().map(|name| format!("{name} ok\n")).collect();
    assert_e2e_without_and_with_optimization(&mods, &expected);
}
