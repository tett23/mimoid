{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

import Control.Exception
import Data.Int
import Data.Word
import Foreign
import Foreign.C.Types
import GHC.Exts
import GHC.IO (IO (..))

foreign import ccall unsafe "abs" c_abs :: CInt -> CInt

stops :: String -> IO a -> IO ()
stops name act = do
  r <- try (act >>= \x -> x `seq` pure ())
  putStrLn (name ++ ": " ++ case r of
    Left (ErrorCall e) -> takeWhile (/= '\n') e
    Right () -> "ok")

-- The last place in 16 bytes, one byte after it, and one byte before the first.
element :: Storable a => String -> a -> IO ()
element name x = allocaBytes 16 $ \b -> do
  let places = [16 - sizeOf x, 17 - sizeOf x, -1]
  mapM_ (\i -> stops ("poke " ++ name ++ " " ++ show i) (pokeByteOff b i x)) places
  mapM_ (\i -> stops ("peek " ++ name ++ " " ++ show i) (fmap (`asTypeOf` x) (peekByteOff b i))) places

main :: IO ()
main = do
  print (c_abs (-3))
  element "Word8" (1 :: Word8)
  element "Int16" (1 :: Int16)
  element "Word32" (1 :: Word32)
  element "Int" (1 :: Int)
  element "Double" (1 :: Double)
  element "Float" (1 :: Float)
  element "Ptr" nullPtr
  allocaBytes 16 $ \b@(Ptr b#) -> allocaBytes 32 $ \c -> do
    fillBytes c 5 32
    stops "copy into 16" (copyBytes b c 16)
    stops "copy into 17" (copyBytes b c 17)
    stops "copy from 17" (copyBytes c b 17)
    stops "copy before" (copyBytes (b `plusPtr` (-1)) c 1)
    stops "copy nothing" (copyBytes (b `plusPtr` 99) c 0)
    peekByteOff b 15 >>= \x -> print (x :: Word8)
    let array f = IO (\s0 -> case newByteArray# 8# s0 of
          (# s1, m #) -> case unsafeFreezeByteArray# m s1 of (# s2, a #) -> (# f a s2, () #))
    stops "array copy 8" (array (\a s -> copyByteArrayToAddr# a 0# b# 8# s))
    stops "array copy 9" (array (\a s -> copyByteArrayToAddr# a 0# b# 9# s))
    stops "array copy after" (array (\a s -> copyByteArrayToAddr# a 0# (plusAddr# b# 9#) 8# s))
    stops "byte 16" (IO (\s0 -> case readWord8OffAddr# b# 16# s0 of (# s1, w #) -> (# s1, W# (word8ToWord# w) #)))
    stops "int 2" (IO (\s0 -> (# writeIntOffAddr# b# 2# 1# s0, () #)))
  -- An address in a region that has no slots keeps only the number (ADR 0184).
  allocaBytes 800 $ \b -> alloca $ \t -> do
    poke t (7 :: Word8)
    pokeByteOff b 720 t
    peekByteOff b 720 >>= peek >>= \x -> print (x `asTypeOf` 0 :: Word8)
  -- Nothing says how long C memory is.
  p <- mallocBytes 16 :: IO (Ptr Int)
  poke (p `plusPtr` 8) (9 :: Int)
  peekElemOffInt p 1 >>= print
  free p
  where
    peekElemOffInt p i = peek (p `plusPtr` (8 * i)) :: IO Int
