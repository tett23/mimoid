{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
{-# LANGUAGE CPP #-}
-- Foreign.Marshal.Utils (ADR 0132, ADR 0184).
#ifdef MIMOID_FFI
module Foreign.Marshal.Utils
  ( copyBytes
  , moveBytes
  , fillBytes
  , with
  , new
  , fromBool
  , toBool
  , maybeWith
  , maybePeek
  ) where

import Data.Word (Word8)
import Foreign.Marshal.Alloc (alloca, malloc)
import Foreign.Ptr (Ptr (..), castPtr, nullPtr, plusPtr)
import Foreign.Storable (Storable (..))
import GHC.Exts (Int (..), copyAddrToAddrNonOverlapping#)
import GHC.IO (IO (..))

copyBytes :: Ptr a -> Ptr a -> Int -> IO ()
copyBytes (Ptr dst#) (Ptr src#) (I# len#) =
  if I# len# <= 0
    then pure ()
    else IO (\s0 -> (# copyAddrToAddrNonOverlapping# src# dst# len# s0, () #))

-- The copy reads the whole source first.
moveBytes :: Ptr a -> Ptr a -> Int -> IO ()
moveBytes = copyBytes

fillBytes :: Ptr a -> Word8 -> Int -> IO ()
fillBytes p x n =
  if n <= 0 then pure () else poke (castPtr p) x >> fillBytes (plusPtr p 1) x (n - 1)

with :: Storable a => a -> (Ptr a -> IO b) -> IO b
with x f = alloca (\p -> poke p x >> f p)

new :: Storable a => a -> IO (Ptr a)
new x = malloc >>= \p -> poke p x >> pure p

fromBool :: Num a => Bool -> a
fromBool b = if b then 1 else 0

toBool :: (Eq a, Num a) => a -> Bool
toBool x = x /= 0

maybeWith :: (a -> (Ptr b -> IO c) -> IO c) -> Maybe a -> (Ptr b -> IO c) -> IO c
maybeWith f m k = case m of
  Nothing -> k nullPtr
  Just x -> f x k

maybePeek :: (Ptr a -> IO b) -> Ptr a -> IO (Maybe b)
maybePeek f p = if p == nullPtr then pure Nothing else fmap Just (f p)
#else
module Foreign.Marshal.Utils
  ( copyBytes
  ) where

import Foreign.Ptr (Ptr (..))
import GHC.Exts (Int (..), copyAddrToAddrNonOverlapping#)
import GHC.IO (IO (..))

copyBytes :: Ptr a -> Ptr a -> Int -> IO ()
copyBytes (Ptr dst#) (Ptr src#) (I# len#) =
  if I# len# <= 0
    then pure ()
    else IO (\s0 -> (# copyAddrToAddrNonOverlapping# src# dst# len# s0, () #))
#endif
