{-# LANGUAGE BangPatterns, MagicHash, UnboxedTuples #-}
module Main where

import Control.Exception
import Control.Monad.ST
import Control.Monad.ST.Unsafe
import Data.STRef
import GHC.Exts
import qualified GHC.ST as G
import GHC.IO (IO (..))

u :: a
u = error "forced"

one :: a -> (# a #)
one x = (# x #)
{-# NOINLINE one #-}

apply :: (a -> b) -> a -> State# s -> (# State# s, b #)
apply f x s = (# s, f x #)
{-# NOINLINE apply #-}

viaClosure :: (State# RealWorld -> (# State# RealWorld, a #)) -> Int
viaClosure f = case f realWorld# of (# _, _ #) -> 1
{-# NOINLINE viaClosure #-}

pick :: Bool -> a -> a -> (# a #)
pick b x y = if b then (# x #) else case one y of r -> r

guarded :: a -> Int
guarded x
  | (# _ #) <- one x = 1
  | otherwise = 2

argument :: (# a #) -> Int
argument (# _ #) = 1
{-# NOINLINE argument #-}

listed :: a -> Int
listed x = case newArray# 2# x realWorld# of
  (# s, m #) -> case unsafeFreezeArray# m s of
    (# _, a #) -> length [e | I# i <- [0, 1], let !(# e #) = indexArray# a i]

nested :: State# s -> a -> (# State# s, (# a #) #)
nested s x = (# s, (# x #) #)

-- The action runs even when its result is not used.
order :: Int
order = runST (do
  r <- newSTRef 0
  _ <- fmap (const u) (modifySTRef r (+ 1))
  _ <- writeSTRef r 5 >> pure (u :: Int)
  modifySTRef r (* 2)
  readSTRef r)

-- A read gives the element of its own time.
early :: (Char, Char)
early = case newArray# 1# 'a' realWorld# of
  (# s1, m #) -> case readArray# m 0# s1 of
    (# s2, x #) -> case writeArray# m 0# 'b' s2 of
      s3 -> case readArray# m 0# s3 of (# _, y #) -> (y, x)

-- One evaluation of the element, however often it is used.
shared :: Int -> Int
shared n = case apply (\k -> product [1 .. k]) n realWorld# of (# _, x #) -> x + x

forced :: a -> String -> IO ()
forced x ok = do
  r <- try (evaluate x)
  putStrLn (case r of
    Left (ErrorCall m) -> m
    Right _ -> ok)

main :: IO ()
main = do
  forced (case one u of (# _ #) -> ()) "1"
  forced (case one (u :: Int) of (# x #) -> x) "2"
  forced (case one (u :: Int) of (# !x #) -> ()) "3"
  forced (case one (u :: (Int, Int)) of (# (_, _) #) -> ()) "4"
  forced (case apply u 'a' realWorld# of (# _, _ #) -> ()) "5"
  forced (viaClosure (apply u 'a')) "6"
  forced (viaClosure (\s -> (# s, u #))) "7"
  forced (case pick True u 'a' of (# _ #) -> ()) "8"
  forced (case pick False 'a' u of (# _ #) -> ()) "9"
  forced (case nested realWorld# u of (# _, (# _ #) #) -> ()) "10"
  forced (let !(# x #) = one u in ()) "11"
  forced (runST (pure u >>= \_ -> pure ())) "12"
  forced (runST (fmap u (pure ())) :: Int) "13"
  forced (runST (fmap (u :: () -> Int) (pure ()) >> pure ())) "14"
  forced (runST (newSTRef u >>= readSTRef >>= \_ -> pure ())) "15"
  forced (runST (G.ST (\_ -> error "forced")) :: Int) "16"
  forced (runST (G.ST (\_ -> error "forced") >> pure ())) "17"
  IO (\s -> (# s, u #)) >>= \_ -> putStrLn "18"
  x <- IO (\s -> (# s, u :: Int #))
  forced x "19"
  forced (case newArray# 1# u realWorld# of
    (# s, m #) -> case readArray# m 0# s of (# _, _ #) -> ()) "20"
  forced (case newArray# 1# u realWorld# of
    (# s, m #) -> case unsafeFreezeArray# m s of
      (# _, a #) -> case indexArray# a 0# of (# _ #) -> ()) "21"
  forced (let r = one (u :: Int) in case r of (# _ #) -> ()) "22"
  forced (let { !(# x #) = one u; f n = if n == 0 then () else f (n - 1 :: Int) } in f 3) "23"
  forced (let { !(# x #) = one u; f n = if n == 0 then x else f (n - 1 :: Int) } in f 3 :: Int) "24"
  forced (guarded u == 1) "25"
  forced (argument (# u #) + argument (one u) == 2) "26"
  forced (listed u == 2) "27"
  print early
  r <- unsafeSTToIO (newSTRef 'a')
  _ <- unsafeSTToIO (writeSTRef r 'b' >> pure u)
  unsafeSTToIO (readSTRef r) >>= print
  print (order, shared 5)
