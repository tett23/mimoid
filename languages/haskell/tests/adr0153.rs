use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps};

fn compile_hs(src: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&[SourceText::utf8("Main.hs", src)])
}

#[test]
fn adr0153_i1_i2_prelude_traverse_no_cycle_or_clash() {
    let implicit_src = r#"module Main where

import qualified Data.Map.Strict as M

main :: IO ()
main = do
  let m = M.fromList [(1 :: Int, "a"), (2, "b")]
  let mJust = M.fromList [(1 :: Int, Just (10 :: Int)), (2, Just 20)]
  print (traverse (\x -> Just (x + 1)) [1 :: Int, 2, 3])
  print (traverse (const (Just (0 :: Int))) m)
  print (sequenceA [Just (1 :: Int), Just 2])
  print (sequenceA mJust)
  print (mapM (\x -> Just (x * 2)) [1 :: Int, 2, 3])
  print (mapM (\x -> Just (x * 2)) (M.fromList [(1 :: Int, 1 :: Int), (2, 2)]))
  print (sequence [Just (3 :: Int), Just 4])
  print (sequence mJust)
"#;
    let implicit_mods = compile_hs(implicit_src).expect("compile implicit traverse");
    assert_e2e_wasm_and_native(
        &implicit_mods,
        "Just [2,3,4]\nJust (fromList [(1,0),(2,0)])\nJust [1,2]\nJust (fromList [(1,10),(2,20)])\nJust [2,4,6]\nJust (fromList [(1,2),(2,4)])\nJust [3,4]\nJust (fromList [(1,10),(2,20)])\n",
    );

    let combined_src = r#"module Main where

import Data.Foldable (Foldable, toList)
import Data.Traversable (Traversable, for)
import qualified Data.Map as M

roundTrip :: (Traversable t, Foldable t) => t Int -> Maybe [Int]
roundTrip t = toList <$> for t (\x -> Just (x + 10))

main :: IO ()
main = do
  let m = M.fromList [(2 :: Int, 2 :: Int), (1, 1)]
  print (roundTrip [1 :: Int, 2, 3])
  print (roundTrip m)
  print (traverse (\x -> Just (x + 1)) m)
  print (sequenceA [Just (5 :: Int), Nothing])
  print (toList m)
"#;
    let combined_mods = compile_hs(combined_src).expect("compile Foldable + Traversable together");
    assert_e2e_wasm_and_native(
        &combined_mods,
        "Just [11,12,13]\nJust [11,12]\nJust (fromList [(1,2),(2,3)])\nNothing\n[1,2]\n",
    );
}

#[test]
fn adr0153_i3_pair_functor_fmap_lazy_fst() {
    let src = r#"module Main where

main :: IO ()
main = do
  print (snd (fmap (+ 1) (undefined :: Int, 41 :: Int)))
  print ((+ 1) <$> (10 :: Int, 41 :: Int))
  print (fmap (* 2) ("k", 21 :: Int))
"#;
    let mods = compile_hs(src).expect("compile pair functor");
    assert_e2e_wasm_and_native(&mods, "42\n(10,42)\n(\"k\",42)\n");

    let trap_src = r#"module Main where
main :: IO ()
main = print (fst (fmap (+ 1) (undefined :: Int, 41 :: Int)))
"#;
    let trap_mods = compile_hs(trap_src).expect("compile pair functor fst trap");
    assert_e2e_wasm_and_native_traps(&trap_mods, "");
}

