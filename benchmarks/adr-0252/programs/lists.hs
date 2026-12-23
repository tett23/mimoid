module Main where
import Data.List (foldl', sort, group, nub)
-- lazy pipelines over lists
primes :: [Int]
primes = sieve [2 ..] where sieve (p : xs) = p : sieve [x | x <- xs, x `mod` p /= 0]
again :: [a] -> [a]
again xs = let ys = xs ++ ys in ys
main :: IO ()
main = do
  print (sum (takeWhile (< 100000) (map (* 3) [0 ..])))
  print (foldl' (+) 0 (zipWith (*) (take 50000 [1 ..]) (again [1, 2, 3])))
  print (last (take 100000 (iterate (\x -> (x * 5 + 1) `mod` 1009) 1)))
  print (primes !! 400)
  print (length (group (sort [(i * 7919) `mod` 1009 | i <- [1 .. 6000 :: Int]])))
  print (sum (nub [(i * i) `mod` 503 | i <- [1 .. 4000 :: Int]]))
