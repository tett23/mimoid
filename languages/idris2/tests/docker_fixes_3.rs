//! Regression tests for Idris 2 v0.8.0 Docker comparison fixes (round 3).

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

const PRODUCTS_SRC: &str = r#"module Data.Functor.Products

public export infixr 3 >*<
public export infixr 3 >+<

public export
(>*<) : (Type -> Type) -> (Type -> Type) -> (Type -> Type)
(>*<) f g a = (f a, g a)

public export
(>+<) : (Type -> Type) -> (Type -> Type) -> (Type -> Type)
(>+<) f g a = Either (f a) (g a)
"#;

#[test]
fn functor_products_standalone_compiles() {
    let inputs = [(Path::new("Data/Functor/Products.idr"), PRODUCTS_SRC)];
    compile_program(&FRONTEND, &inputs).expect("compile Data.Functor.Products standalone");
}

#[test]
fn functor_products_and_coproducts_compile_and_unfold() {
    let main = r#"module Main

import Data.Functor.Products

p : (Maybe >*< List) Int
p = (Just 1, [2, 3])

s1 : (Maybe >+< List) Int
s1 = Left (Just 4)

s2 : (Maybe >+< List) Int
s2 = Right [5, 6]

pairOfTypes : Pair Type Type
pairOfTypes = (Int, String)

makeTypePair : Type -> Type -> Pair Type Type
makeTypePair a b = (a, b)

showS : (Maybe >+< List) Int -> String
showS (Left x) = "L:" ++ show x
showS (Right xs) = "R:" ++ show xs

main : IO ()
main = do
  printLn (fst p)
  printLn (snd p)
  putStrLn (showS s1)
  putStrLn (showS s2)
"#;
    let inputs = [
        (Path::new("Main.idr"), main),
        (Path::new("Data/Functor/Products.idr"), PRODUCTS_SRC),
    ];
    let mods = compile_program(&FRONTEND, &inputs).expect("compile Data.Functor.Products");
    assert_e2e_wasm_and_native(&mods, "Just 1\n[2, 3]\nL:Just 4\nR:[5, 6]\n");
}

#[test]
fn tuple_in_type_position_vs_value_pair_of_types() {
    let ok_src = r#"module Main

Pair3 : Type -> Type -> Type -> Type
Pair3 a b c = ((a, b), c)

pairOfTypes : Pair Type Type
pairOfTypes = (Int, String)

makePairOfTypes : Type -> Type -> (Pair Type Type)
makePairOfTypes a b = (a, b)

withLocalType : Int
withLocalType =
  let t : Type = (Int, String)
  in 42

p3 : Pair3 Int String Bool
p3 = ((1, "ok"), True)

main : IO ()
main = do
  printLn (fst (fst p3))
  putStrLn (snd (fst p3))
  printLn (snd p3)
  printLn withLocalType
"#;
    let mods =
        compile_program(&FRONTEND, &[(Path::new("Main.idr"), ok_src)]).expect("compile ok_src");
    assert_e2e_wasm_and_native(&mods, "1\nok\nTrue\n42\n");

    let bad_local = r#"module Main

bad : Int
bad =
  let t : Type = (True, False)
  in 0

main : IO ()
main = printLn bad
"#;
    let err = compile_program(&FRONTEND, &[(Path::new("Main.idr"), bad_local)])
        .expect_err("non-type tuple must fail when Type is expected")
        .to_string();
    assert!(err.contains("type mismatch"), "unexpected error: {err}");

    let bad_mixed = r#"module Main

bad : Int
bad =
  let t : Type = (Int, True)
  in 0

main : IO ()
main = printLn bad
"#;
    let err = compile_program(&FRONTEND, &[(Path::new("Main.idr"), bad_mixed)])
        .expect_err("mixed type/value tuple must fail when Type is expected")
        .to_string();
    assert!(err.contains("type mismatch"), "unexpected error: {err}");
}
