//! `[a, b]` stands for the `Nil` and `::` of the type that the program needs, as in Idris 2.

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn a_list_literal_of_a_user_type_uses_its_constructors() {
    // The expected text is that of Idris 2 0.8.0.
    let src = "module Main

data Vec : Nat -> Type -> Type where
  Nil : Vec Z a
  (::) : a -> Vec k a -> Vec (S k) a

digits : Vec n Int -> Int
digits [] = 0
digits (x :: xs) = x + 10 * digits xs

two : Vec 2 Int -> Int
two [a, b] = a * 10 + b

main : IO ()
main = do
  printLn (digits (the (Vec 2 Int) [7, 8]))
  printLn (two [3, 4])
  printLn (length (the (List Int) [1, 2]))
";
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "87\n34\n2\n");
}

#[test]
fn a_list_literal_of_a_type_without_its_constructors_is_an_error() {
    let src = "module Main

data Box a = MkBox a

main : IO ()
main = case the (Box Int) [1] of
  MkBox x => printLn x
";
    let err = match compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]) {
        Ok(_) => panic!("compiled"),
        Err(e) => e,
    };
    assert_eq!(
        err,
        "Main.idr:6:27: `Main.Box` has no `Nil` and `::` for a list literal"
    );
}

#[test]
fn root_adr0116_indexed_list_uses_each_elements_expected_type() {
    let src = r#"module Main

data Items : List Type -> Type where
  Nil : Items []
  (::) : a -> Items rest -> Items (a :: rest)

items : Items [Bool, List Nat]
items = [True, [1, 2]]

count : Items [Bool, List Nat] -> Nat
count (flag :: values :: []) = if flag then length values else 0

main : IO ()
main = printLn (count items)
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "2\n");
}
