//! ADR 0308: a value that no clause matches stops the program with the failure 7.
//!
//! The programs stop at the same places as with Idris 2 0.8.0.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_without_and_with_optimization,
};
use std::path::Path;

fn compile(last: &str) -> Vec<FrontendCoreModule> {
    let source = format!(
        r#"module Main

partial
g : Int -> Int
g 1 = 1

partial
two : Int -> String -> String
two 1 "a" = "x"
two 2 b = b

partial
ap : Int -> Int -> Int
ap 1 = \y => y

partial
cs : Maybe Int -> String
cs m = case m of {{ Just 1 => "one" }}

partial
main : IO ()
main = do
  printLn (g 1)
  putStrLn (two 2 "b")
  printLn (ap 1 5)
  putStrLn (cs (Just 1))
  {last}
  putStrLn "end"
"#
    );
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), source.as_str())]).expect("compile")
}

#[test]
fn adr0308_i1_a_value_that_no_clause_matches_stops_the_program() {
    for last in [
        "printLn (g 3)",
        "putStrLn (two 1 \"b\")",
        "printLn (ap 3 4)",
        "putStrLn (cs Nothing)",
        "printLn (the (Int, Int) (g 3, 1))",
    ] {
        assert_e2e_stops_after(&compile(last), "1\nb\n5\none\n");
    }
}

#[test]
fn adr0308_i2_a_let_that_nothing_uses_is_not_computed() {
    for last in [
        "let _ = g 3",
        "let x = g 3",
        "printLn (let _ = g 3 in 7)",
        "printLn (let x = g 3 in 7)",
    ] {
        let printed = if last.starts_with("let") { "" } else { "7\n" };
        assert_e2e_without_and_with_optimization(
            &compile(last),
            &format!("1\nb\n5\none\n{printed}end\n"),
        );
    }
}
