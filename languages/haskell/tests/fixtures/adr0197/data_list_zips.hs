module Main where
import Data.List

main :: IO ()
main = do
  print (zip4 "ab" [1 :: Int ..] [True, False, True] "xyz")
  print (zip5 "ab" [1 :: Int ..] [True, False, True] "xyz" [(), ()])
  print (zip6 "ab" [1 :: Int ..] [True, False, True] "xyz" [(), ()] "pqr")
  print (zip7 "ab" [1 :: Int ..] [True, False, True] "xyz" [(), ()] "pqr" [2.5 :: Double, 3])
  print (zipWith4 (\a b c d -> a + b * c - d) [1, 2] [3, 4] [5, 6] [7, 8 :: Int])
  print (zipWith5 (\a b c d e -> [a, b, c, d, e]) "a" "bB" "cC" "dD" "eE")
  print (zipWith6 (\a b c d e f -> [a, b, c, d, e, f]) "aA" "bB" "cC" "dD" "e" "fF")
  print (zipWith7 (\a b c d e f g -> [a, b, c, d, e, f, g]) "aA" "bB" "cC" "dD" "eE" "fF" "gG")
  print (zipWith4 (\_ _ _ _ -> ()) [] (undefined :: [Int]) (undefined :: [Int]) (undefined :: [Int]) :: [()])
  print (unzip4 [(1 :: Int, 'a', True, "x"), (2, 'b', False, "y")])
  print (unzip5 [(1 :: Int, 'a', True, "x", ()), (2, 'b', False, "y", ())])
  print (unzip6 [(1 :: Int, 'a', True, "x", (), 'p'), (2, 'b', False, "y", (), 'q')])
  print (unzip7 [(1 :: Int, 'a', True, "x", (), 'p', LT), (2, 'b', False, "y", (), 'q', GT)])
  let (as, _, _, _) = unzip4 [(n, (), (), ()) | n <- [1 :: Int ..]]
  print (take 3 as)
