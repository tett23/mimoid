//! ADR 0307: the expressions, patterns and operators without a lowering are errors, the names of
//! the standard library without an implementation stop the program where it runs them, and the
//! forms of section 3 give the values of Idris 2 0.8.0.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_stops_after, assert_e2e_wasm_and_native};
use std::path::Path;

fn compile(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile")
}

/// `decls` and a `main` whose `do` has the lines `body`.
fn program(decls: &str, body: &[&str]) -> String {
    format!(
        "module Main\n\n{decls}\nmain : IO ()\nmain = do\n  {}\n",
        body.join("\n  ")
    )
}

fn assert_prints(decls: &str, body: &[&str], expected: &str) {
    assert_e2e_wasm_and_native(&compile(&program(decls, body)), expected);
}

fn error_of(files: &[(&Path, &str)]) -> String {
    match compile_program(&FRONTEND, files) {
        Ok(_) => panic!("compiled: {}", files[0].1),
        Err(e) => e,
    }
}

#[test]
fn adr0307_i1_idiom_brackets_are_an_error() {
    let src = program("", &["printLn [| (+) (Just 1) (Just 2) |]"]);
    assert_eq!(
        error_of(&[(Path::new("Main.idr"), &src)]),
        "Main.idr:6:11: unsupported expression `IdiomOpen`"
    );
}

#[test]
fn adr0307_i1_an_unused_function_is_checked() {
    let src = program(
        "unused : Int -> List Int\nunused n = [1 .. n]\n",
        &["printLn 1"],
    );
    assert_eq!(
        error_of(&[(Path::new("Main.idr"), &src)]),
        "Main.idr:4:13: unsupported expression `ListExpr`"
    );
}

#[test]
fn adr0307_i1_the_standard_namespaces_are_checked() {
    let main = program("import Data.Lib\n", &["printLn one"]);
    let lib = "module Data.Lib\n\nexport\none : Int\none = 1\n\nunused : Int -> List Int\nunused n = [1 .. n]\n";
    assert_eq!(
        error_of(&[
            (Path::new("Main.idr"), &main),
            (Path::new("Data/Lib.idr"), lib)
        ]),
        "Data/Lib.idr:8:13: unsupported expression `ListExpr`"
    );
}

#[test]
fn adr0307_i1_the_other_forms_are_errors() {
    for (decls, expected) in [
        (
            "f : Int -> List Int\nf n = [x | x <- [n]]\n",
            "4:8: unsupported expression `ListExpr`",
        ),
        (
            "f : (Int, Int) -> Int\nf p = ?hole\n",
            "4:7: unsupported expression `Atom`",
        ),
        (
            "f : Int -> Int\nf n = %search\n",
            "4:7: unsupported expression `Atom`",
        ),
    ] {
        let src = program(decls, &["printLn 1"]);
        let e = error_of(&[(Path::new("Main.idr"), &src)]);
        assert_eq!(e, format!("Main.idr:{expected}"), "{decls}");
    }
}

#[test]
fn adr0307_i3_a_name_without_an_implementation_stops_where_it_runs() {
    assert_e2e_stops_after(
        &compile(&program(
            "",
            &["putStrLn \"start\"", "printLn (the Int (sum [1, 2, 3]))"],
        )),
        "start\nMain: 7:21: unresolved name `sum`\n",
    );
}

#[test]
fn adr0307_i3_an_operator_without_an_implementation_stops_where_it_runs() {
    let decls = "f : Maybe Int -> Maybe Int\nf m = m <|> Just 2\n";
    assert_prints(decls, &["printLn 1"], "1\n");
    assert_e2e_stops_after(
        &compile(&program(decls, &["printLn (f Nothing)"])),
        "Main: 4:9: unresolved name `<|>`\n",
    );
}

#[test]
fn adr0307_i3_a_name_that_is_only_passed_does_not_stop() {
    let decls =
        "pick : Bool -> (List Int -> Int) -> Int\npick True f = f [1, 2]\npick False f = 7\n";
    assert_prints(decls, &["printLn (pick False sum)"], "7\n");
    assert_e2e_stops_after(
        &compile(&program(decls, &["printLn (pick True sum)"])),
        "Main: 9:22: unresolved name `sum`\n",
    );
}

#[test]
fn adr0307_i4_a_float_literal_matches_only_its_value() {
    assert_prints(
        "f : Double -> Int\nf 1.5 = 1\nf 2 = 2\nf (-2.5) = 3\nf (-4) = 4\nf _ = 0\n",
        &[
            "printLn (f 9.5)",
            "printLn (f 1.5)",
            "printLn (f 2.0)",
            "printLn (f (-2.5))",
            "printLn (f (-4.0))",
            "printLn (f 2.5)",
        ],
        "0\n1\n2\n3\n4\n0\n",
    );
}

#[test]
fn adr0307_i4_the_remainder_is_not_negative() {
    assert_prints(
        "",
        &[
            "printLn (the Int (-7) `div` 2)",
            "printLn (the Int 7 `div` (-2))",
            "printLn (the Int (-7) `mod` 2)",
            "printLn (the Int 7 `mod` (-2))",
        ],
        "-4\n-3\n1\n1\n",
    );
}

#[test]
fn adr0307_i4_the_names_that_return_an_argument_take_any_number() {
    assert_prints(
        "add : Int -> Int -> Int\nadd x y = x + y\n\n\
         ap : (Int -> Int) -> Int -> Int\nap f x = f x\n\n\
         join2 : Maybe (Maybe Int) -> Maybe Int\njoin2 x = x >>= id\n",
        &[
            "printLn (id add 1 2)",
            "printLn (map (const 1) [the Int 5, 6])",
            "printLn (const add 0 3 4)",
            "printLn (ap id 3)",
            "printLn (join2 (Just (Just 8)))",
        ],
        "3\n[1, 1]\n7\n3\nJust 8\n",
    );
}

#[test]
fn adr0307_i4_a_snoc_list_is_its_constructors() {
    assert_prints(
        "data Snoc a = Lin | (:<) (Snoc a) a\n\n\
         total2 : Snoc Int -> Int\ntotal2 [<] = 0\ntotal2 [< x, y] = x * 10 + y\ntotal2 (xs :< x) = x\n",
        &[
            "printLn (total2 [<])",
            "printLn (total2 [< 1, 2])",
            "printLn (total2 [< 1, 2, 3])",
            "printLn (total2 (Lin :< 4 :< 5))",
        ],
        "0\n12\n3\n45\n",
    );
}

#[test]
fn adr0307_i4_infix_names_and_sections_call_the_function() {
    assert_prints(
        "infixl 6 |+|\n\n(|+|) : Int -> Int -> Int\nx |+| y = x * 10 + y\n\n\
         ap : (Int -> Int) -> Int -> Int\nap f x = f x\n\n\
         two : (Int -> Int -> Int) -> Int\ntwo f = f 7 2\n",
        &[
            "printLn (the Int 1 |+| 2)",
            "printLn (ap (3 -) 1)",
            "printLn (two (-))",
            "printLn (two (|+|))",
        ],
        "12\n2\n5\n72\n",
    );
}

#[test]
fn adr0307_i5_units_and_wildcards_are_unchanged() {
    assert_prints(
        "f : () -> Int -> Int\nf () _ = 3\n\nnothing : IO ()\nnothing = pure ()\n",
        &["nothing", "printLn (f () 1)"],
        "3\n",
    );
}
