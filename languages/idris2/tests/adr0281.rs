//! Root ADR 0281: names that were the same symbol before are different functions and
//! constructors.

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn adr0281_i6_names_with_equal_old_symbols() {
    let src = r#"module Main

data T = A' Int | A_u39_ Int

x' : Int -> Int
x' n = n + 1

x_u39_ : Int -> Int
x_u39_ n = n + 2

value : T -> Int
value (A' _) = 1
value (A_u39_ _) = 100

main : IO ()
main = do
  printLn (x' 1)
  printLn (x_u39_ 1)
  printLn (value (A' 0))
  printLn (value (A_u39_ 0))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "2\n3\n1\n100\n");
}

/// The core names its own functions `f__1cps`, so a user function `cps` must stay an ordinary one.
#[test]
fn adr0281_i6_a_function_named_cps() {
    let src = r#"module Main

cps : (List Int -> Int) -> List Int -> Int
cps k [] = k []
cps k (x :: r) = cps (\a => k (x :: a)) r

hand : (List Int -> Int) -> List Int -> Int
hand k xs = k (map (+ 1) xs)

len : List Int -> Int
len [] = 0
len (_ :: r) = 1 + len r

loop : Int -> List ((List Int -> Int) -> List Int -> Int) -> Int -> Int
loop 0 _ acc = acc
loop n (f :: g :: r) acc = loop (n - 1) (g :: f :: r) (acc + f len [n, 2, 3])
loop _ _ acc = acc

main : IO ()
main = putStrLn (show (loop 1000 [cps, hand] 0))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "3000\n");
}
