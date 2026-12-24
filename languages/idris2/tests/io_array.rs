//! `readArray` and `writeArray` of `Data.IOArray` in the Idris 2 library: the elements are
//! `Maybe` values, and an index outside the array gives `Nothing` or `False`.

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

const SOURCE: &str = r#"module Main

import Data.IOArray

showInt : Maybe Int -> String
showInt (Just n) = show n
showInt Nothing = "none"

showMaybe : Maybe (Maybe Int) -> String
showMaybe (Just (Just n)) = show n
showMaybe (Just Nothing) = "empty"
showMaybe Nothing = "none"

readInt : IOArray Int -> Int -> IO ()
readInt arr pos = do
  v <- readArray arr pos
  putStrLn (showInt v)

writeInt : IOArray Int -> Int -> Int -> IO ()
writeInt arr pos el = do
  ok <- writeArray arr pos el
  putStrLn (if ok then "written" else "outside")

main : IO ()
main = do
  arr <- newArray 3
  writeInt arr 0 0
  writeInt arr 2 7
  writeInt arr 3 8
  writeInt arr (0 - 1) 9
  readInt arr 0
  readInt arr 1
  readInt arr 2
  readInt arr 3
  readInt arr (0 - 1)
  empty <- newArray 0
  readInt empty 0
  nested <- newArray 2
  _ <- writeArray nested 0 Nothing
  a <- readArray nested 0
  b <- readArray nested 1
  putStrLn (showMaybe a)
  putStrLn (showMaybe b)
"#;

#[test]
fn unwritten_and_outside_elements_are_nothing() {
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), SOURCE)]).expect("compile");
    assert_e2e_without_and_with_optimization(
        &mods,
        "written\nwritten\noutside\noutside\n0\nnone\n7\nnone\nnone\nnone\nempty\nnone\n",
    );
}
