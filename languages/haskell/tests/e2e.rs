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
    let mods = compile_files(&[
        ("HsMain.hs", HS_MAIN),
        ("HsLib.hs", HS_LIB),
        ("HsParser.hs", HS_PARSER),
    ])
    .expect("compile program");
    assert_e2e_wasm_and_native(&mods, "575 99\n");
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
      b = ((13 `shiftL` 3) .&. 255) `xor` (3 .|. 5) :: Int
      (c, st) = runState (bump >> bump) 10
      q = (19 `quot` 4) + (19 `rem` 4) + (12 `mod` 5)
      f = fibs !! 8
  putStrLn (show a ++ " " ++ show b ++ " " ++ show st ++ " " ++ show (q + 0 * c) ++ " " ++ show (f - 1))
"#;
    let m = compile_source(Path::new("HsExt.hs"), src, true).expect("compile HsExt");
    assert_e2e_wasm_and_native(&[m], "24 111 20 9 20\n");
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

/// ADR 0048 drops import qualifiers; a library qualifier must not fall back to an open
/// user-module import, so an unknown library-qualified name stays an error.
#[test]
fn adr0049_i2_library_qualified_unknown_beside_open_user_import_is_error() {
    let src = r#"module Main where
import qualified Prelude as P
import Helper

main :: P.IO ()
main = P.print (P.noSuchFn 1)
"#;
    let helper = "module Helper where\n\nnoSuchFn :: Int -> Int\nnoSuchFn x = x\n";
    let err = compile_files(&[("QualLibUnknown.hs", src), ("Helper.hs", helper)])
        .expect_err("expected a compile error");
    assert!(
        err.contains("unknown function 'P.noSuchFn'"),
        "unexpected error: {err}"
    );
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
fn adr0049_i2_map_size_from_list_runs() {
    // ADR 0049 left `size` of Data.Map.Strict out; ADR 0236 exports it.
    let src = r#"module Main where
import qualified Data.Map.Strict as M

main :: IO ()
main = print (M.size (M.fromList [(1, 2)]))
"#;
    let m = compile_source(Path::new("MapSize.hs"), src, true).expect("compile MapSize");
    assert_e2e_wasm_and_native(&[m], "1\n");
}

// ADR 0049 boundary table. Expected values are the output of GHC 9.10.3 on the same
// programs (`ghc-9.10.3 -O0`).

const HS_ST: &str = r#"module Main where

newtype St a = St (Int -> (a, Int))

runSt :: St a -> Int -> (a, Int)
runSt (St f) s = f s

instance Functor St where
  fmap f (St g) = St (\s -> let (a, s') = g s in (f a, s'))

instance Applicative St where
  pure x = St (\s -> (x, s))
  St f <*> St g = St (\s -> let (h, s1) = f s
                                (a, s2) = g s1
                            in (h a, s2))

instance Monad St where
  St g >>= k = St (\s -> let (a, s') = g s in runSt (k a) s')

instance MonadFail St where
  fail msg = St (\_ -> error msg)

getSt :: St Int
getSt = St (\s -> (s, s))
"#;

/// I1, I6: `do` on a user-defined `Monad` instance; `return` is the instance's.
#[test]
fn adr0049_i1_i6_user_monad_do() {
    let src = format!(
        "{HS_ST}\nviaDo :: St Int\nviaDo = do\n  x <- getSt\n  return (x * 10)\n\nmain :: IO ()\nmain = print (fst (runSt viaDo 4))\n"
    );
    assert_hs_runs("Adr0049StDo.hs", &src, "40\n");
}

/// I1: the same computation written with the instance's `>>=` and `pure`.
#[test]
fn adr0049_i1_user_monad_explicit_bind() {
    let src = format!(
        "{HS_ST}\nviaBind :: St Int\nviaBind = getSt >>= \\x -> pure (x * 10)\n\nmain :: IO ()\nmain = print (fst (runSt viaBind 4))\n"
    );
    assert_hs_runs("Adr0049StBind.hs", &src, "40\n");
}

/// I1: a tuple pattern bound in `do` on a user-defined monad.
#[test]
fn adr0049_i1_user_monad_do_tuple_pattern() {
    let src = format!(
        "{HS_ST}\ntuplePat :: St Int\ntuplePat = do\n  (a, b) <- St (\\s -> ((s, s + 1), s))\n  pure (a + b)\n\nmain :: IO ()\nmain = print (fst (runSt tuplePat 4))\n"
    );
    assert_hs_runs("Adr0049StTuple.hs", &src, "9\n");
}

/// I1: a failed constructor pattern in `do` stops the program with a runtime error
/// (GHC 9.10.3 exits with 1 through the `MonadFail` instance).
#[test]
fn adr0049_i1_user_monad_do_pattern_failure_is_runtime_error() {
    let src = format!(
        "{HS_ST}\nfailing :: St Int\nfailing = do\n  Just n <- St (\\s -> (Nothing, s))\n  pure n\n\nmain :: IO ()\nmain = print (fst (runSt failing 4))\n"
    );
    let dir = std::env::temp_dir().join(format!("mimoid-hs-adr0049-i1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let src_path = dir.join("Main.hs");
    std::fs::write(&src_path, src).expect("write source");
    let exe = dir.join("main.exe");
    let built = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .arg(&src_path)
        .arg("-o")
        .arg(&exe)
        .args(["--emit", "exe"])
        .output()
        .expect("run mimoid-hs");
    assert!(
        built.status.success(),
        "compile failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let run = std::process::Command::new(&exe).output().expect("run exe");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!run.status.success(), "expected a runtime error");
    assert!(
        run.stdout.is_empty(),
        "unexpected output: {}",
        String::from_utf8_lossy(&run.stdout)
    );
}

/// I2, I3: `length` of a string (it gave 0 before the base library).
#[test]
fn adr0049_i2_i3_length_of_string() {
    let src = "module Main where\n\nmain :: IO ()\nmain = putStrLn (show (length \"abc\"))\n";
    assert_hs_runs("Adr0049LenStr.hs", src, "3\n");
}

/// I3: `fmap` on `Maybe` (it was an unknown function before the base library).
#[test]
fn adr0049_i3_fmap_on_maybe() {
    let src = "module Main where\n\nmain :: IO ()\nmain = do\n  print (fmap (+ 1) (Just 3))\n  print (fmap (\\r -> r + 1) (Just 3))\n";
    assert_hs_runs("Adr0049FmapMaybe.hs", src, "Just 4\nJust 4\n");
}

/// I3: `show` of a Double has GHC's format.
#[test]
fn adr0049_i3_show_double() {
    let src = r#"module Main where

main :: IO ()
main = do
  print (1.5 :: Double)
  print (0.1 :: Double)
  print (1.0e-2 :: Double)
  print (1.0e7 :: Double)
  print (9999999.0 :: Double)
  print (123456.789 :: Double)
  print (-2.5 :: Double)
  print (Just (-2.5 :: Double))
  print (1 / 3 :: Double)
  print (2 / 0 :: Double)
  print (0 :: Double)
  print (5.0e-324 :: Double)
  print (1.7976931348623157e308 :: Double)
  print (fromIntegral (3 :: Int) * 0.1 :: Double)
  print (100 :: Double)
"#;
    let want = "1.5\n0.1\n1.0e-2\n1.0e7\n9999999.0\n123456.789\n-2.5\nJust (-2.5)\n0.3333333333333333\nInfinity\n0.0\n5.0e-324\n1.7976931348623157e308\n0.30000000000000004\n100.0\n";
    assert_hs_runs("Adr0049ShowDouble.hs", src, want);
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
        let mods = compile_files(&[(name, main), ("HsLib.hs", HS_LIB)]).expect("compile program");
        assert_e2e_wasm_and_native(&mods, "575\n");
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
// ADR 0048: syntax used by peg-hs generated parsers and peg-runtime.

fn assert_hs_runs(name: &str, src: &str, expected: &str) {
    let m = compile_source(Path::new(name), src, true)
        .unwrap_or_else(|e| panic!("compile {name}: {e}"));
    assert_e2e_wasm_and_native(&[m], expected);
}

/// The loops of the library over 20,000 elements, on the stack of the main thread of Node.
/// The output is the one of GHC 9.10.3.
#[test]
fn library_list_loops_do_not_use_the_stack() {
    let src = r#"module Main where
import qualified Data.Foldable as F
import qualified Data.Map as M

main :: IO ()
main = do
  let n = 20000 :: Int
      xs = [1 .. n]
      cs = replicate n 'a'
      m = M.fromList (zip xs xs)
  print [elem 0 xs, elem 'b' cs, elem 0 m, notElem 0 xs, F.notElem 0 xs]
  print [any (> n) xs, all (<= n) xs, or (map (> n) xs), and (map (<= n) xs)]
  print [F.any (> n) m, F.all (<= n) m, F.or (map (> n) xs), F.and (map (<= n) xs)]
  print (cs == cs, cs == cs ++ "b")
  print [x | x <- xs, x > n]
  print (length (concat (replicate n "")), concatMap (\x -> [x | x == n]) xs)
  -- They stay lazy.
  print [or [True, undefined], any even [1 ..], and [False, undefined], all odd [1 ..]]
  print (elem 3 [1 ..], F.elem 1 [1, undefined], take 3 (concat [[1, 2], [], 3 : undefined]))
  print (take 2 (concatMap (\x -> [x, x]) [1 ..]), [1, 2] == [2, undefined])
"#;
    let expected = "\
[False,False,False,True,True]\n\
[False,True,False,True]\n\
[False,True,False,True]\n\
(True,False)\n\
[]\n\
(0,[20000])\n\
[True,True,False,False]\n\
(True,True,[1,2,3])\n\
([1,1],False)\n\
";
    assert_hs_runs("LibraryListLoops.hs", src, expected);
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
import Prelude (Int, print)
newtype T = T Int deriving (P.Eq)
main = print 1
"#;
    assert_hs_runs("Adr0048Deriving.hs", src, "1\n");
}

#[test]
fn adr0048_i1_qualified_operator_section() {
    let src = r#"module Main where
import qualified Prelude as P
import Prelude (print)
f = (P.negate P.. P.negate)
main = print (f 1)
"#;
    assert_hs_runs("Adr0048QualOp.hs", src, "1\n");
}

#[test]
fn adr0048_i1_qualified_operator_infix_and_section() {
    let src = r#"module Main where
import qualified Prelude as P
import Prelude (print)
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
  r <- catch (do { Just n <- return (Nothing :: Maybe Int); print n; return 0 }) (\(_ :: SomeException) -> return 77)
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

// A2: peg-runtime's Syntax.hs (lines 371 to 403) gives a case alternative its own
// `where`, and the function a `where` of its own below the `case`.
#[test]
fn adr0048_a2_where_of_case_alternative_then_where_of_function() {
    let src = r#"module Main where
f :: Int -> Int
f c = case c of
  0 -> k
  n -> go n
    where
      go x = x + k
  where
    k = 2

main :: IO ()
main = do
  print (f 0)
  print (f 3)
"#;
    assert_hs_runs("Adr0048AltWhere.hs", src, "2\n5\n");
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

// ---------------------------------------------------------------------------
// ADR 0049 I1: type inference over user modules and the base library.
// ---------------------------------------------------------------------------

fn check(files: &[(&str, &str)]) -> Result<(), String> {
    let fs: Vec<(std::path::PathBuf, String)> = files
        .iter()
        .map(|(n, s)| (std::path::PathBuf::from(n), (*s).to_owned()))
        .collect();
    mimoid_hs::program::check_program(&fs).map(|_| ())
}

fn assert_type_error(src: &str, needle: &str) {
    let err = check(&[("Main.hs", src)]).expect_err("expected a type error");
    assert!(err.contains(needle), "error {err:?} lacks {needle:?}");
}

#[test]
fn adr0049_i1_base_library_type_checks() {
    check(&[(
        "Main.hs",
        "module Main where\nimport Data.IORef\nimport Data.Char\nimport Data.Bits\nimport Control.Monad\nimport Control.Exception\nimport Control.Monad.State.Strict\nimport qualified Data.Map.Strict as M\nimport qualified Data.Set as S\nmain :: IO ()\nmain = return ()\n",
    )])
    .unwrap();
}

#[test]
fn adr0049_i1_existing_programs_type_check() {
    check(&[("Main.hs", HS_OFFICIAL)]).unwrap();
    check(&[
        ("Main.hs", HS_MAIN),
        ("HsLib.hs", HS_LIB),
        ("HsParser.hs", HS_PARSER),
    ])
    .unwrap();
}

#[test]
fn adr0049_i1_pure_is_chosen_by_result_type() {
    check(&[(
        "Main.hs",
        "module Main where\nf :: Int -> Maybe Int\nf x = pure (x + 1)\ng :: Int -> [Int]\ng x = return x\nmain :: IO ()\nmain = do\n  r <- pure (f 1)\n  print (r, g 2)\n",
    )])
    .unwrap();
}

#[test]
fn adr0049_i1_user_class_with_superclass_and_default() {
    check(&[(
        "Main.hs",
        "module Main where\nclass Show a => Pretty a where\n  pretty :: a -> String\n  pretty x = \"<\" ++ show x ++ \">\"\ninstance Pretty Int\ninstance Pretty a => Pretty [a] where\n  pretty xs = concatMap pretty xs\nmain :: IO ()\nmain = putStrLn (pretty [1, 2 :: Int])\n",
    )])
    .unwrap();
}

#[test]
fn adr0049_i1_polymorphic_recursion_through_signature() {
    check(&[(
        "Main.hs",
        "module Main where\nlen :: [a] -> Int\nlen [] = 0\nlen (_:xs) = 1 + len xs\nmain :: IO ()\nmain = print (len \"abc\" + len [True])\n",
    )])
    .unwrap();
}

#[test]
fn adr0049_i1_mismatch_is_error() {
    assert_type_error(
        "module Main where\nmain :: IO ()\nmain = print (1 + True)\n",
        "Bool",
    );
}

#[test]
fn adr0049_i1_missing_instance_is_error() {
    assert_type_error(
        "module Main where\ndata T = T\nmain :: IO ()\nmain = print T\n",
        "Show",
    );
}

#[test]
fn adr0049_i1_signature_too_general_is_error() {
    assert_type_error(
        "module Main where\nf :: a -> a\nf x = x + 1\nmain :: IO ()\nmain = print (f (1 :: Int))\n",
        "Num",
    );
}

#[test]
fn adr0049_i1_ambiguous_type_is_error() {
    assert_type_error(
        "module Main where\nmain :: IO ()\nmain = print []\n",
        "ambiguous type variable",
    );
}

#[test]
fn adr0049_i1_occurs_check_is_error() {
    assert_type_error(
        "module Main where\nf x = x x\nmain :: IO ()\nmain = return ()\n",
        "infinite",
    );
}

#[test]
fn adr0049_i1_numeric_defaulting_int_then_double() {
    check(&[(
        "Main.hs",
        "module Main where\nmain :: IO ()\nmain = print (2 ^ 10, 1.5 * 2, length [1, 2, 3])\n",
    )])
    .unwrap();
}

#[test]
fn adr0049_i1_let_bound_function_is_polymorphic() {
    check(&[(
        "Main.hs",
        "module Main where\nmain :: IO ()\nmain = let ident x = x in print (ident (1 :: Int), ident True)\n",
    )])
    .unwrap();
}

/// Compiles several modules together (ADR 0049: the type check needs every module).
fn compile_files(
    files: &[(&str, &str)],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let fs: Vec<(std::path::PathBuf, String)> = files
        .iter()
        .map(|(n, s)| (std::path::PathBuf::from(n), (*s).to_owned()))
        .collect();
    mimoid_hs::program::compile_program(&fs)
}

#[test]
fn adr0049_i1_derived_instances_type_check() {
    check(&[(
        "Main.hs",
        "module Main where\nimport qualified Prelude as P\nimport Prelude (IO, Int, print, (==), compare)\ndata Shape a = Circle a | Rect { w :: a, h :: a } | Empty deriving (P.Eq, P.Ord, P.Show)\nmain :: IO ()\nmain = print (Circle (1 :: Int) == Empty, compare (Rect 1 2) (Rect 1 (3 :: Int)), Rect 1 (2 :: Int))\n",
    )])
    .unwrap();
}

#[test]
fn adr0049_i1_derived_show_needs_field_instance() {
    assert_type_error(
        "module Main where\ndata Opaque = Opaque\ndata Box = Box Opaque deriving Show\nmain :: IO ()\nmain = print (Box Opaque)\n",
        "Show",
    );
}

#[test]
fn adr0049_i1_unsupported_deriving_is_error() {
    assert_type_error(
        "module Main where\ndata Box a = Box a deriving Num\nmain :: IO ()\nmain = return ()\n",
        "deriving Num",
    );
}

// ADR 0049 I3: the functions of the base library give GHC's values. The expected
// outputs are those of GHC 9.10.3 on the same programs (`ghc-9.10.3 -e main`).

#[test]
fn adr0049_i3_runst_and_stref() {
    let src = r#"module Main where
import Control.Monad.ST (runST)
import Data.STRef (newSTRef, modifySTRef', readSTRef, writeSTRef)

main :: IO ()
main = do
  print (runST (do { r <- newSTRef 1; modifySTRef' r (+ 1); readSTRef r }))
  print (runST (do { r <- newSTRef (10 :: Int); writeSTRef r 3; modifySTRef' r (* 7); readSTRef r }))
"#;
    assert_hs_runs("Adr0049I3St.hs", src, "2\n21\n");
}

#[test]
fn adr0049_i3_intmap() {
    let src = r#"module Main where
import qualified Data.IntMap.Strict as IM

main :: IO ()
main = do
  print (IM.lookup 1 (IM.insertWith (+) 1 2 (IM.insert 1 3 IM.empty)))
  print (IM.lookup 2 (IM.adjust (* 10) 2 (IM.insert 2 4 IM.empty)))
  print (IM.lookup 2 (IM.delete 2 (IM.insert 2 4 IM.empty)))
"#;
    assert_hs_runs("Adr0049I3IntMap.hs", src, "Just 5\nJust 40\nNothing\n");
}

#[test]
fn adr0049_i3_map() {
    let src = r#"module Main where
import qualified Data.Map.Strict as M

main :: IO ()
main = do
  print (M.lookup 2 (M.union (M.singleton 1 "a") (M.singleton 2 "b")))
  print (M.lookup 1 (M.union (M.singleton 1 "left") (M.singleton 1 "right")))
  print (M.lookup 'k' (M.insertWith (++) 'k' "new" (M.singleton 'k' "old")))
  print (M.lookup 3 (M.delete 3 (M.singleton 3 True)))
  print (M.lookup (5 :: Int) (foldr (\k m -> M.insertWith (+) k 1 m) M.empty [5, 1, 5, 9, 5 :: Int]))
"#;
    assert_hs_runs(
        "Adr0049I3Map.hs",
        src,
        "Just \"b\"\nJust \"left\"\nJust \"newold\"\nNothing\nJust 3\n",
    );
}

#[test]
fn adr0049_i3_set_and_intset() {
    let src = r#"module Main where
import qualified Data.Set as S
import qualified Data.IntSet as IS

main :: IO ()
main = do
  print (S.toAscList (S.union (S.singleton 3) (S.singleton 1)))
  print (S.toAscList (foldr (\x s -> S.union (S.singleton x) s) S.empty [5, 2, 8, 2, 1 :: Int]))
  print (IS.member 2 (IS.delete 2 (IS.singleton 2)))
  print (IS.member 4 (IS.union (IS.singleton 3) (IS.singleton 4)))
  print (IS.null IS.empty, IS.null (IS.singleton 0))
"#;
    assert_hs_runs(
        "Adr0049I3Set.hs",
        src,
        "[1,3]\n[1,2,5,8]\nFalse\nTrue\n(True,False)\n",
    );
}

#[test]
fn adr0049_i3_text_and_unsafe() {
    let src = r#"module Main where
import qualified Data.Text as T
import qualified Data.Text.Unsafe as TU

main :: IO ()
main = do
  print (T.length (T.pack "あa"))
  print (TU.lengthWord8 (T.pack "あa"))
  print (T.uncons (T.pack "あa"))
  print (T.break (== 'a') (T.pack "xyab"))
  print (T.concat [T.pack "ab", T.pack "", T.pack "c"])
  print (T.intercalate (T.pack ", ") [T.pack "x", T.pack "y", T.pack "z"])
  print (T.replicate 3 (T.pack "ab"))
  print (T.unlines [T.pack "a", T.pack "b"])
  print (T.foldl' (\n c -> n * 10 + fromEnum c - 48) 0 (T.pack "123"))
  print (TU.takeWord8 3 (TU.dropWord8 1 (T.pack "aあb")))
  print (case TU.iter (T.pack "aあb") 1 of TU.Iter c d -> (c, d))
"#;
    assert_hs_runs(
        "Adr0049I3Text.hs",
        src,
        "2\n4\nJust ('\\12354',\"a\")\n(\"xy\",\"ab\")\n\"abc\"\n\"x, y, z\"\n\"ababab\"\n\"a\\nb\\n\"\n123\n\"\\12354\"\n('\\12354',3)\n",
    );
}

#[test]
fn adr0049_i3_bytestring_encoding_and_builder() {
    let src = r#"module Main where
import qualified Data.ByteString as BS
import qualified Data.ByteString.Builder as B
import qualified Data.ByteString.Lazy as BL
import qualified Data.Text as T
import qualified Data.Text.Encoding as TE

main :: IO ()
main = do
  print (BS.length (TE.encodeUtf8 (T.pack "あ")))
  print (BS.length (BL.toStrict (B.toLazyByteString (B.word16BE 258))))
  print (BS.unpack (BL.toStrict (B.toLazyByteString (B.word8 1 <> B.word16BE 258 <> B.word32BE 16909060 <> B.word64BE 1))))
  print (BS.unpack (BL.toStrict (B.toLazyByteString (B.byteString (BS.pack [7, 8])))))
  print (BS.unpack (BS.take 2 (BS.pack [1, 2, 3])))
  print (fmap BS.unpack (BS.stripPrefix (BS.pack [1, 2]) (BS.pack [1, 2, 3])))
  print (fmap BS.unpack (BS.stripPrefix (BS.pack [2]) (BS.pack [1, 2, 3])))
  print (TE.decodeUtf8' (BS.pack [0xE3, 0x81, 0x82, 0x61]))
  print (either (const "error") T.unpack (TE.decodeUtf8' (BS.pack [0x61, 0xFF])))
  print (TE.decodeUtf8Lenient (BS.pack [0x61, 0xFF, 0x62]))
  print (fst (TE.validateUtf8Chunk (BS.pack [0x61, 0x62, 0xC3])))
  print (fst (TE.validateUtf8Chunk (BS.pack [0x61, 0xFF, 0x62])))
"#;
    assert_hs_runs(
        "Adr0049I3Bytes.hs",
        src,
        "3\n2\n[1,1,2,1,2,3,4,0,0,0,0,0,0,0,1]\n[7,8]\n[1,2]\nJust [3]\nNothing\nRight \"\\12354a\"\n\"error\"\n\"a\\65533b\"\n2\n1\n",
    );
}

#[test]
fn adr0049_i3_list_maybe_numeric_bits() {
    let src = r#"module Main where
import Data.List (partition, sortOn)
import Data.Maybe (fromMaybe, listToMaybe)
import Data.Bits (shiftL, (.|.))
import Numeric (showHex)

main :: IO ()
main = do
  print (sortOn negate [1, 3, 2])
  print (partition even [1, 2, 3])
  print (showHex 255 "")
  print (shiftL 1 4 .|. 1 :: Int)
  print (sortOn snd [(1, 'c'), (2, 'a'), (3, 'b'), (4, 'a')])
  print (fromMaybe 0 Nothing, fromMaybe 0 (Just 5))
  print (listToMaybe [7, 8], listToMaybe ([] :: [Int]))
  print (showHex 0 "", showHex 4096 "!")
"#;
    assert_hs_runs(
        "Adr0049I3Lists.hs",
        src,
        "[3,2,1]\n([2],[1,3])\n\"ff\"\n17\n[(2,'a'),(4,'a'),(3,'b'),(1,'c')]\n(0,5)\n(Just 7,Nothing)\n(\"0\",\"1000!\")\n",
    );
}

#[test]
fn adr0049_i3_lazy_text_builder_and_uarray() {
    let src = r#"module Main where
import qualified Data.Text as T
import qualified Data.Text.Lazy as TL
import qualified Data.Text.Lazy.Builder as B
import Data.Array.Unboxed (UArray, listArray, bounds, (!))

arr :: UArray Int Int
arr = listArray (0, 3) [10, 20, 30, 40]

main :: IO ()
main = do
  print (TL.toStrict (B.toLazyText (B.fromText (T.pack "ab") <> B.fromString "cd" <> B.singleton 'e')))
  print (arr ! 2, bounds arr)
"#;
    assert_hs_runs("Adr0049I3TextLazy.hs", src, "\"abcde\"\n(30,(0,3))\n");
}

#[test]
fn adr0049_i3_overloaded_strings_and_coerce() {
    let src = r#"{-# LANGUAGE OverloadedStrings #-}
module Main where
import Data.Text (Text)
import qualified Data.Text as T
import qualified Data.Text.Lazy as TL
import qualified Data.Text.Lazy.Builder as B
import GHC.Exts (Any)
import Unsafe.Coerce (unsafeCoerce)

greeting :: Text
greeting = "hello, " <> "world"

built :: B.Builder
built = "[" <> B.fromText greeting <> "]"

toAny :: Maybe Int -> Any
toAny = unsafeCoerce

fromAny :: Any -> Maybe Int
fromAny = unsafeCoerce

main :: IO ()
main = do
  print greeting
  print (T.length greeting, greeting == "hello, world", compare greeting "help")
  print (TL.toStrict (B.toLazyText built))
  print (fromAny (toAny (Just 7)))
  putStrLn (T.unpack "plain")
"#;
    assert_hs_runs(
        "Adr0049I3Overloaded.hs",
        src,
        "\"hello, world\"\n(12,True,LT)\n\"[hello, world]\"\nJust 7\nplain\n",
    );
}

#[test]
fn adr0049_a1_remaining_survey_programs() {
    let src = r#"module Main where
import Data.IORef (newIORef, readIORef)

newtype St a = St (Int -> (a, Int))

runSt :: St a -> Int -> (a, Int)
runSt (St f) s = f s

instance Functor St where
  fmap f (St g) = St (\s -> let (a, s') = g s in (f a, s'))

main :: IO ()
main = do
  print (fst (runSt (fmap (+ 1) (St (\s -> (s, s)))) 4))
  print (length [1, 2, 3 :: Int])
  r <- newIORef (1 :: Int)
  v <- readIORef r
  print v
"#;
    assert_hs_runs("Adr0049A1Survey.hs", src, "5\n3\n1\n");
}

#[test]
fn adr0049_a2_emet_parser_helpers_and_post_qualified() {
    let src = r#"module Main where
import Data.Char (isHexDigit)
import Data.Text qualified as T
import Numeric (readHex)

main :: IO ()
main = do
  print (T.singleton 'あ', T.concatMap (\c -> if c == 'a' then T.pack "AA" else T.singleton c) (T.pack "ab"))
  print (isHexDigit 'a', isHexDigit 'F', isHexDigit 'g')
  print (readHex "1f" :: [(Int, String)], readHex "7Z" :: [(Int, String)], readHex "xyz" :: [(Int, String)])
"#;
    assert_hs_runs(
        "Adr0049A2EmetHelpers.hs",
        src,
        "(\"\\12354\",\"AAb\")\n(True,True,False)\n([(31,\"\")],[(7,\"Z\")],[])\n",
    );
}

#[test]
fn adr0060_i1_haskell_module_reexport_parses() {
    let m_src = "module M (f, module N) where\nimport N\nf :: Int\nf = 1\n";
    mimoid_hs::lower::dump_cst(m_src).expect("module re-export should parse");
    let qualified_src =
        "module Data.Array (module Data.Ix, Arr) where\nimport Data.Ix\ndata Arr = Arr\n";
    mimoid_hs::lower::dump_cst(qualified_src).expect("qualified module re-export should parse");
}

#[test]
fn adr0060_i1_i2_haskell_module_reexport_runs() {
    let main_src = "module Main where\nimport M\nmain :: IO ()\nmain = print g\n";
    let m_src = "module M (f, module N) where\nimport N\nf :: Int\nf = 0\n";
    let n_src = "module N (g) where\ng :: Int\ng = 41 + 1\nsecret :: Int\nsecret = 99\n";
    let mods = compile_files(&[("Main.hs", main_src), ("M.hs", m_src), ("N.hs", n_src)])
        .expect("compile module re-export");
    assert_e2e_wasm_and_native(&mods, "42\n");

    let m_plain = "module M (f, g) where\nimport N\nf :: Int\nf = 0\n";
    let mods_plain = compile_files(&[("Main.hs", main_src), ("M.hs", m_plain), ("N.hs", n_src)])
        .expect("compile explicit export");
    assert_e2e_wasm_and_native(&mods_plain, "42\n");

    // Non-exported items of N must not be re-exported by M.
    let bad_main = "module Main where\nimport M\nmain :: IO ()\nmain = print secret\n";
    let err = compile_files(&[("Main.hs", bad_main), ("M.hs", m_src), ("N.hs", n_src)])
        .expect_err("secret should not be exported");
    assert!(
        err.contains("unknown function 'secret'"),
        "unexpected error: {err}"
    );
}

#[test]
fn adr0060_i2_haskell_module_reexport_alias_types_and_lib_symbols() {
    let main_src = concat!(
        "module Main where\n",
        "import M (Box(..), fromMaybe, g)\n",
        "main :: IO ()\n",
        "main = print (fromMaybe 0 (Just (unbox (Box g))))\n",
    );
    let m_src = concat!(
        "module M (module X, module D) where\n",
        "import N as X\n",
        "import Data.Maybe as D\n",
    );
    let n_src = concat!(
        "module N (Box(..), g) where\n",
        "data Box a = Box { unbox :: a }\n",
        "g :: Int\n",
        "g = 42\n",
    );
    let mods = compile_files(&[("Main.hs", main_src), ("M.hs", m_src), ("N.hs", n_src)])
        .expect("compile alias and lib module re-export");
    assert_e2e_wasm_and_native(&mods, "42\n");
}

#[test]
fn adr0068_i1_cpp_conditionals_macros_and_error() {
    let src = r#"{-# LANGUAGE CPP #-}
module Main where
#include "MachDeps.h"
#define ADD_ONE(x) ((x) + 1)
#if __GLASGOW_HASKELL__ >= 900 && defined(WORD_SIZE_IN_BITS)
#if MIN_VERSION_base(4,10,0)
ans :: Int
ans = ADD_ONE(40) + (if WORD_SIZE_IN_BITS == 64 then 1 else 0)
#else
#error unexpected base version
#endif
#else
#error unexpected ghc version
#endif

main :: IO ()
main = print ans
"#;
    assert_hs_runs("Adr0068Cpp.hs", src, "42\n");

    let bad =
        "{-# LANGUAGE CPP #-}\nmodule Main where\n#if 1\n#error boom\n#endif\nmain = return ()\n";
    let err = compile_err("Adr0068CppErr.hs", bad);
    assert!(err.contains("boom"), "expected #error message, got: {err}");
}

#[test]
fn adr0068_i2_block_comment_quote_and_unicode_space() {
    let src = concat!(
        "{- comment with \" unmatched quote\n",
        "   and \\\" escaped quote -}\n",
        "module Main where\n",
        "f :: Int -> Int -> Int\n",
        "f x y = x\u{00A0}+ y\n",
        "main :: IO ()\n",
        "main = print (f 40 2)\n",
    );
    assert_hs_runs("Adr0068Lex.hs", src, "42\n");
}

#[test]
fn adr0068_i3_empty_export_sublist_tuple_con_and_sections() {
    let m_src = "module M (Box(), mkBox, unBox) where\ndata Box a = Box a\nmkBox :: a -> Box a\nmkBox = Box\nunBox :: Box a -> a\nunBox (Box x) = x\n";
    let main_src = concat!(
        "module Main where\n",
        "import M (Box(), mkBox, unBox)\n",
        "main :: IO ()\n",
        "main = do\n",
        "  print (unBox (mkBox (10 :: Int)))\n",
        "  print (zipWith (,) [1 :: Int, 2] [3 :: Int, 4])\n",
        "  print ((1 :: Int, ) 2)\n",
        "  print ((, 2 :: Int) 1)\n",
        "  print ((1 :: Int, , 3 :: Int) 2)\n",
    );
    let mods = compile_files(&[("Main.hs", main_src), ("M.hs", m_src)])
        .expect("compile empty sublist and tuple sections");
    assert_e2e_wasm_and_native(&mods, "10\n[(1,3),(2,4)]\n(1,2)\n(1,2)\n(1,2,3)\n");
}

#[test]
fn adr0068_i3_i4_bang_patterns_strictness_and_infix_bang() {
    let src = r#"{-# LANGUAGE BangPatterns #-}
module Main where
import Control.Exception (catch, evaluate, SomeException)

strictF :: Int -> Int
strictF !x = 1

lazyF :: Int -> Int
lazyF x = 1

(!) :: [Int] -> Int -> Int
xs ! i = xs !! i

main :: IO ()
main = do
  r1 <- catch (evaluate (strictF (error "bang"))) (\(_ :: SomeException) -> pure 10)
  let r2 = lazyF (error "lazy")
  r3 <- catch (let !z = error "letbang" in pure (1 :: Int)) (\(_ :: SomeException) -> pure 20)
  let xs = [5, 6, 7 :: Int]
  print (r1, r2, r3)
  print (xs ! 1, xs!2)
"#;
    assert_hs_runs("Adr0068Bang.hs", src, "(10,1,20)\n(6,7)\n");
}

#[test]
fn adr0068_i3_record_wildcards_and_puns() {
    let src = r#"{-# LANGUAGE RecordWildCards, NamedFieldPuns #-}
module Main where

data R = R { a :: Int, b :: Int } deriving Show

mkR :: Int -> Int -> R
mkR a b = R {..}

mkRPun :: Int -> R
mkRPun a = R { a, b = 5 }

sumR :: R -> Int
sumR R {..} = a + b

sumRPun :: R -> Int
sumRPun R { a, b = x } = a + x

main :: IO ()
main = do
  let r1 = mkR 10 32
      r2 = mkRPun 7
  print (sumR r1, sumRPun r2, r2)
"#;
    assert_hs_runs("Adr0068RecWild.hs", src, "(42,12,R {a = 7, b = 5})\n");
}

#[test]
fn adr0068_i3_deriving_strategies_multiple_and_role_annotations() {
    let src = r#"{-# LANGUAGE DerivingStrategies, RoleAnnotations #-}
module Main where

data Box a = Box a
  deriving stock (Eq)
  deriving stock (Show)

type role Box representational

main :: IO ()
main = print (Box (42 :: Int) == Box 42, Box (1 :: Int))
"#;
    assert_hs_runs("Adr0068DerivingRole.hs", src, "(True,Box 1)\n");
}

#[test]
fn adr0069_i1_base_library_modules_compile() {
    let src = r#"module Main where
import Control.Applicative
import Data.Semigroup
import Data.Monoid
import Data.Functor
import Data.Functor.Identity
import Data.Foldable (Foldable, toList)
import Data.Traversable (Traversable, for)
import Data.Bifunctor
import Data.Either
import Data.Tuple
import Data.Function
import Data.Ord
import Data.Void
import Data.Proxy
import Data.Int
import Data.Ix
import Control.Arrow
import Control.Monad.Fail
import Control.Monad.IO.Class
import Data.Coerce
import System.IO
import System.IO.Unsafe
import Data.Kind
import GHC.Stack

newtype Age = Age Int deriving Show

mkAge :: HasCallStack => Int -> Age
mkAge = coerce

main :: IO ()
main = do
  let x :: Identity Int8
      x = Identity 3
      _ = Proxy :: Proxy Type
      _ = swap (1 :: Int, 2 :: Int)
      _ = bimap (+ 1) (+ 2) (Left 1 :: Either Int Int)
      _ = (absurd :: Void -> Int)
      _ = on (+) length "a" "bc"
      _ = Down (1 :: Int)
      _ = runIdentity x
      _ = mkAge 5
  liftIO (putStrLn (show (toList (Just (1 :: Int)))))
"#;
    check(&[("Main.hs", src)]).unwrap();
}

#[test]
fn adr0069_i2_floating_ix_char_bits_exception_and_unsafe_io() {
    let src = r#"{-# LANGUAGE OverloadedStrings #-}
module Main where
import Control.Exception (ErrorCall(..), SomeException, catch, toException, displayException)
import Data.Bits (unsafeShiftR, complement)
import Data.Char (isPrint, generalCategory, GeneralCategory(..))
import qualified Data.IntSet as IS
import qualified Data.Ix as Ix
import Data.List (intercalate, sortBy)
import Data.IORef (newIORef, atomicModifyIORef')
import qualified Data.Set as S
import qualified Data.Text as T
import qualified Data.Text.Lazy as TL
import Data.Word (byteSwap16)
import GHC.Exts (IsList(..))
import System.IO.Unsafe (unsafePerformIO)

main :: IO ()
main = do
  print (round (sqrt 2.0 * 1000.0) :: Int, 2.0 ** 3.0 :: Double, sin 0.0 :: Double)
  print (cos 0.0 :: Double, exp 0.0 :: Double, log 1.0 :: Double)
  print (realToFrac (3 :: Int) :: Double)
  print (Ix.range ((0 :: Int, 0 :: Int), (1, 1)))
  print (Ix.index ((0 :: Int, 0 :: Int), (1, 1)) (1, 0))
  print (isPrint 'a', isPrint '\n')
  print (generalCategory 'a' == LowercaseLetter, generalCategory ':' == OtherPunctuation)
  print (intercalate ("," :: String) ["a", "b", "c"], sortBy (\a b -> compare b a) [1 :: Int, 3, 2])
  print (unsafeShiftR (32 :: Int) 2, complement (0 :: Int), byteSwap16 0x1234)
  print (displayException (ErrorCall "boom"))
  r <- catch (do _ <- return (toException (ErrorCall "x")); error "x") (\(_ :: SomeException) -> pure (42 :: Int))
  print (r, unsafePerformIO (pure (42 :: Int)))
  ref <- newIORef (10 :: Int)
  old <- atomicModifyIORef' ref (\n -> (n + 5, n))
  print (old, unsafePerformIO (pure (1 :: Int)))
  print (S.toAscList (S.unions [S.singleton (2 :: Int), S.singleton 1]), IS.member 7 (IS.insert 7 IS.empty))
  print (T.isInfixOf "bc" "abcd", TL.unpack (TL.cons 'x' (TL.pack "yz")))
  print (toList (fromList [1 :: Int, 2, 3] :: [Int]) :: [Int])
"#;
    assert_hs_runs(
        "Adr0069Lib.hs",
        src,
        "(1414,8.0,0.0)\n(1.0,1.0,0.0)\n3.0\n[(0,0),(0,1),(1,0),(1,1)]\n2\n(True,False)\n(True,True)\n(\"a,b,c\",[3,2,1])\n(8,-1,13330)\n\"boom\"\n(42,42)\n(10,1)\n([1,2],True)\n(True,\"xyz\")\n[1,2,3]\n",
    );
}

#[test]
fn adr0069_i3_deriving_enum_and_bounded() {
    let src = r#"module Main where

data Color = Red | Green | Blue deriving (Eq, Show, Enum, Bounded)

main :: IO ()
main = do
  print ([minBound .. maxBound] :: [Color])
  print (map fromEnum [Red, Blue])
  print (toEnum 1 :: Color)
"#;
    assert_hs_runs("Adr0069Enum.hs", src, "[Red,Green,Blue]\n[0,2]\nGreen\n");

    assert_type_error(
        "module Main where\ndata Bad = Bad Int deriving Enum\nmain = return ()\n",
        "Enum",
    );
    assert_type_error(
        "module Main where\ndata Bad = Bad Int | Other deriving Bounded\nmain = return ()\n",
        "Bounded",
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

#[test]
fn adr0100_i1_a2_haskell_unicode_decimal_literal_roundtrip() {
    let src = r#"module Main where
import Data.Char (ord)

lit :: String -> String -> String -> Maybe (String, String)
lit [] _ inp = Just ("", inp)
lit _ _ [] = Nothing
lit (p:ps) msg (c:cs)
  | p == c = case lit ps msg cs of
      Just (matched, rest) -> Just (c : matched, rest)
      Nothing -> Nothing
  | otherwise = Nothing

isMultChar :: Char -> Bool
isMultChar '\969' = True
isMultChar _ = False

isMultStr :: String -> Bool
isMultStr "\969" = True
isMultStr _ = False

main :: IO ()
main = do
  print (ord '\969')
  print (map ord "\969")
  print (map ord "\1114111")
  print (map ord "\969\&1")
  print ('\969' == 'ω', "\969" == "ω")
  print (isMultChar 'ω', isMultChar 'x')
  print (isMultStr "ω", isMultStr "x")
  print (case lit "\969" "'\969'" "ω" of
    Just (m, r) -> map ord m == [969] && null r
    Nothing -> False)
  print (case lit "\969" "'\969'" "x" of
    Nothing -> True
    Just _ -> False)
"#;
    assert_hs_runs(
        "Adr0100UnicodeEscape.hs",
        src,
        "969\n[969]\n[1114111]\n[969,49]\n(True,True)\n(True,False)\n(True,False)\nTrue\nTrue\n",
    );
}

#[test]
fn adr0100_i2_haskell_invalid_unicode_escape_rejected() {
    let err_over = compile_source(
        Path::new("Adr0100OverMax.hs"),
        "module Main where\nmain :: IO ()\nmain = putStrLn \"\\1114112\"\n",
        true,
    )
    .unwrap_err();
    assert!(
        err_over.contains("invalid Unicode code point in Haskell escape"),
        "unexpected error: {err_over}"
    );

    let err_empty_char = compile_source(
        Path::new("Adr0100EmptyChar.hs"),
        "module Main where\nmain :: IO ()\nmain = print '\\&'\n",
        true,
    )
    .unwrap_err();
    assert!(
        err_empty_char.contains("invalid Haskell character literal"),
        "unexpected error: {err_empty_char}"
    );

    let err_char_pat = compile_source(
        Path::new("Adr0100CharPat.hs"),
        "module Main where\nf :: Char -> Bool\nf '\\&' = True\nf _ = False\nmain :: IO ()\nmain = print (f 'a')\n",
        true,
    )
    .unwrap_err();
    assert!(
        err_char_pat.contains("invalid Haskell character literal"),
        "unexpected error: {err_char_pat}"
    );

    let err_str_pat = compile_source(
        Path::new("Adr0100StrPat.hs"),
        "module Main where\nf :: String -> Bool\nf \"\\1114112\" = True\nf _ = False\nmain :: IO ()\nmain = print (f \"a\")\n",
        true,
    )
    .unwrap_err();
    assert!(
        err_str_pat.contains("invalid Unicode code point in Haskell escape"),
        "unexpected error: {err_str_pat}"
    );
}

#[test]
fn adr0101_i2_bytestring_builder_ten_thousand_chunks() {
    let src = r#"module Main where

import qualified Data.ByteString as B
import qualified Data.ByteString.Builder as BB
import qualified Data.ByteString.Lazy as BL
import qualified Data.ByteString.Unsafe as BU
import Data.List (foldl')

chunkAt :: Int -> BB.Builder
chunkAt i =
  case i `mod` 4 of
    0 -> BB.word8 (fromIntegral (0x10 + (i `mod` 16)))
    1 -> BB.word16BE 0x1234
    2 -> BB.word32BE 0x9ABCDEF0
    _ -> BB.byteString (B.pack [0xAA, 0xBB, 0xCC])

buildLeft :: Int -> BB.Builder
buildLeft n = foldl' (\acc i -> acc <> chunkAt i) mempty [0 .. n - 1]

buildRight :: Int -> Int -> BB.Builder
buildRight i n =
  if i >= n
    then mempty
    else chunkAt i <> buildRight (i + 1) n

summarize :: BL.ByteString -> (Int, Int, Int)
summarize lbs =
  let bs = BL.toStrict lbs
      len = B.length bs
      hd = if len == 0 then -1 else fromIntegral (BU.unsafeIndex bs 0)
      tl = if len == 0 then -1 else fromIntegral (BU.unsafeIndex bs (len - 1))
  in (len, hd, tl)

main :: IO ()
main = do
  let emptyBs = BL.toStrict (BB.toLazyByteString mempty)
      oneBs = BL.toStrict (BB.toLazyByteString (mempty <> BB.word8 0x5A <> mempty))
      w64Bs = BL.toStrict (BB.toLazyByteString (BB.word64BE 0x0102030405060708))
      leftSummary = summarize (BB.toLazyByteString (buildLeft 10001))
      rightSummary = summarize (BB.toLazyByteString (buildRight 0 10001))
  putStrLn (show (B.length emptyBs, B.length oneBs, B.unpack oneBs) ++ " " ++ show (B.unpack w64Bs) ++ " " ++ show leftSummary ++ " " ++ show rightSummary)
"#;
    let m = compile_source(Path::new("Main.hs"), src, true).expect("compile");
    // 10001 chunks: i = 0..10000:
    // i % 4 == 0: 2501 * 1 = 2501
    // i % 4 == 1: 2500 * 2 = 5000
    // i % 4 == 2: 2500 * 4 = 10000
    // i % 4 == 3: 2500 * 3 = 7500
    // total = 25001 bytes; first (i=0) = 0x10 = 16; last (i=10000, 10000%4=0, 10000%16=0) = 0x10 = 16.
    assert_e2e_wasm_and_native(
        &[m],
        "(0,1,[90]) [1,2,3,4,5,6,7,8] (25001,16,16) (25001,16,16)\n",
    );
}
