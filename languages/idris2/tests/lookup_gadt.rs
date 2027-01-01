//! Regression tests for GADT implicit parameter propagation and named implicit
//! type arguments (`Data.List.Lookup` from `buzden/deptycheck`).

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

const LOOKUP_MODULE: &str = r#"module Data.List.Lookup

%default total

public export
data Lookup : a -> List (a, b) -> Type where
  Here : (y : b) -> Lookup x $ (x, y)::xys
  There : Lookup z xys -> Lookup z $ (x, y)::xys

public export
reveal : Lookup {b} x xys -> b
reveal (Here y) = y
reveal (There subl) = reveal subl

public export
(.reveal) : Lookup {b} x xys -> b
(.reveal) = reveal
"#;

#[test]
fn lookup_reveal_here_and_there_wasm_and_native() {
    let main_src = r#"module Main
import Data.List.Lookup

main : IO ()
main = do
  printLn (reveal (Here 10))
  printLn (reveal (Here (the Int 10)))
  printLn (reveal (There (Here 7)))
  printLn (reveal (There (Here (the Int 42))))
  putStrLn (reveal (Here "hi"))
  printLn (reveal (There (Here (the Bits8 200))))
  printLn ((Here (the Int 99)).reveal)
"#;
    let mods = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.idr"), main_src),
            (Path::new("Data/List/Lookup.idr"), LOOKUP_MODULE),
        ],
    )
    .expect("compile Data.List.Lookup probe");
    assert_e2e_wasm_and_native(&mods, "10\n10\n7\n42\nhi\n200\n99\n");
}

#[test]
fn lookup_named_implicit_assignment_in_signature() {
    let main_src = r#"module Main
import Data.List.Lookup

g : {x : String} -> {xys : List (String, Int)} -> Lookup {b = Int} x xys -> IO ()
g l = printLn (reveal l)

main : IO ()
main = g (Here 12)
"#;
    let mods = compile_program(
        &FRONTEND,
        &[
            (Path::new("Main.idr"), main_src),
            (Path::new("Data/List/Lookup.idr"), LOOKUP_MODULE),
        ],
    )
    .expect("compile Lookup with named implicit assignment");
    assert_e2e_wasm_and_native(&mods, "12\n");
}

#[test]
fn gadt_existential_var_stays_hidden() {
    let main_src = r#"module Main

data Box : a -> Type where
  MkBox : (x : a) -> (y : b) -> Box x

unbox : Box a -> a
unbox (MkBox x _) = x

main : IO ()
main = printLn (unbox (MkBox (the Int 1) 9))
"#;
    let err = compile_program(&FRONTEND, &[(Path::new("Main.idr"), main_src)])
        .expect_err("existential literal must remain undetermined");
    assert!(
        err.contains("cannot determine the type for `9`"),
        "unexpected error: {err}"
    );
}
