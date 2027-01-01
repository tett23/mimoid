//! Overloaded `::` and `Nil` constructors resolve according to expected and operand types.

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn data_list_sorted_compiles_with_list_cons_on_rhs() {
    let sorted = r#"module Data.List.Sorted
import public Data.So
%default total
mutual
  public export
  data SortedList : Type where
    Nil  : SortedList
    (::) : (x : Nat) -> (xs : SortedList) -> LTEHead x xs => SortedList
  public export
  data LTEHead : Nat -> SortedList -> Type where
    NoHead   : LTEHead n []
    SomeHead : So (n < x) -> LTEHead n $ (x::xs) @{_}
public export
length : SortedList -> Nat
length []      = Z
length (_::xs) = S $ length xs
public export
toList : SortedList -> List Nat
toList []      = []
toList (x::xs) = x :: toList xs
"#;
    let main = r#"module Main
import Data.List.Sorted

main : IO ()
main = do
  printLn (length [])
  printLn (toList [])
"#;
    let mods = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.idr"), main),
            (Path::new("Data/List/Sorted.idr"), sorted),
        ],
    )
    .expect("compile Data.List.Sorted");
    assert_e2e_wasm_and_native(&mods, "0\n[]\n");
}

#[test]
fn overloaded_cons_disambiguates_list_and_custom_type() {
    let src = r#"module Main

data MyList : Type where
  Nil  : MyList
  (::) : Nat -> MyList -> MyList

myLen : MyList -> Nat
myLen [] = Z
myLen (_ :: xs) = S (myLen xs)

toList : MyList -> List Nat
toList [] = []
toList (x :: xs) = x :: toList xs

fromList : List Nat -> MyList
fromList [] = []
fromList (x :: xs) = x :: fromList xs

singleList : Nat -> List Nat
singleList x = x :: []

singleMy : Nat -> MyList
singleMy x = x :: []

doubleList : Nat -> Nat -> List Nat
doubleList x y = x :: y :: []

main : IO ()
main = do
  let m = fromList [1, 2, 3]
  printLn (myLen m)
  printLn (toList m)
  printLn (singleList 9)
  printLn (myLen (singleMy 7))
  printLn (doubleList 4 5)
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "3\n[1, 2, 3]\n[9]\n1\n[4, 5]\n");
}

#[test]
fn overloaded_cons_with_list_operand_disambiguates_without_expected_type() {
    let src = r#"module Main

data MyList : Type where
  Nil  : MyList
  (::) : Nat -> MyList -> MyList

toList : MyList -> List Nat
toList [] = []
toList (x :: xs) = x :: toList xs

prepend : Nat -> MyList -> MyList
prepend x xs = x :: xs

main : IO ()
main = do
  let xs = prepend 1 (prepend 2 [])
  let ys = 0 :: toList xs
  printLn ys
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "[0, 1, 2]\n");
}
