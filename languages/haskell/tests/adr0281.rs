//! Root ADR 0281: different names have different symbols. The outputs are GHC 9.10.3's.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn compile(sources: &[(&str, &str)]) -> Vec<FrontendCoreModule> {
    let sources: Vec<SourceText> = sources
        .iter()
        .map(|(name, source)| SourceText::utf8(name, *source))
        .collect();
    compile_program(&sources).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn adr0281_i1_names_with_equal_old_symbols() {
    let main = r#"module Main where
import qualified A.B
import qualified A__B
import qualified A
import qualified A_

infixl 6 %%, ??, %, ?, <+
(%%), (??), (%), (?), (<+), _lt_pl :: Int -> Int -> Int
a %% b = a + b
a ?? b = a - b
a % b = a * b
a ? b = a * 10 + b
a <+ b = a * 100 + b
_lt_pl a b = a * 1000 + b
x', x_p :: Int
x' = 7
x_p = 8

main :: IO ()
main = do
  print (5 %% 2, 5 ?? 2, 5 % 2)
  print (5 ? 2, 5 <+ 2, _lt_pl 5 2)
  print (x', x_p)
  print [A.B.x, A__B.x, A._x, A_.x]
"#;
    let mods = compile(&[
        ("Main.hs", main),
        ("A/B.hs", "module A.B where\nx :: Int\nx = 1\n"),
        ("A__B.hs", "module A__B where\nx :: Int\nx = 2\n"),
        ("A.hs", "module A where\n_x :: Int\n_x = 3\n"),
        ("A_.hs", "module A_ where\nx :: Int\nx = 4\n"),
    ]);
    assert_e2e_wasm_and_native(&mods, "(7,3,10)\n(52,502,5002)\n(7,8)\n[1,2,3,4]\n");
}

#[test]
fn adr0281_i2_constructors_as_functions() {
    let mods = compile(&[(
        "Main.hs",
        "data T = A' Int | A_p Int deriving Show\nmain = print (map A' [1, 2], map A_p [3, 4])\n",
    )]);
    assert_e2e_wasm_and_native(&mods, "([A' 1,A' 2],[A_p 3,A_p 4])\n");
}

/// A program with the top-level function `name` besides the local function `go`.
fn with_local(name: &str) -> String {
    format!(
        r#"module Main where
f :: Int -> Int -> Int
f a b = a * b
f__pap1 :: Int -> Int -> Int
f__pap1 a b = a - b
{name} :: Int -> Int
{name} n = n + 100
run :: Int -> Int
run k = go k where
  go 0 = {name} 0
  go n = go (n - 1) + k
main :: IO ()
main = do
  print (map (f 3) [1, 2], map (f__pap1 3) [1, 2])
  print (run 3)
"#
    )
}

#[test]
fn adr0281_i3_generated_names() {
    let numbers = |mods: &[FrontendCoreModule]| -> Vec<String> {
        mods.iter()
            .flat_map(|m| &m.funcs)
            .filter_map(|f| {
                let rest = f.name.strip_prefix("Main__1loc")?;
                Some(rest.strip_suffix("_go")?.to_owned())
            })
            .collect()
    };
    let mods = compile(&[("Main.hs", &with_local("go_1"))]);
    let found = numbers(&mods);
    assert_eq!(found.len(), 1, "{found:?}");
    // The number does not depend on the name of the other function.
    let mods = compile(&[("Main.hs", &with_local(&format!("go_{}", found[0])))]);
    assert_eq!(numbers(&mods), found);
    assert_e2e_wasm_and_native(&mods, "([3,6],[2,1])\n109\n");
}

#[test]
fn adr0281_i3_foreign_import_bodies() {
    let mods = compile(&[(
        "Main.hs",
        r#"module Main where
import Foreign.C.Types
foreign import ccall "abs" cabs :: CInt -> IO CInt
cabs__ffi :: CInt -> IO CInt
cabs__ffi n = return (n + 1)
main :: IO ()
main = do
  a <- cabs (-3)
  b <- cabs__ffi (-3)
  print (a, b)
"#,
    )]);
    let count = |name: &str| {
        let funcs = mods.iter().flat_map(|m| &m.funcs);
        funcs.filter(|f| f.name == name).count()
    };
    assert_eq!(count("Main__cabs__1ffi"), 1);
    assert_eq!(count("Main__0cabs_u_uffi"), 1);
}

/// The core names its own functions `f__1cps`, so a user function `cps` must stay an ordinary one.
#[test]
fn adr0281_i1_a_function_named_cps() {
    let src = r#"module Main where
cps :: ([Int] -> Int) -> [Int] -> Int
cps k [] = k []
cps k (x : r) = cps (\a -> k (x : a)) r
hand :: ([Int] -> Int) -> [Int] -> Int
hand k xs = k (map (+ 1) xs)
loop :: Int -> [([Int] -> Int) -> [Int] -> Int] -> Int -> Int
loop 0 _ acc = acc
loop n fs acc = acc `seq` loop (n - 1) fs (acc + (fs !! (n `mod` 2)) length [n, 2, 3])
main :: IO ()
main = print (loop 1000 [cps, hand] 0)
"#;
    let mods = compile(&[("Main.hs", src)]);
    assert_e2e_wasm_and_native(&mods, "3000\n");
}
