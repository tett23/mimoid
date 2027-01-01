//! Regression tests for the Idris 2 stdlib tail fixes:
//! - `Data.List.NonEmpty` / `IsNonEmpty` and `Data.DPair.Subset` / `Element`
//! - `Functor Colist` when `Data.Colist` is imported
//! - Erased (`0`) arguments in resolved interface method calls (`Decision::Method`)

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn non_empty_and_subset_element_with_erased_proof() {
    let src = r#"module Main

import Data.DPair
import Data.List

0 lemma : (as : List a) -> (v : a) -> (as2 : List a) -> NonEmpty (as ++ v :: as2)
lemma []       v as2 = IsNonEmpty
lemma (h :: t) v as2 = IsNonEmpty

firstPoints : Subset (List Int) NonEmpty
firstPoints = Element [0, 800] IsNonEmpty

grow : Subset (List Int) NonEmpty -> Subset (List Int) NonEmpty
grow (Element (h :: t) prf) =
  let extra = map (+ 1) (reverse t)
   in Element (extra ++ h :: t) (lemma extra h t)
grow (Element [] _) = firstPoints

pointsOf : Subset (List Int) NonEmpty -> List Int
pointsOf (Element ps _) = ps

main : IO ()
main = do
  printLn (pointsOf firstPoints)
  printLn (pointsOf (grow firstPoints))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)])
        .expect("compile NonEmpty/Subset program");
    assert_e2e_wasm_and_native(&mods, "[0, 800]\n[801, 0, 800]\n");
}

#[test]
fn functor_colist_and_concat_map() {
    let src = r#"module Main

import Data.Colist

concatColist : Colist (Colist a) -> Colist a
concatColist ((x :: xs) :: ys)       = x :: concatColist (xs :: ys)
concatColist ([] :: (x :: xs) :: ys) = x :: concatColist (xs :: ys)
concatColist _                       = []

concatMapColist : (a -> Colist b) -> Colist a -> Colist b
concatMapColist f = concatColist . map f

colistToList : Colist a -> List a
colistToList [] = []
colistToList (x :: xs) = x :: colistToList xs

dup : Int -> Colist Int
dup x = x :: (x * 10) :: []

main : IO ()
main = do
  let xs : Colist Int = [1, 2, 3]
  printLn (colistToList (map (+ 10) xs))
  printLn (colistToList (concatMapColist dup xs))
  printLn (colistToList (concatMapColist dup []))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)])
        .expect("compile Functor Colist program");
    assert_e2e_wasm_and_native(&mods, "[11, 12, 13]\n[1, 10, 2, 20, 3, 30]\n[]\n");
}

#[test]
fn interface_method_call_with_erased_proof_arg() {
    let src = r#"module Main

interface SafeOp a where
  safeOp' : (n, d : a) -> (0 prf : d = d) -> a

SafeOp Int where
  safeOp' n d _ = n `div` d

safeOp : SafeOp a => (n, d : a) -> {auto 0 ok : d = d} -> a
safeOp n d = safeOp' n d ok

main : IO ()
main = do
  printLn (safeOp (the Int 20) 4)
  printLn (safeOp (the Int 21) 3)
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)])
        .expect("compile SafeOp erased proof arg program");
    assert_e2e_wasm_and_native(&mods, "5\n7\n");
}
