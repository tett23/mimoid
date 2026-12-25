//! A parameter whose type is an application of a function that returns a type has the type that
//! the pattern of the argument decides. The expected texts follow the types that Idris 2 gives.

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(src: &str, expected: &str) {
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, expected);
}

const INT_OR_CHAR: &str = r#"module Main

IntOrChar : Bool -> Type
IntOrChar True = Int
IntOrChar False = Char

"#;

fn with_int_or_char(rest: &str) -> String {
    format!("{INT_OR_CHAR}{rest}")
}

#[test]
fn a_case_alternative_decides_the_type_of_a_parameter() {
    // `foo` is the function of `tests/idris2/basic/basic021/CaseDep.idr`.
    assert_prints(
        &with_int_or_char(
            r#"foo : Nat -> (x : Bool) -> IntOrChar x -> String
foo num x i
    = case x of
           True => show num
           False => show i

bar : (b : Bool) -> IntOrChar b -> String
bar x i = case x of
  True => show i
  False => show i

main : IO ()
main = do
  putStrLn (foo 3 True 65)
  putStrLn (foo 3 False 'A')
  putStrLn (bar True 65)
  putStrLn (bar False 'A')
"#,
        ),
        "3\n'A'\n65\n'A'\n",
    );
}

#[test]
fn the_pattern_of_a_clause_decides_the_type_of_a_parameter() {
    assert_prints(
        &with_int_or_char(
            r#"foo : (x : Bool) -> IntOrChar x -> String
foo True i = show i
foo False i = show i

main : IO ()
main = do
  putStrLn (foo True 65)
  putStrLn (foo False 'A')
"#,
        ),
        "65\n'A'\n",
    );
}

#[test]
fn a_constructor_with_arguments_decides_the_clause() {
    assert_prints(
        r#"module Main

data Shape = Dot | Named String | Both Shape Shape

Info : Shape -> Type
Info Dot = Char
Info (Named _) = String
Info (Both a b) = Bool

describe : (s : Shape) -> Info s -> String
describe s i = case s of
  Dot => show i
  Named n => n ++ show i
  Both _ _ => show i

main : IO ()
main = do
  putStrLn (describe Dot 'x')
  putStrLn (describe (Named "n") "y")
  putStrLn (describe (Both Dot Dot) True)
"#,
        "'x'\nn\"y\"\nTrue\n",
    );
}

#[test]
fn an_undecided_type_stays_an_error() {
    let refused = |rest: &str, position: &str| {
        let src = with_int_or_char(rest);
        let err = compile_program(&FRONTEND, &[(Path::new("Main.idr"), src.as_str())])
            .expect_err("the type is not decided")
            .to_string();
        assert!(
            err.contains(&format!("{position}: cannot determine the type for `show`")),
            "{err}"
        );
    };
    // The `x` of the alternatives is not the parameter that the type of `i` names.
    refused(
        "foo : (x : Bool) -> IntOrChar x -> Bool -> String\nfoo x i y = (\\x => case x of { True => show i; False => \"\" }) y\n",
        "8:40",
    );
    refused(
        "foo : (x : Bool) -> IntOrChar x -> String\nfoo x i = show i\n",
        "8:11",
    );
}

#[test]
fn the_argument_decides_the_type_of_the_other_arguments_and_the_result() {
    assert_prints(
        &with_int_or_char(
            r#"value : (b : Bool) -> IntOrChar b
value True = 65
value False = 'A'

next : (b : Bool) -> IntOrChar b -> IntOrChar b
next True i = i + 1
next False c = c

main : IO ()
main = do
  printLn (value True)
  printLn (value False)
  printLn (next True 9223372036854775807)
"#,
        ),
        "65\n'A'\n-9223372036854775808\n",
    );
}
