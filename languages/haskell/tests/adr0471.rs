//! ADR 0471 I8: the operations on `Int`, the fixed-width types and `Char` are marked as 64-bit
//! ones, those on `Integer` as exact ones, and the compiler makes the operations that the marks say.

use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr, IntKind, PrimOp};
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use mimoid_lang_common::ir::visit_mut;

const SRC: &str = r#"module Main where

import Data.Int
import Data.Word

wrapInt :: Int -> Int -> Int
wrapInt x y = if x < y then negate (x * y) else x + y - 1

wrapWord :: Word8 -> Word8 -> Word8
wrapWord x y = if x == y then x * y else x + y

wrapInt16 :: Int16 -> Int16
wrapInt16 x = negate x - 1

wrapChar :: Char -> Bool
wrapChar 'a' = True
wrapChar c = c >= 'x'

exactInteger :: Integer -> Integer -> Integer
exactInteger x y = if x < y then negate (x * y) else x + y - 1

exactLiteral :: Integer -> Bool
exactLiteral 7 = True
exactLiteral x = x == 9

-- Read at run time, so that the compiler does not fold the operations.
ints :: [Int]
ints = map read (words "9223372036854775807 2 3")

integers :: [Integer]
integers = map read (words "9223372036854775807 2 3")

main :: IO ()
main = do
  let [m, two, three] = ints
      [m', two', three'] = integers
  print (wrapInt m two, wrapInt two three)
  print (exactInteger m' two', exactInteger two' three', exactInteger two' m')
  print (wrapWord 200 100, wrapWord 20 20, wrapInt16 minBound)
  print (map wrapChar "abxz", map exactLiteral [7, 8, 9])
"#;

/// The integer operations of the functions of `Main` whose names contain `name`.
fn operations(mods: &[FrontendCoreModule], name: &str) -> Vec<(PrimOp, IntKind)> {
    let mut found = Vec::new();
    for f in mods.iter().flat_map(|m| &m.funcs) {
        if f.name.contains(name) {
            visit_mut(&mut f.body.clone(), &mut |e| {
                if let FrontendExpr::Prim { op, kind, .. } = e
                    && op.has_int_kind()
                {
                    found.push((*op, *kind));
                }
            });
        }
    }
    found
}

#[test]
fn adr0471_i8_haskell_marks_integer_operations() {
    let mods = compile_program(&[SourceText::utf8("Main.hs", SRC)]).expect("compile");
    for (name, kind) in [
        ("wrapInt", IntKind::Wrap64),
        ("wrapWord", IntKind::Wrap64),
        ("wrapInt16", IntKind::Wrap64),
        ("wrapChar", IntKind::Wrap64),
        ("exactInteger", IntKind::Exact),
        ("exactLiteral", IntKind::Exact),
    ] {
        let found = operations(&mods, name);
        assert!(!found.is_empty(), "{name}: no integer operation");
        assert!(found.iter().all(|(_, k)| *k == kind), "{name}: {found:?}");
    }
}

#[test]
fn adr0471_i8_haskell_marks_agree_with_the_compiler() {
    let mods = compile_program(&[SourceText::utf8("Main.hs", SRC)]).expect("compile");
    assert_e2e_without_and_with_optimization(
        &mods,
        "(-9223372036854775808,-6)\n\
         (9223372036854775808,-6,-18446744073709551614)\n\
         (44,144,32767)\n\
         ([True,False,True,True],[True,False,True])\n",
    );
}
