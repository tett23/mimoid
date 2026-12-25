//! The arrays and the references of the Idris 2 library that a program assigns (ADR 0316).

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

const SOURCE: &str = r#"module Main

import Data.IOArray
import Data.IORef

showInt : Maybe Int -> String
showInt (Just n) = show n
showInt Nothing = "none"

readInt : IOArray Int -> Int -> IO ()
readInt arr pos = do
  v <- readArray arr pos
  putStrLn (showInt v)

writeInt : IOArray Int -> Int -> Int -> IO ()
writeInt arr pos el = do
  ok <- writeArray arr pos el
  putStrLn (if ok then "written" else "outside")

store : IORef Int -> Int -> IO ()
store r n = writeIORef r n

main : IO ()
main = do
  arr <- newArray 2
  readInt arr 0
  writeInt arr 0 0
  readInt arr 0
  readInt arr 1
  readInt arr (0 - 1)
  readInt arr 2
  writeInt arr (0 - 1) 5
  writeInt arr 2 5
  empty <- newArray 0
  readInt empty 0
  r <- newIORef 1
  store r 5
  a <- readIORef r
  putStrLn (show a)
  modifyIORef r (+ 1)
  b <- readIORef r
  writeIORef r (b * 10)
  c <- readIORef r
  putStrLn (show c)
"#;

#[test]
fn adr0316_i11_arrays_hold_maybe() {
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), SOURCE)]).expect("compile");
    assert_e2e_without_and_with_optimization(
        &mods,
        "none\nwritten\n0\nnone\nnone\nnone\noutside\noutside\nnone\n5\n60\n",
    );
}
