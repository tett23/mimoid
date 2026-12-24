{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

import GHC.Exts
import GHC.ST (ST (..), runST)

data Arr a = Arr (Array# a)

fromL :: [a] -> Arr a
fromL xs = runST (ST (\s0 ->
  case length xs of
    I# n -> case newArray# n (error "unset") s0 of
      (# s1, m #) -> case fill m 0# xs s1 of
        s2 -> case unsafeFreezeArray# m s2 of
          (# s3, a #) -> (# s3, Arr a #)))

fill :: MutableArray# s a -> Int# -> [a] -> State# s -> State# s
fill _ _ [] s = s
fill m i (y : ys) s = fill m (i +# 1#) ys (writeArray# m i y s)

toL :: Arr a -> [a]
toL (Arr a) = go 0#
  where
    go i = if isTrue# (i >=# sizeofArray# a) then [] else case indexArray# a i of (# x #) -> x : go (i +# 1#)

-- Each copy is made before the source is overwritten, so it must keep the old elements.
copies :: [[Int]]
copies = runST (ST (\s0 ->
  case newArray# 5# 0 s0 of
    (# s1, m #) -> case fill m 0# [1, 2, 3, 4, 5] s1 of
      s2 -> case freezeArray# m 1# 3# s2 of
        (# s3, frozen #) -> case cloneArray# frozen 1# 2# of
          cloned -> case thawArray# frozen 0# 3# s3 of
            (# s4, thawed #) -> case newArray# 5# 9 s4 of
              (# s5, dst #) -> case copyArray# frozen 0# dst 2# 3# s5 of
                s6 -> case copyMutableArray# m 0# dst 0# 2# s6 of
                  s7 -> case fill m 0# [10, 20, 30, 40, 50] s7 of
                    s8 -> case writeArray# thawed 0# 77 s8 of
                      s9 -> case unsafeFreezeArray# thawed s9 of
                        (# s10, t #) -> case unsafeFreezeArray# dst s10 of
                          (# s11, d #) -> case unsafeFreezeArray# m s11 of
                            (# s12, src #) ->
                              (# s12, [toL (Arr frozen), toL (Arr cloned), toL (Arr t), toL (Arr d), toL (Arr src)] #)))

same :: Int -> (Bool, Bool)
same (I# n) = runST (ST (\s0 ->
  case newArray# n 'x' s0 of
    (# s1, a #) -> case newArray# n 'x' s1 of
      (# s2, b #) -> (# s2, (isTrue# (sameMutableArray# a a), isTrue# (sameMutableArray# a b)) #)))

-- A thawed array is the same array, so a write through it is visible.
sharing :: String
sharing = runST (ST (\s0 ->
  case newArray# 3# 'a' s0 of
    (# s1, m #) -> case unsafeFreezeArray# m s1 of
      (# s2, a #) -> case unsafeThawArray# a s2 of
        (# s3, m' #) -> case writeArray# m' 1# 'b' s3 of
          s4 -> case readArray# m 1# s4 of
            (# s5, c #) -> (# s5, [c] #)))

-- An element is taken when the array is read, not when the element is used.
early :: (Char, Char)
early = runST (ST (\s0 ->
  case newArray# 2# 'a' s0 of
    (# s1, m #) -> case readArray# m 0# s1 of
      (# s2, x #) -> case unsafeFreezeArray# m s2 of
        (# s3, a #) -> case indexArray# a 1# of
          (# y #) -> case writeArray# m 0# 'b' s3 of
            s4 -> case writeArray# m 1# 'c' s4 of
              s5 -> (# s5, (x, y) #)))

-- A copy from one array to another.
between :: Int# -> Int# -> Int# -> Arr Int
between from to n = case fromL [1, 2, 3, 4, 5] of
  Arr src -> runST (ST (\s0 ->
    case newArray# 5# 0 s0 of
      (# s1, dst #) -> case copyArray# src from dst to n s1 of
        s2 -> case unsafeFreezeArray# dst s2 of
          (# s3, a #) -> (# s3, Arr a #)))

-- A copy within one array of five elements.
shift :: Int# -> Int# -> Int# -> [Int]
shift from to n = runST (ST (\s0 ->
  case newArray# 5# 0 s0 of
    (# s1, m #) -> case fill m 0# [1, 2, 3, 4, 5] s1 of
      s2 -> case copyMutableArray# m from m to n s2 of
        s3 -> case unsafeFreezeArray# m s3 of
          (# s4, a #) -> (# s4, toL (Arr a) #)))

size :: Arr a -> Int
size (Arr a) = I# (sizeofArray# a)

main :: IO ()
main = do
  print (toL (fromL "hello"), size (fromL "hello"), size (fromL ([] :: [Int])))
  print copies
  print (same 3, same 0)
  putStrLn sharing
  print early
  print (take 1 (toL (fromL [1 :: Int, undefined])), size (fromL [undefined :: Int, undefined]))
  case fromL [undefined, 'k', undefined] of
    Arr a -> case cloneArray# a 1# 2# of
      c -> case indexArray# c 0# of (# x #) -> print (x, size (Arr c), size (Arr (cloneArray# a 3# 0#)))
  print [toL (between 0# 2# 3#), toL (between 2# 0# 3#), toL (between 1# 1# 0#)]
  print [shift 0# 1# 4#, shift 1# 0# 4#, shift 1# 3# 2#, shift 3# 1# 2#, shift 2# 2# 3#, shift 5# 0# 0#, shift 0# 5# 0#]
  print (missing (\a -> Arr (cloneArray# a 0# 3#)), missing (\a -> thawed a))
  where
    -- The copies do not evaluate the elements.
    missing f = case fromL [undefined, 'k', undefined] of
      Arr a -> case f a of Arr c -> case indexArray# c 1# of (# x #) -> x
    thawed a = runST (ST (\s -> case thawArray# a 0# 3# s of
      (# s1, m #) -> case freezeArray# m 0# 3# s1 of
        (# s2, c #) -> (# s2, Arr c #)))
