//! Regression tests for Idris 2 v0.8.0 Docker comparison fixes.

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(src: &str, expected: &str) {
    let inputs = [(Path::new("Main.idr"), src)];
    let mods = compile_program(&FRONTEND, &inputs).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

fn assert_program_prints(inputs: &[(&str, &str)], expected: &str) {
    let inputs: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    let mods = compile_program(&FRONTEND, &inputs).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

fn assert_compile_err_contains(src: &str, needle: &str) {
    let inputs = [(Path::new("Main.idr"), src)];
    let err = compile_program(&FRONTEND, &inputs).expect_err("expected compile error");
    assert!(
        err.contains(needle),
        "expected error containing {needle:?}, got: {err}"
    );
}

#[test]
fn list_append_infix_and_prefix() {
    let tree = r#"module Data.SortedBinTree

import public Data.Nat

%default total

public export
data SortedBinTree1 : (mi, ma : Nat) -> Type where
  Leaf : (x : Nat) -> SortedBinTree1 x x
  Node : (left : SortedBinTree1 lmi lma) -> (right : SortedBinTree1 rmi rma) -> lma `LT` rmi => SortedBinTree1 lmi rma

export
toList : SortedBinTree1 mi ma -> List Nat
toList (Leaf x)          = [x]
toList (Node left right) = toList left ++ toList right
"#;
    let main = r#"module Main

import Data.SortedBinTree

main : IO ()
main = do
  printLn (toList (Leaf 5))
  printLn (toList (Node (Leaf 1) (Leaf 3)))
  printLn (toList (Node (Node (Leaf 1) (Leaf 3)) (Leaf 10)))
  printLn (the (List Nat) [] ++ [7, 8])
  printLn ((++) [1, 2] [3])
"#;
    assert_program_prints(
        &[("Main.idr", main), ("Data/SortedBinTree.idr", tree)],
        "[5]\n[1, 3]\n[1, 3, 10]\n[7, 8]\n[1, 2, 3]\n",
    );
}

#[test]
fn function_on_infix_and_prefix() {
    let const_mod = r#"module Data.Functor.Const

public export
record Const (a : Type) (b : Type) where
  constructor MkConst
  getConst : a

public export
Eq a => Eq (Const a b) where
  (==) = (==) `on` getConst

public export
Ord a => Ord (Const a b) where
  compare = compare `on` getConst
"#;
    let main = r#"module Main

import Data.Functor.Const

addLen : String -> String -> Nat
addLen = on (+) length

eqLen : String -> String -> Bool
eqLen = (==) `on` length

main : IO ()
main = do
  printLn (getConst (MkConst 42))
  printLn (MkConst 1 == MkConst 1)
  printLn (MkConst 1 == MkConst 2)
  printLn (addLen "hi" "world")
  printLn (eqLen "ab" "cd")
  printLn (eqLen "ab" "cde")
"#;
    assert_program_prints(
        &[("Main.idr", main), ("Data/Functor/Const.idr", const_mod)],
        "42\nTrue\nFalse\n7\nTrue\nFalse\n",
    );
}

#[test]
fn list_intersperse_handles_empty_single_and_many() {
    assert_prints(
        r#"module Main

import Data.List

main : IO ()
main = do
  printLn (intersperse "," (the (List String) []))
  printLn (intersperse "," ["a"])
  printLn (intersperse "," ["a", "b", "c"])
  printLn (intersperse 0 [1, 2, 3])
"#,
        "[]\n[\"a\"]\n[\"a\", \",\", \"b\", \",\", \"c\"]\n[1, 0, 2, 0, 3]\n",
    );
}

#[test]
fn string_pad_left_handles_ascii_and_utf8() {
    assert_prints(
        r#"module Main

import Data.String

main : IO ()
main = do
  putStrLn (padLeft 2 '0' "7")
  putStrLn (padLeft 2 '0' "12")
  putStrLn (padLeft 2 '0' "123")
  putStrLn (padLeft 0 'x' "ab")
  putStrLn (padLeft 4 'é' "a")
"#,
        "07\n12\n123\nab\néééa\n",
    );
}

#[test]
fn double_pi_constant() {
    assert_prints(
        r#"module Main

toRadians : Double -> Double
toRadians x = (x / 180.0) * pi

main : IO ()
main = do
  printLn (pi > 3.14159 && pi < 3.1416)
  printLn (toRadians 180.0 == pi)
"#,
        "True\nTrue\n",
    );
}

#[test]
fn snoc_list_fish_operator() {
    assert_prints(
        r#"module Main

main : IO ()
main = do
  printLn ([<] <>> the (List Int) [])
  printLn ([< 1, 2, 3] <>> [4, 5])
  printLn ((<>>) [< "a", "b"] ["c"])
"#,
        "[]\n[1, 2, 3, 4, 5]\n[\"a\", \"b\", \"c\"]\n",
    );
}

#[test]
fn semigroup_string_instance() {
    assert_prints(
        r#"module Main

joinTwo : Semigroup a => a -> a -> a
joinTwo x y = x <+> y

main : IO ()
main = do
  putStrLn ("foo" <+> "bar")
  putStrLn (joinTwo "a" "b")
"#,
        "foobar\nab\n",
    );
}

#[test]
fn functor_map_operator() {
    assert_prints(
        r#"module Main

data Box a = MkBox a

Functor Box where
  map f (MkBox x) = MkBox (f x)

unbox : Box a -> a
unbox (MkBox x) = x

wrapIO : HasIO io => Int -> io Int
wrapIO n = (+ 1) <$> pure n

main : IO ()
main = do
  printLn ((+ 1) <$> Just 41)
  printLn ((+ 1) <$> the (Maybe Int) Nothing)
  printLn ((* 2) <$> [1, 2, 3])
  printLn (unbox ((+ 10) <$> MkBox 5))
  v <- (+ 1) <$> pure 9
  printLn v
  w <- wrapIO 4
  printLn w
"#,
        "Just 42\nNothing\n[2, 4, 6]\n15\n10\n5\n",
    );
}

#[test]
fn functor_map_operator_rejects_non_functor() {
    assert_compile_err_contains(
        r#"module Main

data Plain a = MkPlain a

main : IO ()
main = printLn ((+ 1) <$> MkPlain 1)
"#,
        "no implementation of `Functor` for `Main.Plain`",
    );
}

#[test]
fn vect_from_list() {
    assert_prints(
        r#"module Main

import Data.Vect

alphabets : Vect 36 Char
alphabets = fromList $ unpack "0123456789abcdefghijklmnopqrstuvwxyz"

vlen : Vect n a -> Nat
vlen [] = 0
vlen (_ :: xs) = S (vlen xs)

main : IO ()
main = do
  printLn (vlen alphabets)
  printLn (vlen (the (Vect 3 Int) (fromList [1, 2, 3])))
"#,
        "36\n3\n",
    );
}

#[test]
fn show_con_and_show_arg() {
    let const_mod = r#"module Data.Functor.Const

public export
record Const (a : Type) (b : Type) where
  constructor MkConst
  getConst : a

public export
Show a => Show (Const a b) where
  showPrec p = showCon p "MkConst" . showArg . getConst
"#;
    let main = r#"module Main

import Data.Functor.Const

main : IO ()
main = do
  putStrLn (show (the (Const Int ()) (MkConst 42)))
  putStrLn (show (the (Const Int ()) (MkConst (-5))))
  putStrLn (showCon Open "Box" (showArg "hi"))
  putStrLn (showCon App "Box" (showArg "hi"))
"#;
    assert_program_prints(
        &[("Main.idr", main), ("Data/Functor/Const.idr", const_mod)],
        "MkConst 42\nMkConst (-5)\nBox \"hi\"\n(Box \"hi\")\n",
    );
}

#[test]
fn concat_strings_and_lists() {
    assert_prints(
        r#"module Main

import Data.List

main : IO ()
main = do
  putStrLn (concat (intersperse "/" ["a", "b", "c"]))
  putStrLn (concat (the (List String) []))
  printLn (concat (the (List (List Int)) [[1, 2], [], [3, 4]]))
"#,
        "a/b/c\n\n[1, 2, 3, 4]\n",
    );
}

#[test]
fn elem_index_list_and_vect() {
    assert_prints(
        r#"module Main

import Data.List

main : IO ()
main = do
  printLn (elemIndex 'c' (unpack "abcd"))
  printLn (elemIndex 'z' (unpack "abcd"))
  printLn (elemIndex 20 [10, 20, 30])
"#,
        "Just 2\nNothing\nJust 1\n",
    );
    assert_prints(
        r#"module Main

import Data.Vect

toNat : Fin n -> Nat
toNat FZ = Z
toNat (FS k) = S (toNat k)

alphabets : Vect 36 Char
alphabets = fromList $ unpack "0123456789abcdefghijklmnopqrstuvwxyz"

main : IO ()
main = do
  printLn (map toNat (elemIndex 'a' alphabets))
  printLn (map toNat (elemIndex 'Z' alphabets))
"#,
        "Just 10\nNothing\n",
    );
}

#[test]
fn pure_applied_with_dollar() {
    assert_prints(
        r#"module Main

checkPos : HasIO io => Int -> io Bool
checkPos n = do
  pure $
    if n > 0
       then True
       else False

main : IO ()
main = do
  a <- checkPos 3
  b <- checkPos 0
  printLn a
  printLn b
  printLn (the (Maybe Int) (pure $ 7))
"#,
        "True\nFalse\nJust 7\n",
    );
}

#[test]
fn double_floor_and_ceiling() {
    assert_prints(
        r#"module Main

roundDouble : Num a => Double -> a
roundDouble v =
  let f  := floor v
      v' := if v - f < 0.5 then f else ceiling v
   in fromInteger $ cast v'

main : IO ()
main = do
  printLn (map floor [3.9, -1.2, -0.5, -0.0, 1.0e20, -1.0e20, 1.0 / 0.0, -1.0 / 0.0, 0.0 / 0.0])
  printLn (map ceiling [3.1, -1.9, -0.5, -0.0, 1.0e20, -1.0e20, 1.0 / 0.0, -1.0 / 0.0, 0.0 / 0.0])
  printLn [the Int (roundDouble 2.3), roundDouble 2.5, roundDouble (-2.3), roundDouble (-2.7)]
"#,
        "[3.0, -2.0, -1.0, -0.0, 1e20, -1e20, +inf.0, -inf.0, +nan.0]\n\
         [4.0, -1.0, -0.0, -0.0, 1e20, -1e20, +inf.0, -inf.0, +nan.0]\n\
         [2, 3, -2, -3]\n",
    );
}

#[test]
fn double_pow() {
    assert_prints(
        r#"module Main

main : IO ()
main = do
  printLn [pow 2.0 3.0, pow 2.0 1.5, pow 2.0 (-1.0), pow 2.0 0.0, pow (-2.0) 3.0, pow (-2.0) 0.5, pow 0.0 0.0, pow (-0.0) (-1.0), pow 1.0 (0.0 / 0.0), pow (0.0 / 0.0) 0.0]
  printLn [pow (-1.0) (1.0 / 0.0), pow (-1.0) (-1.0 / 0.0), pow (-1.0 / 0.0) (-3.0), pow (-1.0 / 0.0) (-2.0), pow (-1.0 / 0.0) 3.0, pow (-0.0) 3.0, pow (-0.0) 2.0, pow (-0.0) (-2.0)]
  printLn (map (pow 2) [0.0, 1.0, 2.0, 3.0])
"#,
        "[8.0, 2.8284271247461903, 0.5, 1.0, -8.0, +nan.0, 1.0, -inf.0, 1.0, 1.0]\n\
         [1.0, 1.0, -0.0, 0.0, -inf.0, -0.0, 0.0, +inf.0]\n\
         [1.0, 2.0, 4.0, 8.0]\n",
    );
}