#[test]
fn adr0153_i4_map_functor_foldable_traversable_order() {
    let src = r#"module Main where

import Data.Foldable (toList)
import qualified Data.Map.Strict as MS
import qualified Data.Map as ML

newtype Log a = Log ([String], a)

instance Functor Log where
  fmap f (Log (xs, a)) = Log (xs, f a)

instance Applicative Log where
  pure x = Log ([], x)
  Log (xs, f) <*> Log (ys, a) = Log (xs ++ ys, f a)

runLog :: Log a -> ([String], a)
runLog (Log p) = p

main :: IO ()
main = do
  let e = MS.empty :: MS.Map Int String
  let m = MS.fromList [(3 :: Int, "c"), (1, "a"), (2, "b")]
  let ml = ML.fromList [(3 :: Int, "c"), (1, "a"), (2, "b")]
  print (null e)
  print (null m)
  print (length e)
  print (length m)
  print (toList m)
  print (foldr (:) [] m)
  print (foldl (\acc x -> acc ++ [x]) [] m)
  print (foldr (:) [] ml)
  print (fmap (++ "!") m)
  print (fmap (++ "!") ml)
  print (traverse Just e)
  let (order, m') = runLog (traverse (\x -> Log ([x], x ++ "!")) m)
  print order
  print (MS.toAscList m')
  print (length m')
  print (ML.toAscList (snd (runLog (traverse (\x -> Log ([x], x)) ml))))
"#;
    let mods = compile_hs(src).expect("compile Map instances");
    assert_e2e_wasm_and_native(
        &mods,
        "True\nFalse\n0\n3\n[\"a\",\"b\",\"c\"]\n[\"a\",\"b\",\"c\"]\n[\"a\",\"b\",\"c\"]\n[\"a\",\"b\",\"c\"]\nfromList [(1,\"a!\"),(2,\"b!\"),(3,\"c!\")]\nfromList [(1,\"a!\"),(2,\"b!\"),(3,\"c!\")]\nJust (fromList [])\n[\"a\",\"b\",\"c\"]\n[(1,\"a!\"),(2,\"b!\"),(3,\"c!\")]\n3\n[(1,\"a\"),(2,\"b\"),(3,\"c\")]\n",
    );

    // Both modules share the instance, which keeps the values unevaluated (GHC 9.10.3 prints 1).
    let lazy_src = r#"module Main where
import qualified Data.Map.Strict as MS
main :: IO ()
main = case traverse (\_ -> Just (undefined :: Int)) (MS.singleton (1 :: Int) 'a') of
  Just m -> print (length m)
  Nothing -> print (0 :: Int)
"#;
    let lazy_mods = compile_hs(lazy_src).expect("compile Map traverse laziness");
    assert_e2e_wasm_and_native(&lazy_mods, "1\n");
}

#[test]
fn adr0153_i5_map_maybe_empty_drop_all_partial() {
    let src = r#"module Main where

import qualified Data.Map.Internal as MI
import qualified Data.Map.Strict as MS
import qualified Data.Map as ML

isBalanced :: MI.Map k a -> Bool
isBalanced MI.Tip = True
isBalanced (MI.Bin n _ _ l r) =
  let sl = MI.size l
      sr = MI.size r
      sizeOk = n == sl + sr + 1
      balOk = sl + sr <= 1 || (sr <= 3 * sl && sl <= 3 * sr)
  in sizeOk && balOk && isBalanced l && isBalanced r

main :: IO ()
main = do
  let m3 = MS.fromList [(1 :: Int, 1 :: Int), (2, 2), (3, 3)]
  let m20 = MS.fromList [(k, k) | k <- [1 :: Int .. 20]]
  let ml3 = ML.fromList [(1 :: Int, 1 :: Int), (2, 2), (3, 3)]
  let ml20 = ML.fromList [(k, k) | k <- [1 :: Int .. 20]]
  let keepGt1 x = if x > 1 then Just (x * 10) else Nothing
  let keepMult3 x = if x `mod` 3 == 0 then Just (x * 10) else Nothing
  let keepEnds x = if x == 1 || x == 20 then Just x else Nothing
  print (MS.mapMaybe Just (MS.empty :: MS.Map Int Int))
  print (MS.mapMaybe (\_ -> Nothing :: Maybe Int) m3)
  print (MS.mapMaybe keepGt1 m3)
  print (ML.mapMaybe Just (ML.empty :: ML.Map Int Int))
  print (ML.mapMaybe (\_ -> Nothing :: Maybe Int) ml3)
  print (ML.mapMaybe keepGt1 ml3)
  let s1 = MS.mapMaybe keepMult3 m20
  let s2 = ML.mapMaybe keepMult3 ml20
  let s3 = MS.mapMaybe keepEnds m20
  print (MS.toAscList s1)
  print (MI.size s1)
  print (isBalanced s1)
  print (ML.toAscList s2)
  print (ML.size s2)
  print (isBalanced s2)
  print (MS.toAscList s3)
  print (MI.size s3)
  print (isBalanced s3)
"#;
    let mods = compile_hs(src).expect("compile Map.mapMaybe");
    assert_e2e_wasm_and_native(
        &mods,
        "fromList []\nfromList []\nfromList [(2,20),(3,30)]\nfromList []\nfromList []\nfromList [(2,20),(3,30)]\n[(3,30),(6,60),(9,90),(12,120),(15,150),(18,180)]\n6\nTrue\n[(3,30),(6,60),(9,90),(12,120),(15,150),(18,180)]\n6\nTrue\n[(1,1),(20,20)]\n2\nTrue\n",
    );

    let strict_trap_src = r#"module Main where
import qualified Data.Map.Strict as MS
main :: IO ()
main = print (unused (MS.mapMaybe (\_ -> Just (undefined :: Int)) (MS.singleton (1 :: Int) (1 :: Int))))
  where unused m = length m
"#;
    let strict_trap_mods = compile_hs(strict_trap_src).expect("compile mapMaybe strictness");
    assert_e2e_wasm_and_native_traps(&strict_trap_mods, "");
}

#[test]
fn adr0153_i6_map_strict_bang_operator() {
    let ok_src = r#"module Main where
import qualified Data.Map.Strict as M
main :: IO ()
main = do
  let m = M.fromList [("a", 1 :: Int), ("b", 2)]
  print (m M.! "a")
  print (m M.! "b")
"#;
    let ok_mods = compile_hs(ok_src).expect("compile Data.Map.Strict.!");
    assert_e2e_wasm_and_native(&ok_mods, "1\n2\n");

    let miss_src = r#"module Main where
import qualified Data.Map.Strict as M
main :: IO ()
main = print ((M.empty :: M.Map String Int) M.! "a")
"#;
    let miss_mods = compile_hs(miss_src).expect("compile Data.Map.Strict.! missing key");
    assert_e2e_wasm_and_native_traps(&miss_mods, "");
}

#[test]
fn adr0153_i7_text_map_empty_and_multibyte() {
    let src = r#"module Main where
import qualified Data.Text as T
main :: IO ()
main = do
  print (T.map id T.empty == T.empty)
  putStrLn (T.unpack (T.map (\c -> if c == '-' then '_' else c) (T.pack "a-bあ-c")))
  let replaced = T.map (\c -> if c == 'あ' then 'い' else c) (T.pack "aあb-c")
  putStrLn (T.unpack replaced)
  print (T.length replaced)
"#;
    let mods = compile_hs(src).expect("compile Data.Text.map");
    assert_e2e_wasm_and_native(&mods, "True\na_bあ_c\naいb-c\n5\n");
}

#[test]
fn adr0153_a2_peg_hs_patterns() {
    let src = r#"module Main where

import qualified Data.Map.Strict as M
import qualified Data.Map as ML
import qualified Data.Text as T

newtype OGroup = OGroup [([Int], Maybe Int)] deriving (Eq, Show)

remapOGroup :: (Maybe Int -> Maybe Int) -> OGroup -> OGroup
remapOGroup f (OGroup xs) = OGroup (map (fmap f) xs)

isIdentCh :: Char -> Bool
isIdentCh c = (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '_'

sanitizeIdent :: T.Text -> T.Text
sanitizeIdent t = T.map (\c -> if isIdentCh c then c else '_') t

main :: IO ()
main = do
  -- HighlightTextMate / Incremental style list traverse without Data.Traversable import
  print (traverse (\x -> if x > 0 then Just (x * 2) else Nothing) [1 :: Int, 2, 3])
  -- Interpret style pair <$> and OGroup fmap
  let pairResult = (+ 10) <$> (1 :: Int, 5 :: Int)
  print pairResult
  print (remapOGroup (fmap (+ 1)) (OGroup [([1, 2], Just 3), ([4], Nothing)]))
  -- Interpret style M.filter + traverse and M.!
  let counts = M.fromList [("a", 2 :: Int), ("b", 0), ("c", 5)]
  let tables = traverse (const (Just (100 :: Int))) (M.filter (> 0) counts)
  case tables of
    Just tm -> print (tm M.! "a" + tm M.! "c")
    Nothing -> print (0 :: Int)
  -- Interpret style Data.Map alias
  let ml = ML.fromList [(1 :: Int, 10 :: Int), (2, 20)]
  print (traverse (\x -> Just (x + 1)) ml)
  -- Codegen.Rust style M.mapMaybe and T.map
  let messageMap = M.fromList [("r1", "m1"), ("r2", "missing"), ("r3", "m3")]
  let messagesMap = M.fromList [("m1", "err1"), ("m3", "err3")]
  print (M.mapMaybe (`M.lookup` messagesMap) messageMap)
  putStrLn (T.unpack (sanitizeIdent (T.pack "my-rule.v2")))
"#;
    let mods = compile_hs(src).expect("compile peg-hs patterns");
    assert_e2e_wasm_and_native(
        &mods,
        "Just [2,4,6]\n(1,15)\nOGroup [([1,2],Just 4),([4],Nothing)]\n200\nJust (fromList [(1,11),(2,21)])\nfromList [(\"r1\",\"err1\"),(\"r3\",\"err3\")]\nmy_rule_v2\n",
    );
}
