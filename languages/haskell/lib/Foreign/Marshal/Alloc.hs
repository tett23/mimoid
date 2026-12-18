{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
-- Foreign.Marshal.Alloc (ADR 0132).
module Foreign.Marshal.Alloc
  ( mallocBytes
  , reallocBytes
  , allocaBytes
  , free
  ) where

import Foreign.Ptr (Ptr (..))
import GHC.Exts
  ( Addr# (..)
  , Int (..)
  , Int#
  , MutableByteArray#
  , RealWorld
  , newArray#
  , newByteArray#
  , unsafeCoerce#
  )
import GHC.IO (IO (..))

prim'bytesCopy :: MutableByteArray# RealWorld -> Int# -> MutableByteArray# RealWorld -> Int# -> Int# -> IO ()
prim'bytesLen :: MutableByteArray# RealWorld -> Int#
prim'runIO :: IO a -> a
prim'seq :: a -> b -> b

allocAddr :: Int -> IO (Ptr a)
allocAddr (I# n) = IO $ \s0 ->
  case newByteArray# n s0 of
    (# s1, bs #) ->
      let slotCount = if I# n <= 64 then 8# else 0#
       in case newArray# slotCount (unsafeCoerce# ()) s1 of
            (# s2, slots #) -> (# s2, Ptr (Addr# bs slots 0#) #)

mallocBytes :: Int -> IO (Ptr a)
mallocBytes n = allocAddr (if n <= 0 then 0 else n)

reallocBytes :: Ptr a -> Int -> IO (Ptr b)
reallocBytes (Ptr (Addr# oldBs _ oldOff)) newLen = do
  let n = if newLen <= 0 then 0 else newLen
  Ptr (Addr# newBs newSlots _) <- allocAddr n
  let oldLen = I# (prim'bytesLen oldBs) - I# oldOff
      copyLen = if oldLen < n then oldLen else n
  if copyLen > 0
    then
      let !(I# cLen) = copyLen
       in IO (\s0 ->
            prim'seq
              (prim'runIO (prim'bytesCopy newBs 0# oldBs oldOff cLen))
              (# s0, Ptr (Addr# newBs newSlots 0#) #))
    else pure (Ptr (Addr# newBs newSlots 0#))

allocaBytes :: Int -> (Ptr a -> IO b) -> IO b
allocaBytes n f = do
  p <- mallocBytes n
  res <- f p
  free p
  pure res

free :: Ptr a -> IO ()
free _ = pure ()
