-- Every conversion with every length, width, precision and flag (ADR 0203, A2). The formats with
-- the same results share a line.
import Control.Exception
import Data.Int
import Data.List
import Data.Word
import Text.Printf

type Arg = String -> String

ints, doubles, strings :: [Arg]
ints =
  [ \f -> printf f (0 :: Int)
  , \f -> printf f (42 :: Int)
  , \f -> printf f (-1 :: Int)
  , \f -> printf f (minBound :: Int)
  , \f -> printf f (maxBound :: Int)
  , \f -> printf f (minBound :: Int8)
  , \f -> printf f (maxBound :: Word64)
  , \f -> printf f (2 ^ 70 :: Integer)
  ]
doubles =
  [ \f -> printf f (0 :: Double)
  , \f -> printf f (-0.0 :: Double)
  , \f -> printf f (2.675 :: Double)
  , \f -> printf f (-1.0e-3 :: Double)
  , \f -> printf f (123456789.125 :: Double)
  , \f -> printf f (1.0e22 :: Double)
  , \f -> printf f (1 / 0 :: Double)
  , \f -> printf f (0.1 :: Float)
  ]
strings = [\f -> printf f "", \f -> printf f "efgh", \f -> printf f 'z']

args :: Char -> [Arg]
args c
  | c `elem` "eEfFgG" = doubles
  | c `elem` "sc" = strings ++ take 2 ints
  | c == 'v' = take 4 ints ++ take 5 doubles ++ strings
  | otherwise = ints ++ take 1 doubles

result :: String -> Arg -> IO String
result f arg = do
  r <- try (evaluate (let s = arg f in length s `seq` s))
  return (either (\(ErrorCall m) -> "!" ++ takeWhile (/= '\n') m) id r)

table :: Char -> String -> IO ()
table c size = do
  rows <- mapM (\(f, l) -> fmap ((,) (f ++ size ++ l)) (mapM (result ("%" ++ f ++ size ++ l ++ [c])) (args c))) kinds
  putStrLn (concat ["%", size, [c]])
  mapM_ (put rows) (nub (map snd rows))
  where
    put rows r = putStrLn (concat ["  ", unwords ["%" ++ k | (k, r') <- rows, r' == r], ": ", intercalate "|" r])

-- The flags and the lengths.
kinds :: [(String, String)]
kinds = [(f, l) | f <- ["", "-", "0", "+", " ", "#", "+0", "-#"], l <- ["", "hh", "h", "l", "ll", "L"]]

main :: IO ()
main = sequence_ [table c size | c <- "csvdiuxXobeEfFgG", size <- ["", "1", "12", ".0", ".3", "12.5"]]
