module Main where

nan, inf :: Double
nan = 0 / 0
inf = 1 / 0

newtype N = N Double deriving (Eq, Ord)
data T3 = A Double | B Double Int | C deriving (Eq, Ord)
data T4 = P Double | Q | R | S Double deriving (Eq, Ord)

ops :: Ord a => a -> a -> String
ops x y = concat [[t (x < y), t (x <= y), t (x > y), t (x >= y)], show (compare x y), " "]
  where t b = if b then '1' else '0'

pairs :: Ord a => [a] -> String
pairs xs = concat [ops x y | x <- xs, y <- xs]

main :: IO ()
main = do
  putStrLn (pairs (nan : [1, 2, -0.0, 0]))
  putStrLn (pairs [(a, b) | a <- [nan, 1, 2], b <- [nan, 1 :: Double]])
  putStrLn (pairs [(a, b, 'c') | a <- [nan, 1], b <- [nan, 1 :: Double]])
  putStrLn (pairs [[], [nan], [1], [nan, 1], [1, nan]])
  putStrLn (pairs [Nothing, Just nan, Just 1, Just 2])
  putStrLn (pairs [Left nan, Left 1, Right nan, Right 1])
  putStrLn (pairs [N nan, N 1, N 2])
  putStrLn (pairs [A nan, A 1, B nan 1, B 1 2, C])
  putStrLn (pairs [P nan, P 1, Q, R, S nan, S 1])
