use std::path::Path;

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

#[test]
fn root_adr0364_i1_i2_partially_applies_a_function_returning_a_type_alias() {
    let source = r#"
module Main

Endo : Type
Endo = Int -> Int

gmap : (f : Int -> Int) -> (g : Int -> Int) -> Endo
gmap f g x = f (g x)

run : (g : Int -> Int) -> Endo
run = gmap id

fromAlias : Endo
fromAlias n = n

plusTwo : Int -> Int
plusTwo n = fromAlias (n + 2)

forty : Int
forty = 40

main : IO ()
main = printLn (the Int (run plusTwo forty))
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.idr"), source)]).unwrap();
    assert_e2e_wasm_and_native(&modules, "42\n");
}
