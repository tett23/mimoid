module Main where

import Control.Exception
import Data.Ix
import Foreign
import Foreign.C.Types

message :: Show a => a -> IO ()
message x = catch (evaluate (length (show x)) >> putStrLn "a value") (\(ErrorCall m) -> putStrLn m)

ends :: (Show a, Bounded a, Ix a, Num a) => a -> IO ()
ends z =
  putStrLn (unwords [show (range (1, 3 `asTypeOf` z)), show (range (3, 1 `asTypeOf` z)), show (index (minBound, maxBound) (minBound `asTypeOf` z)), show (inRange (2, 4) (5 `asTypeOf` z)), show (rangeSize (2, 2 `asTypeOf` z))])

main :: IO ()
main = do
  ends (0 :: CBool) >> ends (0 :: CChar) >> ends (0 :: CSChar) >> ends (0 :: CUChar)
  ends (0 :: CShort) >> ends (0 :: CUShort) >> ends (0 :: CInt) >> ends (0 :: CUInt)
  ends (0 :: CLong) >> ends (0 :: CULong) >> ends (0 :: CLLong) >> ends (0 :: CULLong)
  ends (0 :: CSize) >> ends (0 :: CPtrdiff) >> ends (0 :: CWchar)
  ends (0 :: CIntPtr) >> ends (0 :: CUIntPtr)
  print (rangeSize (minBound, maxBound :: CUChar), index (-128, 127 :: CChar) 127)
  message (index (1, 4 :: CInt) 5)
  message (succ (maxBound :: CInt))
  message (toEnum 300 :: CUChar)
  putStrLn (unwords [show ([1, 1.5 .. 3 :: CFloat]), show ([1.5 .. 3 :: CDouble]), show ([3, 2 .. 0.4 :: CDouble]), show (take 3 [0.5 :: CFloat ..])])
  putStrLn (unwords [show (fromEnum (-2.7 :: CDouble)), show (toEnum 4 :: CFloat), show (succ 1.5 :: CDouble), show (pred 1.5 :: CFloat), show (take 2 [1, 3 :: CDouble ..])])
