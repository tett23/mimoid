use mimoid_hs::lower::compile_source;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

const HS_OFFICIAL: &str = r#"module Main where
import Data.IORef
import Control.Exception (catch, throwIO, ErrorCall(..), SomeException)

tak :: Int -> Int -> Int -> Int
tak x y z
  | y >= x    = z
  | otherwise = tak (tak (x - 1) y z) (tak (y - 1) z x) (tak (z - 1) x y)

queens :: Int -> [[Int]]
queens n = gen n
  where
    gen 0 = [[]]
    gen k = [ q : qs | qs <- gen (k - 1), q <- [1..n], safe q 1 qs ]
    safe _ _ [] = True
    safe q d (x:xs) = q /= x && abs (q - x) /= d && safe q (d + 1) xs

primes :: [Int]
primes = sieve [2..]
  where
    sieve (p:xs) = p : sieve [ x | x <- xs, x `mod` p /= 0 ]
    sieve [] = []

newtonSqrt :: Double -> Int
newtonSqrt x = round (go x 25)
  where
    go :: Double -> Int -> Double
    go g 0 = g
    go g k = go (0.5 * (g + x / g)) (k - 1)

main :: IO ()
main = do
  let t = tak 18 12 6
      q = length (queens 8)
      p = sum (take 30 primes)
      sq = newtonSqrt 2000000000000.0
  ex <- catch (throwIO (ErrorCall "boom") >> return 0) (\(_ :: SomeException) -> return 77)
  r <- newIORef 0
  modifyIORef' r (+ (t + q + p + sq + ex))
  v <- readIORef r
  print v
"#;

const HS_LIB: &str = r#"module HsLib (runContainersMtl) where
import qualified Data.Map.Strict as M
import qualified Data.Set as S
import Control.Monad.State.Strict

stepState :: Int -> State Int Int
stepState k = do
  cur <- get
  put (cur + k)
  return (cur * 2 + k)

runContainersMtl :: Int -> Int
runContainersMtl n =
  let (vals, total) = runState (mapM stepState [1..n]) 0
      mp = foldl' (\m (k, v) -> M.insert k v m) M.empty (zip [1..n] vals)
      st = S.fromList [1, 3, 5, 7, 9, 11, 13]
      acc = S.foldl' (\s k -> s + M.findWithDefault 0 k mp) 0 st
  in total + acc
"#;

const HS_PARSER: &str = r#"module HsParser (evalExprStr) where
import Data.Char (isDigit, ord)

newtype Parser a = Parser { runParser :: String -> Maybe (a, String) }

instance Functor Parser where
  fmap f (Parser p) = Parser $ \s -> case p s of
    Nothing -> Nothing
    Just (a, s') -> Just (f a, s')

