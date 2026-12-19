use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps};
use mimoid_lang_common::ir::ctor_hash;

fn compile_hs(src: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&[SourceText::utf8("Main.hs", src)])
}

#[test]
fn adr0152_i1_i2_i3_tuple_eq_ord_4_to_15() {
    let src = r#"module Main where

checkEqOrd :: (Eq a, Ord a) => a -> a -> a -> [Bool]
checkEqOrd same1 same2 bigger =
  [ same1 == same2
  , not (same1 /= same2)
  , not (same1 == bigger)
  , same1 /= bigger
  , compare same1 same2 == EQ
  , compare same1 bigger == LT
  , compare bigger same1 == GT
  , same1 < bigger
  , bigger > same1
  , same1 <= same2
  , same1 >= same2
  ]

allTrue :: [Bool] -> Bool
allTrue [] = True
allTrue (x : xs) = if x then allTrue xs else False

main :: IO ()
main = do
  print (allTrue (checkEqOrd (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int) (1,2,3,4) (1,2,3,5)))
  print (allTrue (checkEqOrd (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, 5 :: Int) (1,2,3,4,5) (1,2,3,4,6)))
  print (allTrue (checkEqOrd (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, 5 :: Int, 6 :: Int) (1,2,3,4,5,6) (1,2,3,4,5,7)))
  print (allTrue (checkEqOrd (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, 5 :: Int, 6 :: Int, 7 :: Int) (1,2,3,4,5,6,7) (1,2,3,4,5,6,8)))
  print (allTrue (checkEqOrd (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, 5 :: Int, 6 :: Int, 7 :: Int, 8 :: Int) (1,2,3,4,5,6,7,8) (1,2,3,4,5,6,7,9)))
  print (allTrue (checkEqOrd (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, 5 :: Int, 6 :: Int, 7 :: Int, 8 :: Int, 9 :: Int) (1,2,3,4,5,6,7,8,9) (1,2,3,4,5,6,7,8,10)))
  print (allTrue (checkEqOrd (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, 5 :: Int, 6 :: Int, 7 :: Int, 8 :: Int, 9 :: Int, 10 :: Int) (1,2,3,4,5,6,7,8,9,10) (1,2,3,4,5,6,7,8,9,11)))
  print (allTrue (checkEqOrd (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, 5 :: Int, 6 :: Int, 7 :: Int, 8 :: Int, 9 :: Int, 10 :: Int, 11 :: Int) (1,2,3,4,5,6,7,8,9,10,11) (1,2,3,4,5,6,7,8,9,10,12)))
  print (allTrue (checkEqOrd (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, 5 :: Int, 6 :: Int, 7 :: Int, 8 :: Int, 9 :: Int, 10 :: Int, 11 :: Int, 12 :: Int) (1,2,3,4,5,6,7,8,9,10,11,12) (1,2,3,4,5,6,7,8,9,10,11,13)))
  print (allTrue (checkEqOrd (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, 5 :: Int, 6 :: Int, 7 :: Int, 8 :: Int, 9 :: Int, 10 :: Int, 11 :: Int, 12 :: Int, 13 :: Int) (1,2,3,4,5,6,7,8,9,10,11,12,13) (1,2,3,4,5,6,7,8,9,10,11,12,14)))
  print (allTrue (checkEqOrd (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, 5 :: Int, 6 :: Int, 7 :: Int, 8 :: Int, 9 :: Int, 10 :: Int, 11 :: Int, 12 :: Int, 13 :: Int, 14 :: Int) (1,2,3,4,5,6,7,8,9,10,11,12,13,14) (1,2,3,4,5,6,7,8,9,10,11,12,13,15)))
  print (allTrue (checkEqOrd (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, 5 :: Int, 6 :: Int, 7 :: Int, 8 :: Int, 9 :: Int, 10 :: Int, 11 :: Int, 12 :: Int, 13 :: Int, 14 :: Int, 15 :: Int) (1,2,3,4,5,6,7,8,9,10,11,12,13,14,15) (1,2,3,4,5,6,7,8,9,10,11,12,13,14,16)))
  -- Short-circuit Ord: must not force trailing undefined after first non-EQ element.
  print (compare (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, undefined :: Int) (1,2,3,5,undefined) == LT)
  print (compare (1 :: Int, 2 :: Int, 3 :: Int, undefined :: Int, 5 :: Int, 6 :: Int, 7 :: Int, 8 :: Int, 9 :: Int, 10 :: Int, 11 :: Int, 12 :: Int, 13 :: Int, 14 :: Int, 15 :: Int) (1,2,4,undefined,5,6,7,8,9,10,11,12,13,14,15) == LT)
"#;
    let mods = compile_hs(src).expect("compile_program");
    let expected = "True\n".repeat(14);
    assert_e2e_wasm_and_native(&mods, &expected);

    // Sanity check: comparing trailing unequal elements after matching prefix actually forces them.
    let trap_src = r#"module Main where
main :: IO ()
main = print (compare (1 :: Int, 2 :: Int, 3 :: Int, 4 :: Int, undefined :: Int) (1,2,3,4,5) == LT)
"#;
    let trap_mods = compile_hs(trap_src).expect("compile_program trap");
    assert_e2e_wasm_and_native_traps(&trap_mods, "");
}

