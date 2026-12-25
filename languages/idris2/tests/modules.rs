//! Programs of several modules.

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(files: &[(&str, &str)], expected: &str) {
    let files: Vec<(&Path, &str)> = files
        .iter()
        .map(|(path, src)| (Path::new(path), *src))
        .collect();
    let modules = compile_program(&FRONTEND, &files).expect("compile");
    assert_e2e_wasm_and_native(&modules, expected);
}

/// Each module has the default methods of `Eq` that it uses, under names of its own.
#[test]
fn modules_that_use_the_same_default_methods_link() {
    let module = |name: &str, ty: &str| {
        format!(
            r#"module {name}

public export
data {ty} = {ty}Red | {ty}Green

public export
Eq {ty} where
  {ty}Red == {ty}Red = True
  {ty}Green == {ty}Green = True
  _ == _ = False

export
differ{ty} : {ty} -> {ty} -> Bool
differ{ty} x y = x /= y
"#
        )
    };
    let main = r#"module Main

import A
import B

main : IO ()
main = do
  printLn (differC CRed CGreen)
  printLn (differD DRed DRed)
"#;
    assert_prints(
        &[
            ("Main.idr", main),
            ("A.idr", &module("A", "C")),
            ("B.idr", &module("B", "D")),
        ],
        "True\nFalse\n",
    );
}

/// The type of `MkTree` names the type of a third module as `B` does, and means `A.Info`.
#[test]
fn a_constructor_takes_a_type_that_its_module_imports() {
    let a = r#"module A

public export
data Info t = Plain | Default t
"#;
    let b = r#"module B

import public A

public export
data Tree : Type where
  MkTree : Info Tree -> Tree
  Leaf : Tree

export
depth : Info Tree -> Int
depth Plain = 0
depth (Default Leaf) = 1
depth (Default (MkTree i)) = 1 + depth i
"#;
    let main = r#"module Main

import B

tree : Tree
tree = MkTree Plain

height : Tree -> Int
height (MkTree Plain) = 1
height (MkTree (Default t)) = 1 + height t
height Leaf = 0

main : IO ()
main = do
  printLn (height tree)
  printLn (height (MkTree (Default tree)))
  printLn (depth (Default (MkTree (Default Leaf))))
"#;
    assert_prints(
        &[("Main.idr", main), ("A.idr", a), ("B.idr", b)],
        "1\n2\n2\n",
    );
}
