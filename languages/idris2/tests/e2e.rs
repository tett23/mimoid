use mimoid_idris2::lower::compile_source;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

const LIB_ALG_IDR: &str = r#"module LibAlg
import Data.Vect
import Data.SortedMap
import Data.IOArray
import Data.Buffer
import Data.IORef

export
vdot : Vect n Int -> Vect n Int -> Int
vdot [] [] = 0
vdot (x :: xs) (y :: ys) = x * y + vdot xs ys

export
vmapSum : (a -> Int) -> Vect n a -> Int
vmapSum f [] = 0
vmapSum f (x :: xs) = f x + vmapSum f xs

partial
export
tak : Int -> Int -> Int -> Int
tak x y z = if y < x then tak (tak (x - 1) y z) (tak (y - 1) z x) (tak (z - 1) x y) else z

partial
export
ack : Int -> Int -> Int
ack m n = if m == 0 then n + 1
          else if n == 0 then ack (m - 1) 1
          else ack (m - 1) (ack m (n - 1))

partial
export
treeMapSum : Int -> Int
treeMapSum n = go 0 empty
  where
    go : Int -> SortedMap Int Int -> Int
    go i m = if i >= n then foldl (+) 0 m
             else go (i + 1) (insert ((i * 7) `mod` n) (i * i + 1) m)

partial
export
mutBench : Int -> IO Int
mutBench n = do
  arr <- newArray n
  buf <- newBuffer (n * 2)
  r <- newIORef 0
  let loop : Int -> IO Int
      loop i = if i >= n then readIORef r
               else do
                 _ <- writeArray arr i (i * 3)
                 v <- readArray arr i
                 let val : Int = case v of Just x => x; Nothing => 0
                 case buf of
                   Just b => setBits8 b i (cast ((val + 5) `mod` 251))
                   Nothing => pure ()
                 bval <- case buf of
                           Just b => getBits8 b i
                           Nothing => pure (the Bits8 0)
                 modifyIORef r (+ (val + cast {to=Int} (the Bits8 bval)))
                 loop (i + 1)
  loop 0

export
newtonSqrt : Double -> Int -> Double
newtonSqrt x 0 = x / 2.0
newtonSqrt x iters = go (x / 2.0) iters
  where
    go : Double -> Int -> Double
    go g k = if k <= 0 then g else go (0.5 * (g + x / g)) (k - 1)
"#;

const OFFICIAL_MAIN_IDR: &str = r#"module Main
import Data.Vect
import LibAlg

partial
main : IO ()
main = do
  let a : Vect 4 Int = [3, 5, 7, 9]
  let b : Vect 4 Int = [2, 4, 6, 8]
  putStrLn (show (vdot a b))
  putStrLn (show (vmapSum (\x => x * x) a))
  putStrLn (show (tak 12 6 3))
  putStrLn (show (ack 3 3))
  putStrLn (show (treeMapSum 40))
  mb <- mutBench 25
  putStrLn (show mb)
  let sr = newtonSqrt 2.0 8
  putStrLn (show (cast {to=Int} (sr * 1000000.0)))
"#;

const PARSER_IDR: &str = r#"module Main
import Text.Parser
import Data.List1
import Data.String

data Expr = Lit Int | Add Expr Expr | Mul Expr Expr

partial
eval : Expr -> Int
eval (Lit n) = n
eval (Add a b) = eval a + eval b
eval (Mul a b) = eval a * eval b

data Tok = TNum Int | TPlus | TMul | TLP | TRP

lexAll : List Char -> List Tok
lexAll [] = []
lexAll ('+' :: xs) = TPlus :: lexAll xs
lexAll ('*' :: xs) = TMul :: lexAll xs
lexAll ('(' :: xs) = TLP :: lexAll xs
lexAll (')' :: xs) = TRP :: lexAll xs
lexAll (c :: xs) =
  if isSpace c then lexAll xs
  else if isDigit c then goNum (ord c - ord '0') xs
  else lexAll xs
  where
    goNum : Int -> List Char -> List Tok
    goNum acc [] = [TNum acc]
    goNum acc (d :: ds) = if isDigit d then goNum (acc * 10 + (ord d - ord '0')) ds
                          else TNum acc :: lexAll (d :: ds)

partial
pNum : Grammar () Tok True Expr
pNum = terminal "num" (\case TNum n => Just (Lit n); _ => Nothing)

mutual
  partial
  pAtom : Grammar () Tok True Expr
  pAtom = pNum <|> (do
    _ <- terminal "(" (\case TLP => Just (); _ => Nothing)
    e <- pAdd
    _ <- terminal ")" (\case TRP => Just (); _ => Nothing)
    pure e)

  partial
  pMul : Grammar () Tok True Expr
  pMul = do
    l <- pAtom
    rest <- many (do _ <- terminal "*" (\case TMul => Just (); _ => Nothing); pAtom)
    pure (foldl Mul l rest)

  partial
  pAdd : Grammar () Tok True Expr
  pAdd = do
    l <- pMul
    rest <- many (do _ <- terminal "+" (\case TPlus => Just (); _ => Nothing); pMul)
    pure (foldl Add l rest)

partial
main : IO ()
main = do
  let toks = lexAll (unpack "(2 + 3) * (4 + 5 * 6) + 100")
  case parse pAdd (map (\t => MkBounded t False (MkBounds 0 0 0 0)) toks) of
    Right (res, []) => putStrLn (show (eval res))
    _ => putStrLn "ERR"
"#;

#[test]
fn idris2_rejects_invalid_syntax() {
    let err = compile_source(Path::new("Bad.idr"), "module Bad\nfoo = = =", true)
        .expect_err("must reject invalid Idris2 syntax");
    assert!(err.contains("syntax error"), "unexpected err: {err}");
}

#[test]
fn idris2_official_multi_e2e() {
    let main_m = compile_source(Path::new("OfficialMain.idr"), OFFICIAL_MAIN_IDR, true)
        .expect("compile OfficialMain");
    let lib_m =
        compile_source(Path::new("LibAlg.idr"), LIB_ALG_IDR, false).expect("compile LibAlg");
    assert_e2e_wasm_and_native(&[main_m, lib_m], "140\n164\n4\n61\n20580\n1925\n1414213\n");
}

#[test]
fn idris2_parser_e2e() {
    let m =
        compile_source(Path::new("ParserIdr.idr"), PARSER_IDR, true).expect("compile ParserIdr");
    assert_e2e_wasm_and_native(&[m], "270\n");
}

#[test]
fn adr0024_i7_idris2_probe_bits_str_math_e2e() {
    let src = r#"module IdrExt
import Data.Bits
main : IO ()
main = do
  let b = (shiftL 3 4) .|. (xor 15 6)
  let s = cast {to=Int} (sqrt 64.0)
  let l = length "mimoid"
  putStr (show b ++ " " ++ show s ++ " ")
  printLn l
"#;
    let m = compile_source(Path::new("IdrExt.idr"), src, true).expect("compile IdrExt");
    assert_e2e_wasm_and_native(&[m], "57 8 6\n");
}
