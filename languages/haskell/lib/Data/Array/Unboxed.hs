-- Immutable arrays indexed by Int (ADR 0049), made with the arrays of the intermediate
-- representation. The elements are forced when the array is made.
module Data.Array.Unboxed
  ( Ix (range, index, inRange, rangeSize)
  , UArray
  , listArray
  , bounds
  , (!)
  , Array
  ) where

import Data.Array (Array)
import Data.Ix (Ix (..))

data Arr e

prim'arrayNew :: Int -> e -> IO (Arr e)
prim'arraySet :: Arr e -> Int -> e -> IO ()
prim'arrayGet :: Arr e -> Int -> e
prim'runIO :: IO a -> a

-- The bounds (inclusive) and the elements.
data UArray i e = UArray Int Int (Arr e)

listArray :: (Int, Int) -> [e] -> UArray Int e
listArray (lo, hi) xs =
  let n = if hi < lo then 0 else hi - lo + 1
      els = take n xs
  in if length els < n
       then error "Data.Array.Unboxed.listArray: list too short"
       else UArray lo hi (prim'runIO (newFilled n els))

newFilled :: Int -> [e] -> IO (Arr e)
newFilled n els = case els of
  [] -> prim'arrayNew 0 (error "Data.Array.Unboxed: empty array")
  (x:_) -> prim'arrayNew n x >>= \a -> fill a 0 els >> return a
  where
    fill _ _ [] = return ()
    fill a i (y:ys) = prim'seq y (prim'arraySet a i y) >> fill a (i + 1) ys

bounds :: UArray Int e -> (Int, Int)
bounds (UArray lo hi _) = (lo, hi)

(!) :: UArray Int e -> Int -> e
(!) (UArray lo hi a) i =
  if i < lo || i > hi
    then error "Data.Array.Unboxed.!: index out of range"
    else prim'arrayGet a (i - lo)

infixl 9 !
