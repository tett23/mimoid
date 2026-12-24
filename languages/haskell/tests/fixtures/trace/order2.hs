module Main where
import Debug.Trace
import System.IO.Unsafe
g2 :: (Int -> Int) -> Int
g2 g = g 2 + g 2
{-# NOINLINE g2 #-}
t2 :: Int -> Int
t2 n = trace "twice" 1 + trace "twice" 1 + n
s :: Int -> Int
s x = trace "s" x
rep :: (Int -> Int) -> Int -> Int
rep g 0 = 0
rep g n = g 1 + rep g (n - 1)
io :: IO Int -> Int
io m = unsafePerformIO m + unsafePerformIO m
data R = R { fld :: Int -> Int }
r2 :: R -> Int
r2 r = fld r 3 * fld r 3
b :: Int -> Bool
b n = trace "b" (n > 0)
main :: IO ()
main = do
  print (g2 (\x -> trace ("g" ++ show x) x))
  print (g2 s)
  print (t2 1)
  print (rep s 3)
  print (io (traceIO "io" >> return 1))
  print (r2 (R (\x -> trace "fld" x)))
  print (b 1 && b 1, b 0 || b 0)
  print (sum [s 1, s 1])
  print (let q = s in q 1 + q 1)
