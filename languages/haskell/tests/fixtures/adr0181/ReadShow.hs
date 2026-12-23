module Main where

import GHC.Float

-- The numbers of a linear congruential generator (Knuth's MMIX).
random :: Int -> Int
random n = n * 6364136223846793005 + 1442695040888963407

doubles :: Int -> Int -> [Double]
doubles 0 _ = []
doubles n r = castWord64ToDouble (fromIntegral r) : doubles (n - 1) (random (random r))

floats :: Int -> Int -> [Float]
floats 0 _ = []
floats n r = castWord32ToFloat (fromIntegral (r `div` 4294967296)) : floats (n - 1) (random r)

main :: IO ()
main = do
  let ds = filter (not . isNaN) (doubles 1001 181)
      fs = filter (not . isNaN) (floats 1008 181)
  print (length ds, length fs)
  print [x | x <- ds, castDoubleToWord64 (read (show x)) /= castDoubleToWord64 x]
  print [x | x <- fs, castFloatToWord32 (read (show x)) /= castFloatToWord32 x]