instance Applicative Parser where
  pure x = Parser $ \s -> Just (x, s)
  Parser pf <*> Parser px = Parser $ \s -> case pf s of
    Nothing -> Nothing
    Just (f, s') -> case px s' of
      Nothing -> Nothing
      Just (x, s'') -> Just (f x, s'')

instance Monad Parser where
  Parser px >>= f = Parser $ \s -> case px s of
    Nothing -> Nothing
    Just (x, s') -> runParser (f x) s'

altP :: Parser a -> Parser a -> Parser a
altP (Parser a) (Parser b) = Parser $ \s -> case a s of
  Just r -> Just r
  Nothing -> b s

sat :: (Char -> Bool) -> Parser Char
sat predC = Parser $ \s -> case s of
  (c:cs) | predC c -> Just (c, cs)
  _ -> Nothing

charP :: Char -> Parser Char
charP c = sat (== c)

spacesP :: Parser ()
spacesP = Parser $ \s -> case s of
  (' ':cs) -> runParser spacesP cs
  _ -> Just ((), s)

natP :: Parser Int
natP = do
  spacesP
  d <- sat (\c -> c >= '0' && c <= '9')
  go (ord d - ord '0')
  where
    go acc = altP (do d <- sat (\c -> c >= '0' && c <= '9'); go (acc * 10 + (ord d - ord '0'))) (pure acc)

factorP :: Parser Int
factorP = do
  spacesP
  altP (do _ <- charP '('; v <- exprP; spacesP; _ <- charP ')'; pure v) natP

termP :: Parser Int
termP = factorP >>= rest
  where
    rest acc = altP (do spacesP; _ <- charP '*'; b <- factorP; rest (acc * b))
              (altP (do spacesP; _ <- charP '/'; b <- factorP; rest (acc `div` b)) (pure acc))

exprP :: Parser Int
exprP = termP >>= rest
  where
    rest acc = altP (do spacesP; _ <- charP '+'; b <- termP; rest (acc + b))
              (altP (do spacesP; _ <- charP '-'; b <- termP; rest (acc - b)) (pure acc))

evalExprStr :: String -> Int
evalExprStr s = case runParser exprP s of
  Just (v, _) -> v
  Nothing -> -999999
"#;

const HS_MAIN: &str = r#"module Main where
import HsLib (runContainersMtl)
import HsParser (evalExprStr)

main :: IO ()
main = do
  let a = runContainersMtl 15
      b = evalExprStr "((12 + 8) * 3 - 6 / 2) + 42"
  putStrLn (show a ++ " " ++ show b)
"#;

#[test]
fn haskell_rejects_invalid_syntax() {
    let err = compile_source(Path::new("Bad.hs"), "main = ((\n", true).unwrap_err();
    assert!(err.contains("syntax error"), "unexpected error: {err}");
}

#[test]
fn haskell_official_e2e() {
    let m =
        compile_source(Path::new("HsOfficial.hs"), HS_OFFICIAL, true).expect("compile official");
    assert_e2e_wasm_and_native(&[m], "1415983\n");
}

#[test]
fn haskell_multi_module_e2e() {
    let m_main = compile_source(Path::new("HsMain.hs"), HS_MAIN, true).expect("compile main");
    let m_lib = compile_source(Path::new("HsLib.hs"), HS_LIB, false).expect("compile lib");
    let m_parser =
        compile_source(Path::new("HsParser.hs"), HS_PARSER, false).expect("compile parser");
    assert_e2e_wasm_and_native(&[m_main, m_lib, m_parser], "575 99\n");
}

#[test]
fn adr0024_i2_haskell_lazy_fibs_ioref_e2e() {
    let src = r#"module Main where
import Data.IORef

fibs :: [Int]
fibs = 0 : 1 : zipWith (+) fibs (tail fibs)

main :: IO ()
main = do
  r <- newIORef (fibs !! 10)
  a <- readIORef r
  writeIORef r (a + 1)
  b <- readIORef r
  print (b - 1)
"#;
    let m = compile_source(Path::new("Fibs.hs"), src, true).expect("compile fibs");
    assert_e2e_wasm_and_native(&[m], "55\n");
}

#[test]
fn adr0024_i2_haskell_extensions_state_bits_e2e() {
    let src = r#"module Main where
import Data.Bits
import Control.Monad.State.Strict

classify :: Int -> Int
classify = \case
  0 -> 10
  1 -> 20
  n -> if | n < 0 -> -1
          | n > 5 -> n * 2
          | otherwise -> n + 1

bump :: State Int Int
bump = do
  modify (+ 5)
  get

fibs :: [Int]
fibs = 0 : 1 : zipWith (+) fibs (tail fibs)

main :: IO ()
main = do
  let a = classify 12
      b = ((13 `shiftL` 3) .&. 255) `xor` (3 .|. 5)
      (c, st) = runState (bump >> bump) 10
      q = (19 `quot` 4) + (19 `rem` 4) + (12 `mod` 5)
      f = fibs !! 8
  putStrLn (show a ++ " " ++ show b ++ " " ++ show st ++ " " ++ show (q + 0 * c) ++ " " ++ show (f - 1))
"#;
    let m = compile_source(Path::new("HsExt.hs"), src, true).expect("compile HsExt");
    assert_e2e_wasm_and_native(&[m], "24 111 20 9 20\n");
}

// ADR 0048: syntax used by peg-hs generated parsers and peg-runtime.

fn assert_hs_runs(name: &str, src: &str, expected: &str) {
    let m = compile_source(Path::new(name), src, true)
        .unwrap_or_else(|e| panic!("compile {name}: {e}"));
    assert_e2e_wasm_and_native(&[m], expected);
}

#[test]
fn adr0048_i1_i2_data_without_deriving_then_decl() {
    let src = "module Main where\ndata S = S Int\nmain = print 1\n";
    assert_hs_runs("Adr0048DataNext.hs", src, "1\n");
}

#[test]
fn adr0048_i2_indented_line_is_constructor_argument() {
    let src = r#"module Main where
data S = S Int
  Int

second :: S -> Int
second (S _ b) = b

main :: IO ()
main = print (second (S 1 2))
"#;
    assert_hs_runs("Adr0048DataCont.hs", src, "2\n");
}

#[test]
fn adr0048_i1_deriving_qualified_class() {
    let src = r#"module Main where
import qualified Prelude as P
newtype T = T Int deriving (P.Eq)
main = print 1
"#;
    assert_hs_runs("Adr0048Deriving.hs", src, "1\n");
}

#[test]
fn adr0048_i1_qualified_operator_section() {
    let src = r#"module Main where
import qualified Prelude as P
f = (P.negate P.. P.negate)
main = print (f 1)
"#;
    assert_hs_runs("Adr0048QualOp.hs", src, "1\n");
}

#[test]
fn adr0048_i1_qualified_operator_infix_and_section() {
    let src = r#"module Main where
import qualified Prelude as P
g = (P.+ 2)
main = do
  print (1 P.+ 2)
  print (g 5)
  print (if 3 P.== 3 then 1 else 0)
"#;
    assert_hs_runs("Adr0048QualOpInfix.hs", src, "3\n7\n1\n");
}

#[test]
fn adr0048_i1_strict_fields() {
    let src = r#"module Main where
data P = P !Int deriving Eq
data Q = Q { qa :: !Int, qb :: !(Int) }

unP :: P -> Int
unP (P n) = n

main :: IO ()
main = do
  print (unP (P 7))
  print (qb (Q 1 2))
"#;
    assert_hs_runs("Adr0048Strict.hs", src, "7\n2\n");
}

#[test]
fn adr0048_i1_rank_n_type() {
    let src = r#"module Main where
f :: (forall s. s -> s) -> Int
f g = g 3

main :: IO ()
main = print (f (\x -> x))
"#;
    assert_hs_runs("Adr0048RankN.hs", src, "3\n");
}

#[test]
fn adr0048_i1_i3_record_construction_matches_positional() {
    let src = r#"module Main where
data C = C { x :: Int, y :: Int }

sumC :: C -> Int
sumC (C p q) = p * 10 + q

main :: IO ()
main = do
  print (sumC (C {x = 1, y = 2}))
  print (sumC (C 1 2))
  print (sumC (C {y = 2, x = 1}))
"#;
    assert_hs_runs("Adr0048RecCon.hs", src, "12\n12\n12\n");
}

#[test]
fn adr0048_i3_record_update_matches_positional() {
    let src = r#"module Main where
data C = C { x :: Int, y :: Int }

sumC :: C -> Int
sumC (C p q) = p * 10 + q

main :: IO ()
main = do
  print (sumC ((C 1 2) { y = 5 }))
  print (sumC (C 1 5))
"#;
    assert_hs_runs("Adr0048RecUpd.hs", src, "15\n15\n");
}

#[test]
fn adr0048_i1_i3_record_pattern_matches_positional() {
    let src = r#"module Main where
data C = C { x :: Int, y :: Int }

getX :: C -> Int
getX C {x = n} = n

getY :: C -> Int
getY (C _ n) = n

main :: IO ()
main = do
  print (getX (C 1 2))
  print (getY (C 1 2))
"#;
    assert_hs_runs("Adr0048RecPat.hs", src, "1\n2\n");
}

#[test]
fn adr0048_i1_as_pattern_returns_matched_value() {
    let src = r#"module Main where
f :: Maybe Int -> Maybe Int
f a@(Just x) = a
f Nothing = Nothing

g :: Maybe Int -> Int
g a@(Just x) = case a of
  Just y -> x + y
  Nothing -> 0
g Nothing = 0

main :: IO ()
main = do
  case f (Just 4) of
    Just n -> print n
    Nothing -> print 0
  print (g (Just 5))
"#;
    assert_hs_runs("Adr0048AsPat.hs", src, "4\n10\n");
}

#[test]
fn adr0048_i4_do_tuple_pattern_bind() {
    let src = "module Main where\nmain = do { (a, b) <- return (1, 2); print a }\n";
    assert_hs_runs("Adr0048DoTuple.hs", src, "1\n");
}

#[test]
fn adr0048_i4_do_wildcard_in_tuple_pattern_bind() {
    let src = "module Main where\nmain = do { (_, b) <- return (1, 2); print b }\n";
    assert_hs_runs("Adr0048DoWild.hs", src, "2\n");
}

#[test]
fn adr0048_i4_do_constructor_pattern_bind() {
    let src = "module Main where\nmain = do { Just n <- return (Just 3); print n }\n";
    assert_hs_runs("Adr0048DoCon.hs", src, "3\n");
}

#[test]
fn adr0048_i4_do_pattern_bind_failure_is_runtime_error() {
    let src = r#"module Main where
import Control.Exception (catch, SomeException)

main :: IO ()
main = do
  r <- catch (do { Just n <- return Nothing; print n; return 0 }) (\(_ :: SomeException) -> return 77)
  print r
"#;
    assert_hs_runs("Adr0048DoFail.hs", src, "77\n");
}

#[test]
fn adr0048_i5_existing_haskell_e2e_unchanged() {
    haskell_rejects_invalid_syntax();
    haskell_official_e2e();
    haskell_multi_module_e2e();
    adr0024_i2_haskell_lazy_fibs_ioref_e2e();
    adr0024_i2_haskell_extensions_state_bits_e2e();
}

// A2: peg-runtime's Internal.hs puts the `where` of a function below a `case` whose
// alternatives are indented deeper.
#[test]
fn adr0048_a2_where_below_case_belongs_to_function() {
    let src = r#"module Main where
f :: Maybe Int -> Int
f m = case m of
    Just n -> n + k
    Nothing -> k
  where
    k = 10

main :: IO ()
main = do
  print (f (Just 1))
  print (f Nothing)
"#;
    assert_hs_runs("Adr0048CaseWhere.hs", src, "11\n10\n");
}

#[test]
fn adr0048_i3_empty_record_pattern_matches_positional_constructor() {
    let src = r#"module Main where
data R = A Int Int | B

isA :: R -> Int
isA A {} = 1
isA B {} = 0

main :: IO ()
main = do
  print (isA (A 1 2))
  print (isA B)
"#;
    assert_hs_runs("Adr0048RecEmpty.hs", src, "1\n0\n");
}

fn compile_err(name: &str, src: &str) -> String {
    match compile_source(Path::new(name), src, true) {
        Ok(_) => panic!("{name}: expected a compile error, but it compiled"),
        Err(e) => e,
    }
}

fn assert_unknown(name: &str, src: &str, ident: &str) {
    let err = compile_err(name, src);
    let want = format!("unknown function '{ident}'");
    assert!(err.contains(&want), "{name}: want `{want}`, got: {err}");
}

#[test]
fn adr0049_i2_qualified_unknown_function_is_error() {
    let src = r#"module Main where
import qualified Data.Map.Strict as M

main :: IO ()
main = print (M.noSuchFn 1)
"#;
    assert_unknown("QualUnknown.hs", src, "M.noSuchFn");
}

#[test]
fn adr0049_i2_unqualified_unknown_function_is_error() {
    let src = r#"module Main where

main :: IO ()
main = print (noSuchFn 1 2)
"#;
    assert_unknown("Unknown.hs", src, "noSuchFn");
}

#[test]
fn adr0049_i2_unknown_bare_name_is_error() {
    let src = r#"module Main where

main :: IO ()
main = print noSuchValue
"#;
    assert_unknown("UnknownVal.hs", src, "noSuchValue");
}

#[test]
fn adr0049_i2_unknown_operator_is_error() {
    let src = r#"module Main where

main :: IO ()
main = print (1 <+> 2)
"#;
    assert_unknown("UnknownOp.hs", src, "<+>");
}

#[test]
fn adr0049_i2_unknown_backtick_function_is_error() {
    let src = r#"module Main where

main :: IO ()
main = print (1 `noSuchOp` 2)
"#;
    assert_unknown("UnknownTick.hs", src, "noSuchOp");
}

#[test]
fn adr0049_i2_map_size_from_list_is_error() {
    // ADR 0049 A1: `size` and `fromList` of Data.Map are not in the name table.
    let src = r#"module Main where
import qualified Data.Map.Strict as M

main :: IO ()
main = print (M.size (M.fromList [(1, 2)]))
"#;
    let err = compile_err("MapSize.hs", src);
    assert!(
        err.contains("unknown function 'M."),
        "unexpected error: {err}"
    );
}

#[test]
fn adr0049_i2_fmap_on_maybe_is_error() {
    let src = r#"module Main where

main :: IO ()
main = print (fmap (\r -> r + 1) (Just 3))
"#;
    assert_unknown("FmapMaybe.hs", src, "fmap");
}

#[test]
fn adr0049_i2_length_of_string_is_not_silently_zero() {
    // `length "abc"` gave 0. Until the source base library lands, the lowering rejects it.
    let src = r#"module Main where

main :: IO ()
main = putStrLn (show (length "abc"))
"#;
    let err = compile_err("LenStr.hs", src);
    assert!(err.contains("'length'"), "unexpected error: {err}");
}

#[test]
fn adr0049_i2_user_module_imports_resolve() {
    // One test, run in sequence: the harness keys its native link directory by
    // process id and artifact size, so parallel tests with equal artifacts collide.
    let qualified = r#"module Main where
import qualified HsLib as L

main :: IO ()
main = print (L.runContainersMtl 15)
"#;
    let open = r#"module Main where
import HsLib

main :: IO ()
main = print (runContainersMtl 15)
"#;
    for (name, main) in [("QMain.hs", qualified), ("OMain.hs", open)] {
        let m_main = compile_source(Path::new(name), main, true).expect("compile main");
        let m_lib = compile_source(Path::new("HsLib.hs"), HS_LIB, false).expect("compile lib");
        assert_e2e_wasm_and_native(&[m_main, m_lib], "575\n");
    }
}

#[test]
fn adr0049_i2_unknown_name_writes_no_output() {
    let dir = std::env::temp_dir().join(format!("mimoid-hs-adr0049-i2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let src_path = dir.join("Main.hs");
    std::fs::write(
        &src_path,
        "module Main where\nimport qualified Data.Map.Strict as M\n\nmain :: IO ()\nmain = print (M.noSuchFn 1)\n",
    )
    .expect("write source");
    for (out_name, emit) in [("out.mcor", "mcor"), ("out.exe", "exe")] {
        let out = dir.join(out_name);
        let res = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
            .arg(&src_path)
            .arg("-o")
            .arg(&out)
            .args(["--emit", emit])
            .output()
            .expect("run mimoid-hs");
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(!res.status.success(), "--emit {emit}: expected failure");
        assert!(
            stderr.contains("unknown function 'M.noSuchFn'"),
            "--emit {emit}: unexpected stderr: {stderr}"
        );
        assert!(!out.exists(), "--emit {emit}: output was written");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn adr0049_i4_reserved_prim_prefix_is_error() {
    let src = r#"module Main where

prim'refNew :: Int
prim'refNew = 1

main :: IO ()
main = print prim'refNew
"#;
    let err = compile_err("Reserved.hs", src);
    assert!(
        err.contains("reserved name 'prim'refNew'"),
        "unexpected error: {err}"
    );
}

#[test]
fn adr0049_i4_reserved_prim_prefix_in_local_binding_is_error() {
    let src = r#"module Main where

main :: IO ()
main = print (f 1)
  where
    f prim'x = prim'x + 1
"#;
    let err = compile_err("ReservedLocal.hs", src);
    assert!(
        err.contains("reserved name 'prim'x'"),
        "unexpected error: {err}"
    );
}

#[test]
fn adr0053_a2_int_list_and_map() {
    let src = r#"module Main where

assocFind :: Int -> [(Int, Int)] -> Maybe Int
assocFind _ [] = Nothing
assocFind k ((k0, v) : rest) = if k == k0 then Just v else assocFind k rest

main :: IO ()
main = do
  let a = 9223372036854775807 :: Int
      b = (-9223372036854775807) - 1 :: Int
      c = 34359738376 :: Int
      xs = [a, b, c]
      m = [(1, a), (2, b), (3, c)]
  case xs of
    [x0, x1, x2] ->
      case (assocFind 1 m, assocFind 2 m, assocFind 3 m) of
        (Just va, Just vb, Just vc) ->
          putStrLn (show x0 ++ " " ++ show x1 ++ " " ++ show x2 ++ " " ++ show va ++ " " ++ show vb ++ " " ++ show vc)
        _ -> putStrLn "bad"
    _ -> putStrLn "bad"
"#;
    let m = compile_source(Path::new("Main.hs"), src, true).expect("compile");
    assert_e2e_wasm_and_native(
        &[m],
        "9223372036854775807 -9223372036854775808 34359738376 9223372036854775807 -9223372036854775808 34359738376\n",
    );
}
