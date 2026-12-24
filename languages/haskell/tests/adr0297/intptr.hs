module Main where

import Control.Exception
import Data.Ix
import Foreign

message :: Show a => a -> IO ()
message x = catch (evaluate (length (show x)) >> putStrLn "a value") (\(ErrorCall m) -> putStrLn m)

fails :: Show a => a -> IO ()
fails x = catch (evaluate (length (show x)) >> putStrLn "a value") (\e -> putStrLn (const "an exception" (e :: SomeException)))

main :: IO ()
main = do
  print (Just (IntPtr (-5)), WordPtr 5, [IntPtr 1, IntPtr (-1)])
  putStrLn (unwords [show (read "7" :: IntPtr), show (reads "IntPtr 7" :: [(IntPtr, String)]), show (read "-1" :: WordPtr), show (read " ( -3 ) " :: IntPtr)])
  putStrLn (unwords [show (minBound :: IntPtr), show (maxBound :: IntPtr), show (minBound :: WordPtr), show (maxBound :: WordPtr)])
  putStrLn (unwords [show (maxBound + 1 :: IntPtr), show (0 - 1 :: WordPtr), show (negate 3 * 4 :: IntPtr), show (abs (-3) :: IntPtr), show (signum 7 :: WordPtr)])
  putStrLn (unwords [show (quotRem (-7) 2 :: (IntPtr, IntPtr)), show (divMod (-7) 2 :: (IntPtr, IntPtr)), show (toInteger (maxBound :: WordPtr)), show (fromIntegral (WordPtr 9) :: Int)])
  putStrLn (unwords [show ([1 .. 4 :: IntPtr]), show ([1, 3 .. 7 :: WordPtr]), show (fromEnum (IntPtr 3)), show (toEnum 3 :: WordPtr), show (succ 1 :: IntPtr), show (pred 1 :: WordPtr)])
  putStrLn (unwords [show (toRational (IntPtr 3) == 3), show (compare (IntPtr (-1)) 0), show (IntPtr 2 == 2), show (max (WordPtr 1) 2)])
  putStrLn (unwords [show (shiftL 1 64 :: WordPtr), show (shiftR (-8) 1 :: IntPtr), show (12 .&. 10 :: IntPtr), show (12 .|. 3 :: WordPtr), show (xor 5 1 :: WordPtr), show (complement 0 :: IntPtr)])
  putStrLn (unwords [show (popCount (255 :: WordPtr)), show (testBit (4 :: IntPtr) 2), show (bit 5 :: IntPtr), show (rotateR 1 1 :: WordPtr), show (isSigned (0 :: IntPtr)), show (bitSizeMaybe (0 :: WordPtr))])
  print (finiteBitSize (0 :: IntPtr), countLeadingZeros (1 :: WordPtr), countTrailingZeros (8 :: IntPtr))
  putStrLn (unwords [show (range (1, 3 :: IntPtr)), show (index (2, 5 :: WordPtr) 4), show (inRange (2, 5 :: IntPtr) 6), show (rangeSize (5, 2 :: IntPtr))])
  print (sizeOf (0 :: IntPtr), alignment (0 :: WordPtr))
  n <- alloca (\p -> poke p (IntPtr (-9)) >> peek p)
  w <- alloca (\p -> poke p (WordPtr 9) >> peek p)
  putStrLn (unwords [show (n), show (w), show (ptrToIntPtr (intPtrToPtr 4096)), show (wordPtrToPtr 4096 == intPtrToPtr 4096)])
  message (index (2, 5 :: IntPtr) 9)
  message (index (2, 5 :: WordPtr) 9)
  message (succ (maxBound :: IntPtr))
  message (pred (0 :: WordPtr))
  fails (div minBound (-1) :: IntPtr)
  fails (shiftL 1 (-1) :: WordPtr)
