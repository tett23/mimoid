//! ADR 0322: `\{e}` in a string of Idris 2 is the text that the `Interpolation` of the type of `e`
//! gives. The expected texts are the output of Idris 2 0.8.0 (Chez Scheme), which rejects the
//! programs of `I2` as well.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

fn compile(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile")
}

#[test]
fn adr0322_i1_values_are_interpolated_by_their_type() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

data Color = Red | Blue

Interpolation Color where
  interpolate Red = "R"
  interpolate Blue = "B"

[loud] Interpolation Color where
  interpolate Red = "LOUD"
  interpolate Blue = "BLUE"

f : Interpolation a => a -> String
f x = "<\{x}>"

record P where
  constructor MkP
  color : Color

main : IO ()
main = do
  let s = "abc"
  putStrLn "x\{s}y\{s ++ "q\{s}"}"
  putStrLn "\{Red}-\{f Blue}-\{f "s"}"
  putStrLn (f @{loud} Red)
  putStrLn "\{(MkP Blue).color}\{if s == "abc" then Red else Blue}"
  putStrLn (concat' (map interpolate [Red, Blue]) ++ interpolate "t")
  putStrLn """
    a \{Red}
      b \{s}
    """
 where
  concat' : List String -> String
  concat' [] = ""
  concat' (x :: xs) = x ++ concat' xs
"####,
        ),
        r####"xabcyabcqabc
R-<B>-<s>
<LOUD>
BR
RBt
a R
  b abc
"####,
    );
}

#[test]
fn adr0322_i1_numbers_need_their_import() {
    assert_e2e_without_and_with_optimization(
        &compile(
            r####"module Main

import Data.Primitives.Interpolation

g : Interpolation a => a -> String
g x = "(\{x})"

main : IO ()
main = do
  putStrLn "\{3} \{the Nat 4}"
  putStrLn "\{the Int (-5)} \{the Bits64 18446744073709551615} \{the Int8 7}"
  putStrLn (g (the Bits8 9) ++ g (the Integer 100000000000000000000))
"####,
        ),
        r####"3 4
-5 18446744073709551615 7
(9)(100000000000000000000)
"####,
    );
}

#[test]
fn adr0322_i2_unknown_types_stop_with_a_position() {
    for (value, message) in [
        ("3", "no implementation of `Interpolation` for `Integer`"),
        (
            "Just 3",
            "no implementation of `Interpolation` for `Maybe Integer`",
        ),
        ("x", "no implementation of `Interpolation` for `a`"),
        (
            "the Int 3",
            "no implementation of `Interpolation` for `Int`",
        ),
        ("'c'", "no implementation of `Interpolation` for `Char`"),
        (
            "believe_me x",
            "cannot determine the type for `interpolate`",
        ),
    ] {
        let src = format!(
            "module Main\n\ng : a -> String\ng x = \"\\{{{value}}}\"\n\nmain : IO ()\nmain = putStrLn (g 1)\n"
        );
        let error = compile_program(&FRONTEND, &[(Path::new("Main.idr"), &src)])
            .err()
            .unwrap_or_else(|| panic!("compiled: {src}"));
        let message = format!("4:8: {message}");
        assert!(error.contains(&message), "want `{message}`, got `{error}`");
    }
}
