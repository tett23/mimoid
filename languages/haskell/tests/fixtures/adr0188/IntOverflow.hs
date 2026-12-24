module Main where
import Control.Exception
import Data.Int
import Data.Ratio

edges :: [Int]
edges = [maxBound, maxBound - 1, minBound + 1, minBound + 2, 2 ^ (62 :: Int) + 5, negate (2 ^ (62 :: Int)) - 5, 3, -7, 1]

fractions :: [Ratio Int]
fractions = [n % d | n <- edges, d <- [maxBound, maxBound - 2, 2 ^ (62 :: Int) + 3, 6, 1]]

small :: [Ratio Int8]
small = [n % d | n <- [127, -127, 100, -3], d <- [127, 126, 65, 2, 1]]

guarded :: Show a => a -> IO String
guarded x = do
  r <- try (evaluate (length (show x)))
  case r of
    Left e -> return (takeWhile (/= '\n') (show (e :: SomeException)))
    Right _ -> return (show x)

table :: Integral a => (Ratio a -> String) -> [Ratio a] -> IO ()
table one xs = mapM_ (\x -> guarded' (one x)) xs
  where guarded' s = do { r <- try (evaluate (length s)); putStrLn (case r of { Left e -> show (e :: SomeException); Right _ -> s }) }

unary :: (Show a, Integral a) => Ratio a -> String
unary x = show ([round x, ceiling x, floor x, truncate x :: Int], [x, recip x, signum x])

binary :: (Show a, Integral a) => [Ratio a] -> IO ()
binary xs = sequence_
  [ do ss <- sequence [guarded (x + y), guarded (x - y), guarded (x * y), guarded (x / y)]
       putStrLn (unwords ss ++ " " ++ show (compare x y, [x < y, x <= y, x > y, x >= y, x == y]))
  | x <- xs, y <- xs, not (meetsMinBound x y) ]

-- Whether an operation gives minBound to gcd, which mimoid does not match (ADR 0175).
meetsMinBound :: Integral a => Ratio a -> Ratio a -> Bool
meetsMinBound x y =
  let (a, b) = (numerator x, denominator x)
      (c, d) = (numerator y, denominator y)
      isMin n = n < 0 && negate n == n
  in any isMin [a * d + c * b, a * d - c * b, a * c, a * d, b * d, b * c]

main :: IO ()
main = do
  table unary fractions
  table unary small
  binary (take 14 fractions)
  binary small
