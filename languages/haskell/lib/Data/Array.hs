-- Immutable boxed arrays indexed by Int (ADR 0135).
module Data.Array
  ( Ix (range, index, inRange, rangeSize)
  , Array
  , listArray
  , bounds
  , (!)
  , elems
  ) where

import Data.Ix (Ix (..))

data Arr e

prim'arrayNew :: Int -> e -> IO (Arr e)
prim'arraySet :: Arr e -> Int -> e -> IO ()
prim'arrayGet :: Arr e -> Int -> e
prim'runIO :: IO a -> a

data Array i e = Array Int Int (Arr e)

listArray :: (Int, Int) -> [e] -> Array Int e
listArray (lo, hi) xs =
  let n = if hi < lo then 0 else hi - lo + 1
      els = take n xs
  in if length els < n
       then error "Data.Array.listArray: list too short"
       else Array lo hi (prim'runIO (newFilled n els))

newFilled :: Int -> [e] -> IO (Arr e)
newFilled n els = case els of
  [] -> prim'arrayNew 0 (error "Data.Array: empty array")
  (x:_) -> prim'arrayNew n x >>= \a -> fill a 0 els >> return a
  where
    fill _ _ [] = return ()
    fill a i (y:ys) = prim'seq y (prim'arraySet a i y) >> fill a (i + 1) ys

bounds :: Array Int e -> (Int, Int)
bounds (Array lo hi _) = (lo, hi)

(!) :: Array Int e -> Int -> e
(!) (Array lo hi a) i =
  if i < lo || i > hi
    then error "Data.Array.!: index out of range"
    else prim'arrayGet a (i - lo)

elems :: Array Int e -> [e]
elems arr@(Array lo hi _) =
  if hi < lo
    then []
    else [arr ! i | i <- [lo .. hi]]

infixl 9 !
