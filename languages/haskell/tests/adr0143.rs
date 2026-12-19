use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps};

fn compile_hs(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile_program")
}

fn compile_hs_multi(files: &[(&str, &str)]) -> Vec<FrontendCoreModule> {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(name, src)| SourceText::utf8(*name, *src))
        .collect();
    compile_program(&sources).expect("compile_program")
}

#[test]
fn adr0143_i1_i2_record_strict_field_forces_on_construction() {
    let cases = [
        (
            "positional R strict a",
            r#"module Main where
data R = R { a :: !Int, b :: Int }

main :: IO ()
main = print (b (R (error "boom") 1))
"#,
        ),
        (
            "record syntax R strict a",
            r#"module Main where
data R = R { a :: !Int, b :: Int }

main :: IO ()
main = print (b (R { a = error "boom", b = 1 }))
"#,
        ),
        (
            "multi-field decl M strict x",
            r#"module Main where
data M = M { x, y :: !Int, z :: Int }

main :: IO ()
main = print (z (M (error "x") 2 (error "z")))
"#,
        ),
        (
            "multi-field decl M strict y",
            r#"module Main where
data M = M { x, y :: !Int, z :: Int }

main :: IO ()
main = print (z (M 1 (error "y") (error "z")))
"#,
        ),
    ];

    for (label, src) in cases {
        let mods = compile_hs(src);
        assert_e2e_wasm_and_native_traps(&mods, "");
        let _ = label;
    }
}

#[test]
fn adr0143_i1_i3_record_non_strict_field_stays_lazy() {
    let src = r#"module Main where
data R = R { a :: !Int, b :: Int }
data M = M { x, y :: !Int, z :: Int }

main :: IO ()
main = do
  print (a (R 1 (error "boom")))
  print (a (R { a = 4, b = error "boom" }))
  print (x (M 10 20 (error "z")) + y (M 10 20 (error "z")))
"#;
    assert_e2e_wasm_and_native(&compile_hs(src), "1\n4\n30\n");
}

#[test]
fn adr0143_i1_i2_dotted_module_record_strict_field_forces() {
    let mod_abc = r#"module A.B.C (P(..)) where
data P = P { p1 :: !Int, p2 :: Int }
"#;
    let cases = [
        r#"module Main where
import A.B.C (P(..))

main :: IO ()
main = print (p2 (P (error "p1") 2))
"#,
        r#"module Main where
import A.B.C (P(..))

main :: IO ()
main = print (p2 (P { p1 = error "p1", p2 = 2 }))
"#,
        r#"module Main where
import A.B.C (P(..))

main :: IO ()
main =
  let mk = P
  in print (p2 (mk (error "p1") 2))
"#,
    ];

    for src in cases {
        let mods = compile_hs_multi(&[("Main.hs", src), ("A/B/C.hs", mod_abc)]);
        assert_e2e_wasm_and_native_traps(&mods, "");
    }
}

#[test]
fn adr0143_i1_i3_dotted_module_record_lazy_field_stays_lazy() {
    let mod_abc = r#"module A.B.C (P(..)) where
data P = P { p1 :: !Int, p2 :: Int }
"#;
    let src = r#"module Main where
import A.B.C (P(..))

main :: IO ()
main = do
  print (p1 (P 3 (error "p2")))
  print (p1 (P { p1 = 9, p2 = error "p2" }))
"#;
    let mods = compile_hs_multi(&[("Main.hs", src), ("A/B/C.hs", mod_abc)]);
    assert_e2e_wasm_and_native(&mods, "3\n9\n");
}

#[test]
fn adr0143_i1_i2_dotted_module_positional_strict_ctor() {
    let mod_iter = r#"module My.Text.Unsafe (Iter(..)) where
data Iter = Iter !Char !Int
"#;
    let trap_src = r#"module Main where
import My.Text.Unsafe (Iter(..))

sndIter :: Iter -> Int
sndIter (Iter _ n) = n

main :: IO ()
main = print (sndIter (Iter (error "c") 0))
"#;
    let ok_src = r#"module Main where
import My.Text.Unsafe (Iter(..))

sndIter :: Iter -> Int
sndIter (Iter _ n) = n

main :: IO ()
main = print (sndIter (Iter 'a' 5))
"#;
    let trap_mods = compile_hs_multi(&[("Main.hs", trap_src), ("My/Text/Unsafe.hs", mod_iter)]);
    assert_e2e_wasm_and_native_traps(&trap_mods, "");

    let ok_mods = compile_hs_multi(&[("Main.hs", ok_src), ("My/Text/Unsafe.hs", mod_iter)]);
    assert_e2e_wasm_and_native(&ok_mods, "5\n");
}

#[test]
fn adr0143_i1_i2_i3_pos_and_syntax_error_laziness() {
    let mod_pos = r#"module Peg.Runtime.Position (Pos(..)) where
data Pos = Pos
  { posOffset :: !Int
  , posLine :: !Int
  , posColumn :: !Int
  }
"#;
    let mod_err = r#"module Peg.Runtime.Internal (SyntaxError(..)) where
import Peg.Runtime.Position (Pos)

data SyntaxError = SyntaxError
  { syntaxErrorLabel :: !String
  , syntaxErrorPos :: Pos
  }
"#;
    let ok_src = r#"module Main where
import Peg.Runtime.Position (Pos(..))
import Peg.Runtime.Internal (SyntaxError(..))

main :: IO ()
main = do
  let seLazy = SyntaxError { syntaxErrorLabel = "tok", syntaxErrorPos = error "unused-pos" }
  putStrLn (syntaxErrorLabel seLazy)
  let seStrict = SyntaxError { syntaxErrorLabel = "ok", syntaxErrorPos = Pos { posOffset = 10, posLine = 2, posColumn = 7 } }
  print (posColumn (syntaxErrorPos seStrict))
"#;
    let ok_mods = compile_hs_multi(&[
        ("Main.hs", ok_src),
        ("Peg/Runtime/Position.hs", mod_pos),
        ("Peg/Runtime/Internal.hs", mod_err),
    ]);
    assert_e2e_wasm_and_native(&ok_mods, "tok\n7\n");

    let trap_src = r#"module Main where
import Peg.Runtime.Position (Pos(..))
import Peg.Runtime.Internal (SyntaxError(..))

main :: IO ()
main = do
  let se = SyntaxError { syntaxErrorLabel = "bad", syntaxErrorPos = Pos { posOffset = 1, posLine = 2, posColumn = error "col" } }
  print (posLine (syntaxErrorPos se))
"#;
    let trap_mods = compile_hs_multi(&[
        ("Main.hs", trap_src),
        ("Peg/Runtime/Position.hs", mod_pos),
        ("Peg/Runtime/Internal.hs", mod_err),
    ]);
    assert_e2e_wasm_and_native_traps(&trap_mods, "");
}

#[test]
fn adr0143_i4_tuple_and_unboxed_tuple_remain_lazy() {
    let src = r#"{-# LANGUAGE UnboxedTuples #-}
module Main where

pickUnboxed :: (# Int, Int #) -> Int
pickUnboxed (# _, y #) = y

main :: IO ()
main = do
  print (snd (undefined, 42 :: Int))
  print (pickUnboxed (# undefined, 42 :: Int #))
"#;
    assert_e2e_wasm_and_native(&compile_hs(src), "42\n42\n");
}
