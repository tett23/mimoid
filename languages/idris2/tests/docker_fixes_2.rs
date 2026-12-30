//! Regression tests for Idris 2 v0.8.0 Docker comparison fixes (round 2).

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(src: &str, expected: &str) {
    let inputs = [(Path::new("Main.idr"), src)];
    let mods = compile_program(&FRONTEND, &inputs).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn map_partial_and_value_for_list_and_maybe() {
    assert_prints(
        r#"module Main

import Data.List

show_record : String -> List (String, String) -> String
show_record adt_name fields =
  adt_name <+> " { " <+> (concat $ intersperse "; " $ map (\(a, b) => a <+> " = " <+> b) $ fields) <+> " }"

applyTo : (a -> b) -> a -> b
applyTo f x = f x

main : IO ()
main = do
  putStrLn (show_record "Point" [("x", "1"), ("y", "2")])
  printLn (applyTo (map (+ 1)) [1, 2, 3])
  printLn (the (List Int) (applyTo (applyTo map (* 2)) [3, 4]))
  printLn (map (+ 10) (the (Maybe Int) (Just 5)))
  printLn (map (+ 10) (the (Maybe Int) Nothing))
"#,
        "Point { x = 1; y = 2 }\n[2, 3, 4]\n[6, 8]\nJust 15\nNothing\n",
    );
}

#[test]
fn fin_ord_and_eq_compare_underlying_nat() {
    assert_prints(
        r#"module Main

import Data.Vect

alphabets : Vect 36 Char
alphabets = fromList $ unpack "0123456789abcdefghijklmnopqrstuvwxyz"

finToInteger' : Fin n -> Integer
finToInteger' FZ = 0
finToInteger' (FS k) = 1 + finToInteger' k

stringToNat' : Fin 36 -> String -> Maybe Integer
stringToNat' base str =
  if str == "" then Nothing else go (finToInteger' base) 1 0 $ reverse $ unpack str
  where
    go : Integer -> Integer -> Integer -> List Char -> Maybe Integer
    go base' yoyo acc [] = Just acc
    go base' yoyo acc (chr :: xs) = do
      i <- elemIndex chr alphabets
      if i < base then go base' (base' * yoyo) (acc + finToInteger' i * yoyo) xs else Nothing

main : IO ()
main = do
  printLn (stringToNat' 16 "ff")
  printLn (stringToNat' 16 "1g")
  printLn (stringToNat' 10 "42")
  printLn ((the (Fin 5) 2) == (the (Fin 5) 2))
  printLn ((the (Fin 5) 2) /= (the (Fin 5) 3))
  printLn ((the (Fin 5) 2) <= (the (Fin 5) 2))
  printLn ((the (Fin 5) 3) > (the (Fin 5) 1))
  printLn ((the (Fin 5) 1) >= (the (Fin 5) 2))
  printLn (compare (the (Fin 5) 1) (the (Fin 5) 3))
  printLn (compare (the (Fin 5) 3) (the (Fin 5) 3))
  printLn (compare (the (Fin 5) 4) (the (Fin 5) 2))
"#,
        "Just 255\nNothing\nJust 42\nTrue\nTrue\nTrue\nTrue\nFalse\nLT\nEQ\nGT\n",
    );
}

#[test]
fn prim_io_infers_eq_operand_type() {
    let core = r#"module NCurses.Core

%foreign "C:ncurses_err,libncurses-idris,curses-helpers.h"
prim__err : PrimIO Int

%foreign "C:delwin,libncurses,ncurses.h"
prim__deleteWindow : AnyPtr -> PrimIO Int

export
data Window = Win AnyPtr

export
deleteWindow : HasIO io => Window -> io Bool
deleteWindow (Win win) = do
  err <- primIO $ prim__err
  res <- primIO $ prim__deleteWindow win
  pure $
    if res == err
       then False
       else True
"#;
    let main = r#"module Main

import NCurses.Core

main : IO ()
main = putStrLn "ok"
"#;
    let inputs = [
        (Path::new("Main.idr"), main),
        (Path::new("NCurses/Core.idr"), core),
    ];
    compile_program(&FRONTEND, &inputs).expect("compile NCurses.Core primIO eq");
}

#[test]
fn fin_to_integer_and_fin_to_nat() {
    assert_prints(
        r#"module Main

import Data.Vect

alphabets : Vect 36 Char
alphabets = fromList $ unpack "0123456789abcdefghijklmnopqrstuvwxyz"

stringToNat' : Fin 36 -> String -> Maybe Integer
stringToNat' base str =
  if str == "" then Nothing else go (finToInteger base) 1 0 $ reverse $ unpack str
  where
    go : Integer -> Integer -> Integer -> List Char -> Maybe Integer
    go base' yoyo acc [] = Just acc
    go base' yoyo acc (chr :: xs) = do
      i <- elemIndex chr alphabets
      if i < base then go base' (base' * yoyo) (acc + finToInteger i * yoyo) xs else Nothing

main : IO ()
main = do
  printLn (stringToNat' 16 "ff")
  printLn (stringToNat' 16 "1g")
  printLn (finToInteger (the (Fin 36) 35))
  printLn (finToNat (the (Fin 10) 7))
  printLn (finToNat (the (Fin 1) 0))
  printLn (map finToInteger [the (Fin 5) 0, the (Fin 5) 3, the (Fin 5) 4])
  printLn (integerToNat <$> stringToNat' 16 "ff")
  printLn (integerToNat (-5))
  printLn (strUncons "")
  printLn (strUncons "hi")
"#,
        "Just 255\nNothing\n35\n7\n0\n[0, 3, 4]\nJust 255\n0\nNothing\nJust ('h', \"i\")\n",
    );
}
