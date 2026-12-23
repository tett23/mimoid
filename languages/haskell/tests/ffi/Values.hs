{-# LANGUAGE CApiFFI #-}
-- I1: a value that goes to C and back is the same value.
module Main where

import Data.Int
import Data.Word
import Foreign.C.Types
import Foreign.Marshal.Alloc (alloca)
import Foreign.Ptr
import Foreign.Storable (poke)

newtype Handle = Handle CInt deriving (Eq, Show)

foreign import ccall unsafe "same_i8" sameI8 :: Int8 -> Int8
foreign import ccall unsafe "same_i16" sameI16 :: Int16 -> Int16
foreign import ccall unsafe "same_i32" sameI32 :: Int32 -> Int32
foreign import ccall unsafe "same_i64" sameI64 :: Int64 -> Int64
foreign import ccall unsafe "same_u8" sameU8 :: Word8 -> Word8
foreign import ccall unsafe "same_u16" sameU16 :: Word16 -> Word16
foreign import ccall unsafe "same_u32" sameU32 :: Word32 -> Word32
foreign import ccall unsafe "same_u64" sameU64 :: Word64 -> Word64
foreign import capi "ffi.h same_char" sameChar :: CChar -> CChar
foreign import capi "ffi.h same_int" sameInt :: CInt -> CInt
foreign import capi "ffi.h same_uint" sameUInt :: CUInt -> CUInt
foreign import capi "ffi.h same_long" sameLong :: CLong -> CLong
foreign import capi "ffi.h same_ullong" sameULLong :: CULLong -> CULLong
foreign import capi "ffi.h same_size" sameSize :: CSize -> CSize
foreign import capi "ffi.h same_uintptr" sameUIntPtr :: CUIntPtr -> CUIntPtr
foreign import ccall "same_int" sameHandle :: Handle -> IO Handle
foreign import ccall "same_double" sameDouble :: CDouble -> CDouble
foreign import ccall "same_float" sameFloat :: CFloat -> CFloat
foreign import ccall "same_ptr" samePtr :: Ptr a -> IO (Ptr a)
foreign import ccall "same_ptr" sameFunPtr :: FunPtr a -> IO (FunPtr a)
foreign import capi "ffi.h double_bits" doubleBits :: CDouble -> Word64
foreign import ccall "float_bits" floatBits :: CFloat -> Word32
foreign import capi "ffi.h TWICE" twice :: CInt -> CInt
foreign import capi "ffi.h value ANSWER" answer :: CInt
foreign import ccall "zero_args" zeroArgs :: CInt
foreign import ccall "nine_args"
  nineArgs :: Int8 -> Word8 -> Int16 -> Int32 -> Int64 -> Float -> Double -> Ptr CInt -> CBool -> IO Double

seeds :: [Word64]
seeds = take 1000 (iterate (\x -> x * 6364136223846793005 + 1442695040888963407) 20260101)

trip :: (Eq a, Num a, Bounded a) => String -> (a -> a) -> IO ()
trip name f =
  let xs = [0, 1, minBound, maxBound] ++ map fromIntegral seeds
   in putStrLn (name ++ " " ++ show (length (filter (\x -> f x == x) xs)))

main :: IO ()
main = do
  trip "Int8" sameI8
  trip "Int16" sameI16
  trip "Int32" sameI32
  trip "Int64" sameI64
  trip "Word8" sameU8
  trip "Word16" sameU16
  trip "Word32" sameU32
  trip "Word64" sameU64
  trip "CChar" sameChar
  trip "CInt" sameInt
  trip "CUInt" sameUInt
  trip "CLong" sameLong
  trip "CULLong" sameULLong
  trip "CSize" sameSize
  trip "CUIntPtr" sameUIntPtr
  print (sameI32 (-1), sameI32 minBound)
  print (sameU64 maxBound, sameSize 0)
  sameHandle (Handle 7) >>= print
  let doubles = [-0.0, 0.1, 5.0e-324, 1 / 0, -1 / 0, 1.7976931348623157e308]
  print (map doubleBits doubles)
  print (map (doubleBits . sameDouble) doubles == map doubleBits doubles)
  print (isNaN (sameDouble (0 / 0)))
  print (map floatBits [-0.0, 0.1, 1.0e-45, 1 / 0, 3.4028235e38])
  print (map sameFloat [1.0e-45, 0.1])
  p <- samePtr nullPtr
  print (p == nullPtr)
  f <- sameFunPtr nullFunPtr
  print (f == nullFunPtr)
  print (twice 21, answer, zeroArgs)
  r <- alloca $ \h -> poke h 7 >> nineArgs (-1) 2 (-3) 4 5000000 0.5 0.25 h 1
  print r
