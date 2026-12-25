//! ADR 0298: the lazy values of Idris 2.
//!
//! The expected outputs are those of Idris 2 0.8.0 (Chez Scheme), except where a test tells that
//! Idris 2 computes a value again.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, assert_wasip1_fails, outputs_wasm_and_native,
};
use std::path::Path;

const PRELUDE: &str = r#"module Main

import PrimIO

%default partial

infixr 5 :>

ev : Int -> Int
ev n = unsafePerformIO (do putStrLn "ev"; pure n)

data Str : Type -> Type where
  (:>) : a -> Inf (Str a) -> Str a

from : Int -> Str Int
from n = n :> from (n + 1)

nth : Nat -> Str a -> a
nth Z (x :> _) = x
nth (S k) (_ :> xs) = nth k xs

"#;

fn try_compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    let source = format!("{PRELUDE}{source}");
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), source.as_str())])
}

fn compile(source: &str) -> Vec<FrontendCoreModule> {
    try_compile(source).unwrap_or_else(|e| panic!("{e}\n{source}"))
}

/// The lines of the output of `source` after [`PRELUDE`], which `expected` separates by spaces.
fn assert_prints(source: &str, expected: &str) {
    let expected = format!("{}\n", expected.replace(' ', "\n"));
    assert_e2e_without_and_with_optimization(&compile(source), &expected);
}

#[test]
fn adr0298_i1_unused_values_are_not_evaluated() {
    assert_prints(
        r#"
unused : Lazy Int -> Int
unused x = 7

pick : Lazy Int -> Lazy Int -> Bool -> Int
pick a b c = if c then a else b

loop : Int -> Bool
loop n = loop n

ones : Str Int
ones = 1 :> ones

record R where
  constructor MkR
  a : Lazy Int
  b : Int

main : IO ()
main = do
  printLn (unused (ev 1))
  printLn (pick (ev 1) (ev 2) True)
  printLn (pick (ev 1) (ev 2) False)
  printLn (False && loop 0)
  printLn (nth 4 (from 1))
  printLn (nth 3 ones)
  let l : List (Lazy Int) = ev 1 :: [ev 2]
  printLn (length l)
  let r = MkR (ev 3) 4
  printLn r.b
  printLn (the Int r.a)
"#,
        "7 ev 1 ev 2 False 5 1 2 4 ev 3",
    );
}

/// Idris 2 0.8.0 computes a lazy value at every use, so it writes `ev` once more for `twice`,
/// `both` and `pass`.
#[test]
fn adr0298_i2_values_are_evaluated_once() {
    assert_prints(
        r#"
top : Lazy Int
top = Delay (ev 3)

twice : Lazy Int -> Int
twice x = Force x + Force x

both : Lazy Int -> Int
both x = x + x

pass : Lazy Int -> Int
pass x = twice x

main : IO ()
main = do
  printLn (twice (ev 1))
  printLn (both (ev 2))
  printLn (pass (ev 4))
  printLn (the Int (top + top))
  let y = delay (ev 8)
  putStrLn "delay"
  printLn (force y)
"#,
        "ev 2 ev 4 ev 8 ev 6 ev delay 8",
    );
}

#[test]
fn adr0298_i4_nested_values_are_forced_one_by_one() {
    assert_prints(
        r#"
nest : Lazy (Lazy Int)
nest = Delay (Delay (ev 5))

main : IO ()
main = do
  let i : Lazy Int = Force nest
  putStrLn "outer"
  printLn (the Int i)
"#,
        "outer ev 5",
    );
}

/// Only a name of the top level can need its own value. Idris 2 0.8.0 does not stop.
#[test]
fn adr0298_i5_a_value_that_needs_itself_stops_the_program() {
    let message = "idris2: a lazy value needs its own value";
    let mods = compile(
        r#"
x : Lazy Int
x = Delay (Force x + 1)

main : IO ()
main = do
  putStrLn "a"
  printLn (the Int x)
"#,
    );
    // The host of the tests for Wasm32 does not show the message.
    let [wasm, native] = outputs_wasm_and_native(&mods);
    for run in [&wasm, &native] {
        assert_eq!(String::from_utf8_lossy(&run.stdout), "a\n");
        assert!(!run.status.success());
    }
    assert_eq!(native.status.code(), Some(70));
    let stderr = String::from_utf8_lossy(&native.stderr);
    assert_eq!(stderr, format!("{message}\n"));
    assert_wasip1_fails(&mods, message);
}

