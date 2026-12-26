{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
{-# LANGUAGE CPP #-}
-- Foreign.Storable (ADR 0132, ADR 0173).
#ifdef MIMOID_FFI
module Foreign.Storable
  ( Storable (..)
  ) where

import Data.Bits (shiftR)
import Data.Functor.Const (Const (..))
import Data.Functor.Identity (Identity (..))
import Data.Int (Int16, Int32, Int64, Int8)
import Data.Ord (Down (..))
import Data.Ratio (Ratio, denominator, numerator, (%))
import Data.Word (Word16, Word32, Word64, Word8)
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
  , withinBytes#
  , writeAddrOffAddr#
  , writeIntOffAddr#
  , writeWord8OffAddr#
  )
import GHC.IO (IO (..))
import GHC.Internal.Ptr (FunPtr, Ptr (..), castFunPtrToPtr, castPtr, castPtrToFunPtr, plusPtr)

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

-- C reads and writes the memory, of either kind, so that a value that C has written is seen
-- (ADR 0184).
foreign import ccall unsafe "mimoid_ffi_load" c_load :: Ptr a -> Int -> IO Int
foreign import ccall unsafe "mimoid_ffi_store" c_store :: Ptr a -> Int -> Int -> IO ()
foreign import ccall unsafe "mimoid_ffi_load_double" c_loadDouble :: Ptr a -> IO Double
foreign import ccall unsafe "mimoid_ffi_store_double" c_storeDouble :: Ptr a -> Double -> IO ()
foreign import ccall unsafe "mimoid_ffi_load_float" c_loadFloat :: Ptr a -> IO Float
foreign import ccall unsafe "mimoid_ffi_store_float" c_storeFloat :: Ptr a -> Float -> IO ()

-- The same, where a byte array of Haskell has to hold the bytes.
load :: Ptr a -> Int -> IO Int
load (Ptr a) (I# n) = withinBytes# a n (c_load (Ptr a) (I# n))

store :: Ptr a -> Int -> Int -> IO ()
store (Ptr a) (I# n) x = withinBytes# a n (c_store (Ptr a) (I# n) x)

loadDouble :: Ptr a -> IO Double
loadDouble (Ptr a) = withinBytes# a 8# (c_loadDouble (Ptr a))

storeDouble :: Ptr a -> Double -> IO ()
storeDouble (Ptr a) x = withinBytes# a 8# (c_storeDouble (Ptr a) x)

loadFloat :: Ptr a -> IO Float
loadFloat (Ptr a) = withinBytes# a 4# (c_loadFloat (Ptr a))

storeFloat :: Ptr a -> Float -> IO ()
storeFloat (Ptr a) x = withinBytes# a 4# (c_storeFloat (Ptr a) x)

readByte, readInt :: Ptr a -> IO Int
readByte p = load p 1
readInt p = load p 8

writeByte, writeInt :: Ptr a -> Int -> IO ()
writeByte p x = store p 1 x
writeInt p x = store p 8 x

readBytes :: Int -> Ptr a -> IO Int
readBytes n p = load p n

writeBytes :: Int -> Ptr a -> Int -> IO ()
writeBytes n p x = store p n x

instance Storable Double where
  sizeOf _ = 8
  alignment _ = 8
  peek = loadDouble
  poke = storeDouble

instance Storable Float where
  sizeOf _ = 4
  alignment _ = 4
  peek = loadFloat
  poke = storeFloat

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

instance Storable (FunPtr a) where
  sizeOf _ = 8
  alignment _ = 8
  peek p = peek (castPtr p) >>= \q -> return (castPtrToFunPtr q)
  poke p x = poke (castPtr p) (castFunPtrToPtr x)

instance Storable Char where
  sizeOf _ = 4
  alignment _ = 4
  peek p = readBytes 4 p >>= \n -> return (toEnum n)
  poke p c = writeBytes 4 p (fromEnum c)

instance Storable Bool where
  sizeOf _ = 4
  alignment _ = 4
  peek p = readBytes 4 p >>= \n -> return (n /= 0)
  poke p b = writeBytes 4 p (if b then 1 else 0)

instance Storable () where
  sizeOf _ = 0
  alignment _ = 1
  peek _ = return ()
  poke _ _ = return ()

-- The numerator, and then the denominator (ADR 0214).
instance (Storable a, Integral a) => Storable (Ratio a) where
  sizeOf x = 2 * sizeOf (numerator x)
  alignment x = alignment (numerator x)
  peek p = do
    r <- peek (castRatio p)
    i <- peekByteOff p (sizeOf r)
    return (r % i)
  poke p x = poke (castRatio p) (numerator x) >> pokeByteOff p (sizeOf (numerator x)) (denominator x)

castRatio :: Ptr (Ratio a) -> Ptr a
castRatio (Ptr a) = Ptr a
instance Storable a => Storable (Const a b) where
  sizeOf (Const x) = sizeOf x
  alignment (Const x) = alignment x
  peek p = fmap Const (peek (castPtr p))
  poke p (Const x) = poke (castPtr p) x
  peekByteOff p n = fmap Const (peekByteOff p n)
  pokeByteOff p n (Const x) = pokeByteOff p n x

instance Storable a => Storable (Identity a) where
  sizeOf (Identity x) = sizeOf x
  alignment (Identity x) = alignment x
  peek p = fmap Identity (peek (castPtr p))
  poke p (Identity x) = poke (castPtr p) x
  peekByteOff p n = fmap Identity (peekByteOff p n)
  pokeByteOff p n (Identity x) = pokeByteOff p n x

instance Storable a => Storable (Down a) where
  sizeOf (Down x) = sizeOf x
  alignment (Down x) = alignment x
  peek p = fmap Down (peek (castPtr p))
  poke p (Down x) = poke (castPtr p) x
  peekByteOff p n = fmap Down (peekByteOff p n)
  pokeByteOff p n (Down x) = pokeByteOff p n x

#else
module Foreign.Storable
  ( Storable (..)
  ) where

import Data.Bits (shiftR)
import Data.Functor.Const (Const (..))
import Data.Functor.Identity (Identity (..))
import Data.Int (Int16, Int32, Int64, Int8)
import Data.Ord (Down (..))
import Data.Ratio (Ratio, denominator, numerator, (%))
import Data.Word (Word16, Word32, Word64, Word8)
import Foreign.Ptr (Ptr (..), castPtr, plusPtr)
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
import GHC.Internal.FloatBits
  (castDoubleToWord64, castFloatToWord32, castWord32ToFloat, castWord64ToDouble)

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

instance Storable Char where
  sizeOf _ = 4
  alignment _ = 4
  peek p = readBytes 4 p >>= \n -> return (toEnum n)
  poke p c = writeBytes 4 p (fromEnum c)

instance Storable Bool where
  sizeOf _ = 4
  alignment _ = 4
  peek p = readBytes 4 p >>= \n -> return (n /= 0)
  poke p b = writeBytes 4 p (if b then 1 else 0)

instance Storable Double where
  sizeOf _ = 8
  alignment _ = 8
  peek p = fmap castWord64ToDouble (peek (castPtr p))
  poke p x = poke (castPtr p) (castDoubleToWord64 x)

instance Storable Float where
  sizeOf _ = 4
  alignment _ = 4
  peek p = fmap castWord32ToFloat (peek (castPtr p))
  poke p x = poke (castPtr p) (castFloatToWord32 x)

instance Storable () where
  sizeOf _ = 0
  alignment _ = 1
  peek _ = return ()
  poke _ _ = return ()

-- The numerator, and then the denominator (ADR 0214).
instance (Storable a, Integral a) => Storable (Ratio a) where
  sizeOf x = 2 * sizeOf (numerator x)
  alignment x = alignment (numerator x)
  peek p = do
    r <- peek (castRatio p)
    i <- peekByteOff p (sizeOf r)
    return (r % i)
  poke p x = poke (castRatio p) (numerator x) >> pokeByteOff p (sizeOf (numerator x)) (denominator x)

castRatio :: Ptr (Ratio a) -> Ptr a
castRatio (Ptr a) = Ptr a

instance Storable a => Storable (Const a b) where
  sizeOf (Const x) = sizeOf x
  alignment (Const x) = alignment x
  peek p = fmap Const (peek (castPtr p))
  poke p (Const x) = poke (castPtr p) x
  peekByteOff p n = fmap Const (peekByteOff p n)
  pokeByteOff p n (Const x) = pokeByteOff p n x

instance Storable a => Storable (Identity a) where
  sizeOf (Identity x) = sizeOf x
  alignment (Identity x) = alignment x
  peek p = fmap Identity (peek (castPtr p))
  poke p (Identity x) = poke (castPtr p) x
  peekByteOff p n = fmap Identity (peekByteOff p n)
  pokeByteOff p n (Identity x) = pokeByteOff p n x

instance Storable a => Storable (Down a) where
  sizeOf (Down x) = sizeOf x
  alignment (Down x) = alignment x
  peek p = fmap Down (peek (castPtr p))
  poke p (Down x) = poke (castPtr p) x
  peekByteOff p n = fmap Down (peekByteOff p n)
  pokeByteOff p n (Down x) = pokeByteOff p n x

#endif
