module Main where
import Data.List

-- Equal by the first part, to see which element stays.
near :: (Int, Char) -> (Int, Char) -> Bool
near a b = fst a == fst b

byFst :: (Int, Char) -> (Int, Char) -> Ordering
byFst a b = compare (fst a) (fst b)

count :: List a -> Int
count = length

main :: IO ()
main = do
  print ("abc" !? 0, "abc" !? 2, "abc" !? 3, "abc" !? (-1), [1 :: Int ..] !? 100)
  print ([3, 1, 2, 1, 3] \\ [1, 3 :: Int], [1, 4] == [1, 3, 4] \\ [3 :: Int])
  print (count "four")
  print (delete 2 [1, 2, 3, 2 :: Int], delete 9 [1 :: Int], take 3 (delete 2 [1 :: Int ..]))
  print (deleteBy (\a b -> a < b) 2 [1, 2, 3, 4 :: Int])
  print (deleteBy near (1, 'z') [(2, 'a'), (1, 'b'), (1, 'c')])
  print (deleteFirstsBy near [(1, 'a'), (2, 'b'), (1, 'c')] [(1, 'x'), (3, 'y')])
  print (elemIndices 'a' "banana", findIndex (> 'b') "abcd", findIndex (> 'z') "abcd")
  print (findIndices even [1, 2, 3, 4 :: Int], take 2 (findIndices even [1 :: Int ..]))
  print (foldl1' (-) [10, 2, 3 :: Int])
  print (genericLength "abc" :: Integer, genericLength [1, 2 :: Int] :: Double)
  print (genericTake (2 :: Integer) "abc", genericTake (-1 :: Int) "abc", genericTake (0 :: Int) (undefined :: String))
  print (genericDrop (2 :: Integer) "abc", genericDrop (5 :: Int) "abc", genericDrop (-1 :: Int) "abc")
  print (genericSplitAt (1 :: Integer) "abc", genericSplitAt (0 :: Int) "abc", genericSplitAt (9 :: Int) "abc")
  print (genericIndex "abc" (2 :: Integer), genericIndex [0 :: Int ..] (1000 :: Integer))
  print (genericReplicate (3 :: Integer) 'x')
  print (insert 3 [1, 2, 4, 3 :: Int], insert 9 [1 :: Int], insert 0 [], take 3 (insert 2 [1 :: Int ..]))
  print (insertBy byFst (2, 'n') [(1, 'a'), (2, 'b'), (3, 'c')])
  print (intersect [1, 2, 2, 3, 4] [2, 4, 6 :: Int], intersect [] [undefined :: Int], intersect [undefined :: Int] [])
  print (intersectBy near [(1, 'a'), (2, 'b'), (1, 'c')] [(1, 'x')])
  print (isSubsequenceOf "ace" "abcde", isSubsequenceOf "aec" "abcde", isSubsequenceOf "" "", isSubsequenceOf [2, 9] [1 :: Int ..])
  print (mapAccumL (\s x -> (s + x, s * x)) 0 [1, 2, 3 :: Int], mapAccumR (\s x -> (s + x, s * x)) 0 [1, 2, 3 :: Int])
  print (take 3 (snd (mapAccumL (\s x -> (s + x, s)) 0 [1 :: Int ..])))
  print (mapAccumR (\s x -> (x : s, length s)) "" (Just 'q'))
  print (maximumBy byFst [(1, 'a'), (2, 'b'), (2, 'c')], minimumBy byFst [(2, 'a'), (1, 'b'), (1, 'c')])
  print (maximumBy compare (Just 'm'), minimumBy (flip compare) [3, 5, 4 :: Int])
  print (nubBy near [(1, 'a'), (2, 'b'), (1, 'c')], nubBy (\a b -> a < b) [3, 2, 4, 1 :: Int])
  print (nub [3, 1, 3, 2, 1 :: Int], take 2 (nub (cycle [1, 2 :: Int])))
  print (singleton 'a')
  print (union [1, 1, 2] [2, 3, 3 :: Int], unionBy near [(1, 'a')] [(1, 'b'), (2, 'c'), (2, 'd')])
  print (take 3 (union [1 :: Int ..] [0]))
  print (unsnoc "abc", unsnoc "", fmap (take 2 . fst) (unsnoc [1 :: Int ..]))
