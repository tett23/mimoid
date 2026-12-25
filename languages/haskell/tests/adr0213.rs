//! Root ADR 0213: Haskell literals keep surrogates. The expected values are GHC 9.10.3's.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn compile_hs(src: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&[SourceText::utf8("Main.hs", src)])
}

fn assert_output(src: &str, expected: &str) {
    assert_e2e_wasm_and_native(&compile_hs(src).expect("compile Haskell"), expected);
}

#[test]
fn adr0213_i1_surrogates_keep_their_number() {
    assert_output(
        r#"
module Main where

surrogate :: Char -> Bool
surrogate c = c >= '\xD800' && c <= '\xDFFF'

main :: IO ()
main = do
  print (map fromEnum ['\xD7FF', '\xD800', '\xDFFF', '\xE000'])
  print (map fromEnum ['\55296', '\o154000', '\x10FFFF'])
  print (map fromEnum "", map fromEnum "\xD83D\xDE00", map fromEnum "a\xD800z")
  print "a\xD800\&1"
  print (map surrogate ['\xD7FF', '\xD800', '\xDFFF', '\xE000'])
"#,
        r#"[55295,55296,57343,57344]
[55296,55296,1114111]
([],[55357,56832],[97,55296,122])
"a\55296\&1"
[False,True,True,False]
"#,
    );
}

#[test]
fn adr0213_i1_surrogate_patterns_match_exactly() {
    assert_output(
        r#"
module Main where

f :: Char -> Int
f '\xD800' = 1
f _ = 0

g :: String -> Int
g "a\xD800" = 1
g _ = 0

main :: IO ()
main = do
  print (map f ['\xD800', '\xD801', '\xFFFD'])
  print (map g ["a\xD800", "a\xFFFD", "a\xD801", "a"])
"#,
        r#"[1,0,0]
[1,0,0,0]
"#,
    );
}

#[test]
fn adr0213_i2_text_literals_equal_pack() {
    assert_output(
        r#"
{-# LANGUAGE OverloadedStrings #-}
module Main where

import qualified Data.ByteString as B
import qualified Data.Text as T

packed :: String -> T.Text
packed s = T.pack s

lit :: T.Text
lit = "a\xD800"

isLit :: T.Text -> Bool
isLit "a\xD800" = True
isLit _ = False

bytes :: B.ByteString
bytes = "\xD800\x141"

main :: IO ()
main = do
  print (lit, T.length lit)
  print (T.pack "a\xD800")
  print (packed "a\xD800")
  print (lit == packed "a\xD800", T.pack "\xD83D\xDE00" == packed "\xD83D\xDE00")
  print (map isLit ["a\xFFFD", "a\xD800", "a", "b\xFFFD"])
  print (B.unpack bytes)
"#,
        r#"("a\65533",2)
"a\65533"
"a\65533"
(True,True)
[True,True,False,False]
[0,65]
"#,
    );
}

#[test]
fn adr0213_i3_numbers_above_the_maximum_are_rejected() {
    for lit in [
        r"'\x110000'",
        r"'\1114112'",
        r"'\99999999999'",
        r#""\x110000""#,
    ] {
        let err = compile_hs(&format!(
            "module Main where\n\nmain :: IO ()\nmain = print {lit}\n"
        ))
        .expect_err(lit);
        assert!(
            err.contains("invalid Unicode code point in Haskell escape"),
            "unexpected error for {lit}: {err}"
        );
    }
}

#[test]
fn adr0213_i4_primitive_strings_reject_wide_characters() {
    let program = |lit: &str| {
        format!(
            "{{-# LANGUAGE MagicHash #-}}\nmodule Main where\n\nimport GHC.Exts\n\nmain :: IO ()\nmain = case {lit} of\n  _ -> print 'a'\n"
        )
    };
    for lit in [
        r##""\x100"#"##,
        r##""\xD800"#"##,
        r##""\x100z"#"##,
        "\"あ\"#",
    ] {
        let err = compile_hs(&program(lit)).expect_err(lit);
        assert!(
            err.contains("primitive string literal must contain only characters <= '\\xFF'"),
            "unexpected error for {lit}: {err}"
        );
    }
    compile_hs(&program(r##""\xFF"#"##)).expect("a character up to '\\xFF' is accepted");
}

/// `Golem.Syntax.Chars` as golem has it at 506d9c2a2 (A2), a literal of another type with
/// `IsString`, and the bytes of a primitive literal.
#[test]
fn adr0213_a2_golem_chars_and_other_literals() {
    let modules = compile_program(&[
        SourceText::utf8("Main.hs", include_str!("fixtures/adr0213/Main.hs")),
        SourceText::utf8(
            "Golem/Syntax/Chars.hs",
            include_str!("fixtures/adr0213/Golem/Syntax/Chars.hs"),
        ),
    ])
    .expect("compile Golem.Syntax.Chars");
    assert_e2e_wasm_and_native(&modules, include_str!("fixtures/adr0213/expected.txt"));
}
