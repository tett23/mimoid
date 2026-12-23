//! Root ADR 0261: `deriving Bounded` for a type with one constructor that has fields.
//! The outputs are GHC 9.10.3's.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&[SourceText::utf8("Main.hs", source)])
}

fn assert_output(source: &str, expected: &str) {
    let mods = compile(source).unwrap_or_else(|e| panic!("{e} for\n{source}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

fn assert_rejected(decl: &str, expected: &str) {
    let err = compile(&format!("{decl}\nmain = return ()\n"))
        .err()
        .unwrap_or_default();
    assert!(
        err.contains(expected),
        "expected {expected:?}, got {err:?} for {decl}"
    );
}

#[test]
fn adr0261_i1_single_constructor() {
    assert_output(
        r#"
data Pt = Pt Int Bool deriving (Show, Bounded)
data Two a b = Two a b deriving (Show, Bounded)
newtype W = W Bool deriving (Show, Bounded)
data R = R { rx :: Char, ry :: () } deriving (Show, Bounded)
data S = S !Bool deriving (Show, Bounded)
data B = B B deriving Bounded

main = do
  print (minBound :: Pt, maxBound :: Pt)
  print (maxBound :: Two Pt W)
  print (maxBound :: R)
  print (minBound :: S)
  putStrLn (case minBound of B _ -> "B")
"#,
        "(Pt (-9223372036854775808) False,Pt 9223372036854775807 True)\n\
         Two (Pt 9223372036854775807 True) (W True)\n\
         R {rx = '\\1114111', ry = ()}\n\
         S False\n\
         B\n",
    );
}

#[test]
fn adr0261_i1_missing_instance() {
    assert_rejected(
        "data B = B Integer deriving Bounded",
        "no instance for 'Bounded Integer'",
    );
}

#[test]
fn adr0261_i2_still_rejected() {
    for decl in [
        "data B = B Int | C deriving Bounded",
        "data B = B Bool | C Bool deriving Bounded",
        "data B deriving Bounded",
    ] {
        assert_rejected(decl, "deriving Bounded for 'B' is not supported");
    }
    assert_rejected(
        "data B = B Int deriving Enum",
        "deriving Enum for 'B' is not supported",
    );
}

#[test]
fn adr0261_i3_enumerations() {
    assert_output(
        r#"
data Color = Red | Green | Blue deriving (Show, Enum, Bounded)
data Z = Z deriving (Show, Bounded)

main = do
  print [minBound .. maxBound :: Color]
  print (minBound :: Z, maxBound :: Z)
"#,
        "[Red,Green,Blue]\n(Z,Z)\n",
    );
}
