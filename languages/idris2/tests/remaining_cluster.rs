//! Regression tests for the remaining Idris 2 popular-library cluster fixes.

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn fast_concat_and_multiline_interpolation() {
    let src = r##"module Main

import Data.String

render : List String -> String
render xs =
  let attr := fastConcat xs
   in #"""
      <polyline points="\#{attr}"/>
      """#

main : IO ()
main = do
  putStrLn (fastConcat ["ab", "cd", "ef"])
  putStrLn (fastConcat [])
  putStrLn (render ["0,0 ", "1,1"])
"##;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)])
        .expect("compile fastConcat program");
    assert_e2e_wasm_and_native(&mods, "abcdef\n\n<polyline points=\"0,0 1,1\"/>\n");
}

#[test]
fn functor_replace_operators_with_guard_and_builtin_functors() {
    let src = r#"module Main

fromPred : (a -> Bool) -> a -> Maybe a
fromPred p a = guard (p a) $> a

data Box a = MkBox a

Functor Box where
  map f (MkBox x) = MkBox (f x)

unbox : Box a -> a
unbox (MkBox x) = x

main : IO ()
main = do
  printLn (fromPred (> 0) 5)
  printLn (fromPred (> 0) (-2))
  printLn (Just 1 $> "ok")
  printLn (Nothing $> "ok")
  printLn ("hi" <$ Just 42)
  printLn (the (Maybe String) ("hi" <$ Nothing))
  printLn ([1, 2, 3] $> 9)
  printLn (7 <$ [1, 2])
  printLn (the (Either String Int) (Right "a" $> 3))
  printLn (the (Either String Int) (Left "e" $> 3))
  putStrLn (unbox (MkBox 10 $> "boxed"))
  putStrLn (unbox ("left" <$ MkBox 10))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)])
        .expect("compile $> and <$ program");
    assert_e2e_wasm_and_native(
        &mods,
        "Just 5\nNothing\nJust \"ok\"\nNothing\nJust \"hi\"\nNothing\n[9, 9, 9]\n[7, 7]\nRight 3\nLeft \"e\"\nboxed\nleft\n",
    );
}

#[test]
fn named_implicit_type_args_resolve_method_dictionary() {
    let src = r#"module Main

interface Ord b => MinBound b where
  minBound : b

interface Ord b => MaxBound b where
  maxBound : b

MinBound Bits8 where
  minBound = 0x0

MaxBound Bits8 where
  maxBound = 0xff

MinBound Int64 where
  minBound = (- 0x8000000000000000)

MaxBound Int64 where
  maxBound = 0x7fffffffffffffff

main : IO ()
main = do
  printLn (minBound {b = Bits8})
  printLn (maxBound {b = Bits8})
  printLn (minBound {b = Int64})
  printLn (maxBound {b = Int64})
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)])
        .expect("compile named implicit method call");
    assert_e2e_wasm_and_native(&mods, "0\n255\n-9223372036854775808\n9223372036854775807\n");
}

#[test]
fn dollar_type_application_in_gadt_constructor() {
    let clean = r#"module Main

data Wrap : Type -> List Int -> Type where
  One : (y : a) -> Wrap a $ 1 :: xs

unwrap : Wrap a xs -> a
unwrap (One y) = y

main : IO ()
main = printLn (unwrap (One (the Int 42)))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), clean)])
        .expect("compile GADT using $ type application");
    assert_e2e_wasm_and_native(&mods, "42\n");
}
