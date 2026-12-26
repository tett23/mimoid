{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
module Main where

import Control.Exception
import Data.Word
import Foreign.Marshal.Alloc
import Foreign.Marshal.Utils
import Foreign.Ptr
import Foreign.Storable
import GHC.Exts
import GHC.IO (IO (..))

stops :: String -> IO a -> IO ()
stops name act = do
  r <- try (act >>= \x -> x `seq` pure ())
  putStrLn (name ++ ": " ++ case r of
    Left (ErrorCall e) -> takeWhile (/= '\n') e
    Right () -> "ok")

-- An address in the slots of a region of `size` bytes, at byte `off`.
pointers :: Int -> Int -> IO ()
pointers size off = allocaBytes 8 $ \t -> allocaBytes size $ \b -> do
  poke t (7 :: Word8)
  stops ("write " ++ show (size, off)) (pokeByteOff b off t)
  stops ("read " ++ show (size, off)) $ do
    q <- peekByteOff b off :: IO (Ptr Word8)
    x <- peek q
    if x == 7 then pure () else error "another value"

main :: IO ()
main = do
  mapM_ (pointers 64) [0, 56, 64, -8]
  allocaBytes 64 $ \b -> allocaBytes 8 $ \t -> do
    stops "write index -1" (at b (-1) t)
    stops "copy 0 bytes" (copyBytes (b `plusPtr` 100) (t :: Ptr Word8) 0)
  -- What a region of zeros has is the null address.
  callocBytes 8 >>= \b -> peek b >>= \q -> print (q `minusPtr` (nullPtr :: Ptr Word8))
  where
    at :: Ptr Word8 -> Int -> Ptr Word8 -> IO ()
    at (Ptr b) (I# i) (Ptr t) = IO (\s -> (# writeAddrOffAddr# b i t s, () #))
