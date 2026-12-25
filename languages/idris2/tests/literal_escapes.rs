//! The escapes in the character and string literals mean what they mean in Idris 2 (checked with 0.8.0).

use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), source)])
}

fn assert_prints(source: &str, expected: &str) {
    assert_e2e_wasm_and_native(&compile(source).expect("compile"), expected);
}

#[test]
fn escapes_are_decoded() {
    assert_prints(
        r##"module Main

main : IO ()
main = do
  putStrLn "\65\xe9\o101\t\"\\\&1|"
  putStrLn #"a\n\#tb"#
  printLn (ord '\b')
  printLn (ord '\SOH')
"##,
        "A\u{e9}A\t\"\\1|\na\\n\tb\n8\n1\n",
    );
}

#[test]
fn unknown_escapes_and_codes() {
    assert_prints(
        r##"module Main

d : String -> IO ()
d s = printLn (map (\c => ord c) (unpack s))

main : IO ()
main = do
  d "\q\zA"
  d "\^A"
  d "\xD800\x110000\99999999999"
  printLn (ord '\xD800')
"##,
        "[113, 122, 65]\n[94, 65]\n[0, 0, 0]\n0\n",
    );
}

#[test]
fn strings_on_several_lines() {
    assert_prints(
        r####"module Main

main : IO ()
main = do
  let s = "b"
  putStrLn """
    a
      \{s}
  
    \{s}\{"n\{s}"}
    """
  putStrLn """
    \ta \
    b
    """
  putStrLn """
    """
  putStrLn ##"""
    \{s} \##{s} \#{s} \##n|
    """##
"####,
        "a\n  b\n\nbnb\n\ta b\n\n\\{s} b \\#{s} \n|\n",
    );
}

#[test]
fn strings_that_idris_refuses_are_errors() {
    for (text, message) in [
        (
            "\"\"\"\n    a\n   b\n    \"\"\"",
            "6:12: a line has less indentation",
        ),
        ("\"\"\"\n    a\"\"\"", "6:12: the closing quotes"),
        (
            "\"\"\"a\n    \"\"\"",
            "6:12: the text of `\"\"\"` starts on the next line",
        ),
        (
            "('\"', {- \"-}\" -} \"a\\{\"b\"}\", \"c)",
            "6:40: the string has no closing quote on its line",
        ),
    ] {
        let source =
            format!("module Main\n\nmain : IO ()\nmain = do\n  let s = \"b\"\n  putStrLn {text}\n");
        let err = compile(&source).expect_err(text);
        assert!(err.contains(message), "{err}");
    }
    let source = "module Main\n\nf : String -> Int\nf \"\\{\"a\"}\" = 1\nf _ = 0\n\nmain : IO ()\nmain = printLn (f \"\")\n";
    let err = compile(source).expect_err("pattern");
    assert!(err.contains("4:3: unsupported string"), "{err}");
}