#[test]
fn adr0152_i1_i2_i3_a2_labels_5tuple_set() {
    let src = r#"module Main where

import qualified Data.Set as S
import qualified Data.Text as T

data Mode = MNormal | MStrict deriving (Eq, Ord)
newtype CharSet = CharSet [(Int, Int)] deriving (Eq, Ord)

type Visited = S.Set (T.Text, [(Int, Int)], Mode, CharSet, T.Text)

visit :: Visited -> T.Text -> [(Int, Int)] -> Mode -> CharSet -> T.Text -> (Bool, Visited)
visit seen name ranges mode cs lbl =
  let key = (name, ranges, mode, cs, lbl)
  in if S.member key seen
       then (True, seen)
       else (False, S.insert key seen)

main :: IO ()
main = do
  let cs1 = CharSet [(65, 90)]
      cs2 = CharSet [(97, 122)]
      (dup1, s1) = visit S.empty (T.pack "rule") [(0, 1)] MNormal cs1 (T.pack "lbl")
      (dup2, s2) = visit s1 (T.pack "rule") [(0, 1)] MNormal cs1 (T.pack "lbl")
      (dup3, s3) = visit s2 (T.pack "rule") [(0, 1)] MStrict cs1 (T.pack "lbl")
      (dup4, s4) = visit s3 (T.pack "rule") [(0, 1)] MNormal cs2 (T.pack "lbl")
  print dup1
  print dup2
  print dup3
  print dup4
  print (S.size s4)
"#;
    let mods = compile_hs(src).expect("compile_program");
    assert_e2e_wasm_and_native(&mods, "False\nTrue\nFalse\nFalse\n3\n");
}

#[test]
fn adr0152_i3_register_ctors_preserves_2_to_4_tags() {
    let src = r#"module Main where

patOnly :: (Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int) -> Int
patOnly (a, _, _, _, _, _, _, _, _, _, _, _, _, _, o) = a + o

main :: IO ()
main = print (patOnly (1,2,3,4,5,6,7,8,9,10,11,12,13,14,15))
"#;
    let mods = compile_hs(src).expect("compile_program");
    let find_ctor = |name: &str| {
        mods.iter()
            .flat_map(|m| m.ctors.iter())
            .find(|c| c.name == name)
            .cloned()
    };

    for (n, expected_tag) in [(2usize, 105u32), (3, 106), (4, 107)] {
        let name = format!("_Tuple{n}");
        let ctor = find_ctor(&name).unwrap_or_else(|| panic!("missing ctor {name}"));
        assert_eq!(ctor.tag, expected_tag, "tag mismatch for {name}");
        assert_eq!(ctor.arity, n, "arity mismatch for {name}");
    }

    for n in 5usize..=15 {
        let name = format!("_Tuple{n}");
        let ctor = find_ctor(&name).unwrap_or_else(|| panic!("missing pre-registered ctor {name}"));
        assert_eq!(ctor.tag, ctor_hash(&name), "hash tag mismatch for {name}");
        assert_eq!(ctor.arity, n, "arity mismatch for {name}");
    }

    assert_e2e_wasm_and_native(&mods, "16\n");
}

#[test]
fn adr0152_i4_i6_a2_char_and_string_ascii_mnemonic_escapes() {
    let src = r#"module Main where

import Data.Char (ord)
import qualified Data.Text as T

hasCtrl :: T.Text -> Bool
hasCtrl v = T.any (\c -> c < ' ' || c == '\DEL') v

main :: IO ()
main = do
  print (ord '\DEL')
  print (ord '\SOH')
  print (ord '\SO')
  print (ord '\DC1')
  print (ord '\DC2')
  print (ord '\DC3')
  print (ord '\DC4')
  print (ord '\SP')
  print (ord '\NUL')
  print (map ord "\NUL\SOH\SO\SO\&H\DC1\DC4\DC12\SP\DEL")
  print (hasCtrl (T.pack "abc"))
  print (hasCtrl (T.pack "a\DELb"))
  print (hasCtrl (T.pack "\SOH"))
  print (hasCtrl (T.pack " "))
"#;
    let mods = compile_hs(src).expect("compile_program");
    assert_e2e_wasm_and_native(
        &mods,
        "127\n1\n14\n17\n18\n19\n20\n32\n0\n[0,1,14,14,72,17,20,17,50,32,127]\nFalse\nTrue\nTrue\nFalse\n",
    );
}

#[test]
fn adr0152_i5_invalid_ascii_escape_rejected_in_haskell() {
    let bad_char = r#"module Main where
main :: IO ()
main = print '\del'
"#;
    let err_char = compile_hs(bad_char).expect_err("expected lowercase char escape rejection");
    assert!(
        err_char.contains("invalid Haskell escape sequence") || err_char.contains("syntax error"),
        "unexpected error for bad char escape: {err_char}"
    );

    let unknown_char = r#"module Main where
main :: IO ()
main = print '\FOO'
"#;
    let err_unknown_char = compile_hs(unknown_char).expect_err("expected unknown char escape");
    assert!(
        err_unknown_char.contains("invalid Haskell escape sequence"),
        "unexpected error for unknown char escape: {err_unknown_char}"
    );

    let bad_str = r#"module Main where
main :: IO ()
main = putStrLn "\DC5"
"#;
    let err_str = compile_hs(bad_str).expect_err("expected invalid string escape rejection");
    assert!(
        err_str.contains("invalid Haskell escape sequence"),
        "unexpected error for bad string escape: {err_str}"
    );
}
