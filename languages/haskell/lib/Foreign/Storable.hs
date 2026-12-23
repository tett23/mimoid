{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
-- Foreign.Storable (ADR 0132, ADR 0173).
module Foreign.Storable
  ( Storable (..)
  ) where

import Data.Bits (shiftR)
import Data.Int (Int16, Int32, Int64, Int8)
import Data.Word (Word16, Word32, Word64, Word8)
import Foreign.Ptr (Ptr (..), plusPtr)
import GHC.Exts
  ( Int (..)
  , readAddrOffAddr#
  , readIntOffAddr#
  , readWord8OffAddr#
  , unsafeCoerce#
  , word2Int#
  , word8ToWord#
  , wordToWord8#
  , int2Word#
  , writeAddrOffAddr#
  , writeIntOffAddr#
  , writeWord8OffAddr#
  )
import GHC.IO (IO (..))

class Storable a where
  sizeOf :: a -> Int
  alignment :: a -> Int
  peek :: Ptr a -> IO a
  poke :: Ptr a -> a -> IO ()
  peekByteOff :: Ptr b -> Int -> IO a
  pokeByteOff :: Ptr b -> Int -> a -> IO ()
  peekByteOff p off = peek (plusPtr p off)
  pokeByteOff p off x = poke (plusPtr p off) x

-- An instance reads and writes the bytes of the width of its type, in little-endian order.

readByte, readInt :: Ptr a -> IO Int
readByte (Ptr a) =
  IO (\s0 -> case readWord8OffAddr# a 0# s0 of (# s1, w #) -> (# s1, I# (word2Int# (word8ToWord# w)) #))
readInt (Ptr a) = IO (\s0 -> case readIntOffAddr# a 0# s0 of (# s1, i #) -> (# s1, I# i #))

writeByte, writeInt :: Ptr a -> Int -> IO ()
writeByte (Ptr a) (I# i) = IO (\s0 -> (# writeWord8OffAddr# a 0# (wordToWord8# (int2Word# i)) s0, () #))
writeInt (Ptr a) (I# i) = IO (\s0 -> (# writeIntOffAddr# a 0# i s0, () #))

-- `n` bytes, the first one lowest.
readBytes :: Int -> Ptr a -> IO Int
readBytes n p =
  if n == 0
    then return 0
    else do
      b <- readByte p
      rest <- readBytes (n - 1) (plusPtr p 1)
      return (b + rest * 256)

writeBytes :: Int -> Ptr a -> Int -> IO ()
writeBytes n p x =
  if n == 0
    then return ()
    else writeByte p x >> writeBytes (n - 1) (plusPtr p 1) (shiftR x 8)

instance Storable Int where
  sizeOf _ = 8
  alignment _ = 8
  peek = readInt
  poke = writeInt

instance Storable Word where
  sizeOf _ = 8
  alignment _ = 8
  peek p = readInt p >>= \n -> return (fromIntegral n)
  poke p x = writeInt p (fromIntegral x)

instance Storable Word8 where
  sizeOf _ = 1
  alignment _ = 1
  peek p = readByte p >>= \n -> return (fromIntegral n)
  poke p x = writeByte p (fromIntegral x)

instance Storable Word16 where
  sizeOf _ = 2
  alignment _ = 2
  peek p = readBytes 2 p >>= \n -> return (fromIntegral n)
  poke p x = writeBytes 2 p (fromIntegral x)

instance Storable Word32 where
  sizeOf _ = 4
  alignment _ = 4
  peek p = readBytes 4 p >>= \n -> return (fromIntegral n)
  poke p x = writeBytes 4 p (fromIntegral x)

instance Storable Word64 where
  sizeOf _ = 8
  alignment _ = 8
  peek p = readInt p >>= \n -> return (fromIntegral n)
  poke p x = writeInt p (fromIntegral x)

instance Storable Int8 where
  sizeOf _ = 1
  alignment _ = 1
  peek p = readByte p >>= \n -> return (fromIntegral n)
  poke p x = writeByte p (fromIntegral x)

instance Storable Int16 where
  sizeOf _ = 2
  alignment _ = 2
  peek p = readBytes 2 p >>= \n -> return (fromIntegral n)
  poke p x = writeBytes 2 p (fromIntegral x)

instance Storable Int32 where
  sizeOf _ = 4
  alignment _ = 4
  peek p = readBytes 4 p >>= \n -> return (fromIntegral n)
  poke p x = writeBytes 4 p (fromIntegral x)

instance Storable Int64 where
  sizeOf _ = 8
  alignment _ = 8
  peek p = readInt p >>= \n -> return (fromIntegral n)
  poke p x = writeInt p (fromIntegral x)

instance Storable (Ptr a) where
  sizeOf _ = 8
  alignment _ = 8
  peek (Ptr a) = IO (\s0 -> case readAddrOffAddr# a 0# s0 of (# s1, r #) -> (# s1, Ptr r #))
  poke (Ptr a) (Ptr r) = IO (\s0 -> (# writeAddrOffAddr# a 0# r s0, () #))
  peekByteOff p off = peek (plusPtr p off)
  pokeByteOff p off x = poke (plusPtr p off) x