#[test]
fn adr0298_i6_unknown_lazy_forms_are_errors() {
    let got = try_compile("f : Lazy Int -> Int\nf (Force x) = x\n").expect_err("pattern");
    assert!(
        got.contains("Main.idr:23:4: unsupported pattern `LazyExpr`"),
        "{got}"
    );
}

/// The type of `believe_me y` is not known, so nothing tells whether it is lazy already.
#[test]
fn adr0298_i6_a_step_that_the_types_do_not_tell_stops_the_program() {
    let mods = compile(
        r#"
f : Lazy Int -> Int
f x = 3

u : Int -> Int
u y = f (believe_me y)

main : IO ()
main = do
  putStrLn "a"
  printLn (u 1)
"#,
    );
    for run in outputs_wasm_and_native(&mods) {
        let stdout = String::from_utf8_lossy(&run.stdout).into_owned();
        assert!(!run.status.success(), "{stdout}");
        assert!(
            stdout.contains("cannot determine the type for `Delay`"),
            "{stdout}"
        );
    }
}

/// Section 3: `Delay` and `Force` where the types ask for them.
#[test]
fn adr0298_a1_steps_are_added_by_the_types() {
    assert_prints(
        r#"
cond : Bool -> Bool
cond b = unsafePerformIO (do putStrLn "cond"; pure b)

unused : Lazy Int -> Int
unused x = 7

branch : Bool -> Lazy Int
branch b = case cond b of
  True => ev 1
  False => ev 2

call : Lazy (Int -> Int) -> Int
call f = f 4

apply : (Lazy Int -> Int) -> Int -> Int
apply f n = f n

interface Pick a where
  pick : a -> Lazy a -> a

Pick Int where
  pick x y = if x > 0 then x else y

second : (Lazy Int, Int) -> Int
second (a, b) = b

opt : Maybe (Lazy Int) -> Int
opt Nothing = 0
opt (Just x) = x

pat : Lazy Int -> Int
pat x = case x of
  Delay 0 => 100
  Delay n => n

outer : Lazy Int -> Int
outer q = go 2 where
  go : Int -> Int
  go 0 = 0
  go n = q + go (n - 1)

double : Lazy Double -> Double
double x = x * 2.0

text : Lazy String -> String
text s = s ++ "<\{s}>"

lazyInt : Int -> Lazy Int
lazyInt n = n

main : IO ()
main = do
  printLn (unused (if cond True then ev 1 else ev 2))
  printLn (unused (branch True))
  printLn (call (\x => x + 1))
  printLn (apply (\x => x + 1) 5)
  printLn (pick (the Int 1) (ev 2))
  printLn (second (ev 1, 2))
  printLn (opt (Just (ev 9)))
  printLn (pat 0 + pat 7)
  printLn (outer 3)
  printLn (double 1.5)
  putStrLn (text "a")
  printLn (lazyInt 3)
  printLn (the Int (lazyInt 3 + 1))
  printLn (map force (the (List (Lazy Int)) [1, 2]) == [1, 2])
  printLn (negate (lazyInt 5))
"#,
        "cond 7 cond 7 5 6 1 2 ev 9 107 6 3.0 a<a> 3 4 True -5",
    );
}

#[test]
fn adr0298_a3_a_sequence_of_a_million_values() {
    assert_prints(
        r#"
data LL : Type -> Type where
  Nl : LL a
  Cn : a -> Lazy (LL a) -> LL a

range : Int -> Int -> LL Int
range a b = if a >= b then Nl else Cn a (range (a + 1) b)

sumOf : LL Int -> Int -> Int
sumOf Nl acc = acc
sumOf (Cn x xs) acc = sumOf xs (acc + x)

main : IO ()
main = do
  printLn (sumOf (range 0 1000000) 0)
  printLn (nth 1000000 (from 0))
"#,
        "499999500000 1000000",
    );
}
