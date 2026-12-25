//! A constructor of a `data ... where` takes the explicit arguments of its type: the arrows inside an
//! argument and the implicit arguments do not count. The expected text is the output of Idris 2
//! 0.8.0 (Chez Scheme).

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

const SOURCE: &str = r#"module Main

data F : Type where
  MkF : (Int -> Int) -> F

data G : Type where
  MkG : ((Int -> Int) -> Int) -> (Int -> Int -> Int) -> G

data I : Type where
  MkI : {0 a : Type} -> a -> (a -> Int) -> I

data A : Type where
  MkA : forall a . a -> (a -> Int) -> A

data N : Type where
  MkN : (x : Int) -> (f : Int -> Int) -> N

data T : Type where
  MkT : (x, y : Int) -> Int -> T

data C : Type where
  MkC : Show a => a -> (a -> String) -> C

data B : Type where
  MkB : ((Int -> Int) -> B)

data P : Type where
  MkP, MkQ : (Int -> (Int, Int)) -> P

runF : F -> Int -> Int
runF (MkF f) x = f x

runG : G -> Int
runG (MkG h k) = h (k 10)

runI : I -> Int
runI (MkI x f) = f x

runA : A -> Int
runA (MkA x f) = f x

runN : N -> Int
runN (MkN x f) = f x

runT : T -> Int
runT (MkT x y z) = x * 100 + y * 10 + z

runC : C -> String
runC (MkC x f) = f x

runB : B -> Int
runB (MkB f) = f 7

runP : P -> (Int, Int)
runP (MkP f) = f 1
runP (MkQ f) = f 2

main : IO ()
main = do
  printLn (runF (MkF (\n => n + 1)) 1)
  printLn (runG (MkG (\f => f 5) (\a, b => a * b)))
  printLn (runI (MkI 3 (\n => n + 2)))
  printLn (runA (MkA 4 (\n => n + 2)))
  printLn (runN (MkN 5 (\n => n + 2)))
  printLn (runT (MkT 1 2 3))
  putStrLn (runC (MkC "c" (\s => s ++ "!")))
  printLn (runB (MkB (\n => n * 2)))
  printLn (runP (MkP (\n => (n, n + 1))))
  printLn (runP (MkQ (\n => (n, n + 1))))
"#;

#[test]
fn only_explicit_arguments_of_the_constructor_count() {
    assert_e2e_without_and_with_optimization(
        &compile_program(&FRONTEND, &[(Path::new("Main.idr"), SOURCE)]).expect("compile"),
        "2\n50\n5\n6\n7\n123\nc!\n14\n(1, 2)\n(2, 3)\n",
    );
}
