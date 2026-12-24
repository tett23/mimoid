{-# LANGUAGE MagicHash #-}
module Main where

import qualified Data.Array as A
import Data.Array (Array, Ix)
import qualified Data.Ix as I
import GHC.Arr (STArray (..))
import qualified GHC.Arr as G
import GHC.ST (ST)
import qualified GHC.Ix as X

-- The public names of Data.Ix, Data.Array, GHC.Ix and GHC.Arr, with their types in GHC.
class (Ix i, Eq e) => Names i e where
  dataIx :: i -> e -> ((i, i) -> [i], (i, i) -> i -> Int, (i, i) -> i -> Bool, (i, i) -> Int)
  dataIx _ _ = (I.range, I.index, I.inRange, I.rangeSize)
  ghcIx :: Show i => i -> e -> ((i, i) -> i -> Int, (i, i) -> Int, (i, i) -> i -> String -> e)
  ghcIx _ _ = (X.unsafeIndex, X.unsafeRangeSize, X.indexError)
  make :: i -> e -> ((i, i) -> [(i, e)] -> Array i e, (i, i) -> [e] -> Array i e, (e -> Int -> e) -> e -> (i, i) -> [(i, Int)] -> Array i e)
  make _ _ = (A.array, A.listArray, A.accumArray)
  look :: i -> e -> (Array i e -> i -> e, Array i e -> (i, i), Array i e -> [i], Array i e -> [e], Array i e -> [(i, e)])
  look _ _ = ((A.!), A.bounds, A.indices, A.elems, A.assocs)
  change :: i -> e -> (Array i e -> [(i, e)] -> Array i e, (e -> Int -> e) -> Array i e -> [(i, Int)] -> Array i e, (i, i) -> (i -> Int) -> Array Int e -> Array i e)
  change _ _ = ((A.//), A.accum, A.ixmap)
  folds :: i -> e -> ((e -> Int -> Int) -> Int -> Array i e -> Int, (e -> Int -> Int) -> Int -> Array i e -> Int, (Int -> e -> Int) -> Int -> Array i e -> Int, (Int -> e -> Int) -> Int -> Array i e -> Int, (e -> e -> e) -> Array i e -> e, (e -> e -> e) -> Array i e -> e)
  folds _ _ = (G.foldrElems, G.foldrElems', G.foldlElems, G.foldlElems', G.foldr1Elems, G.foldl1Elems)
  unsafes :: i -> e -> ((i, i) -> [(Int, e)] -> Array i e, Array i e -> Int -> e, Array i e -> [(Int, e)] -> Array i e, (e -> Int -> e) -> e -> (i, i) -> [(Int, Int)] -> Array i e, (e -> Int -> e) -> Array i e -> [(Int, Int)] -> Array i e)
  unsafes _ _ = (G.unsafeArray, G.unsafeAt, G.unsafeReplace, G.unsafeAccumArray, G.unsafeAccum)
  others :: Ord e => i -> e -> ((i, i) -> Int, (i, i) -> Int -> i -> Int, (i, i) -> Int -> i -> Int, Array i e -> Int, (e -> Int) -> Array i e -> Array i Int, Array i e -> Array i e -> Bool, Array i e -> Array i e -> Ordering)
  others _ _ = (G.safeRangeSize, G.safeIndex, G.lessSafeIndex, G.numElements, G.amap, G.eqArray, G.cmpArray)
  st :: i -> e -> s -> ((i, i) -> e -> ST s (STArray s i e), STArray s i e -> (i, i), STArray s i e -> i -> ST s e, STArray s i e -> i -> e -> ST s (), STArray s i e -> Int)
  st _ _ _ = (G.newSTArray, G.boundsSTArray, G.readSTArray, G.writeSTArray, G.numElementsSTArray)
  st' :: i -> e -> s -> (STArray s i e -> ST s (Array i e), Array i e -> ST s (STArray s i e), STArray s i e -> ST s (Array i e), Array i e -> ST s (STArray s i e), STArray s i e -> Int -> ST s e, STArray s i e -> Int -> e -> ST s ())
  st' _ _ _ = (G.freezeSTArray, G.thawSTArray, G.unsafeFreezeSTArray, G.unsafeThawSTArray, G.unsafeReadSTArray, G.unsafeWriteSTArray)

instance Names Int Char

rest :: (Int, Int -> Int -> Int, Array Int Char -> Array Int Char -> Ordering)
rest = (G.negRange, G.badSafeIndex, G.cmpIntArray)

main :: IO ()
main = case (dataIx i c, make i c, look i c, rest) of
  ((_, _, _, size), (_, list, _), (at, _, _, _, _), (_, _, cmp)) ->
    print (size (1, 3), list (1, 3) "abc" `at` 2, cmp (list (0, 1) "ab") (list (0, 1) "aa"))
  where
    i = 0 :: Int
    c = 'c'
